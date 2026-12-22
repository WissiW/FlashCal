"""Takeover / handback test in a sandbox, starting from the preview state of a PC where FlashCal 2
was installed next to 1.3 (preview Run entry "FlashCal Native", shortcuts already redirected, the
1.3 originals saved in handback/). LOCALAPPDATA, APPDATA and the registry (FLASHCAL_SANDBOX) are
redirected, so nothing real is touched.

  1. the installed exe is locked (a copy of FlashCal 2 still running from it): --takeover must stop
     with exit code 1 and leave the Run entries as they were
  2. normal --takeover: Run "FlashCal" -> FlashCal 2, preview entry gone, Start menu and pinned
     taskbar shortcuts -> FlashCal 2, the saved 1.3 entry kept, shortcut Ctrl+Alt+C, autostart on
  3. --handback: Run "FlashCal" and both shortcuts back to 1.3, FlashCal 2 autostart off

usage: python scripts/takeover_sandbox.py <FlashCal 2 exe> <out.json>
"""
import json, os, shutil, subprocess, sys, time, winreg

NOWIN = 0x08000000
EXE, OUT = os.path.abspath(sys.argv[1]), sys.argv[2]
NAME = "takeover"
ROOT = os.path.join(os.environ.get("SANDBOX_ROOT", os.environ.get("TEMP", ".")), "fc-takeover")
REG = rf"Software\FlashCal-Sandbox\{NAME}"
RUN = REG + r"\Microsoft\Windows\CurrentVersion\Run"


def ps(script):
    return subprocess.run(["powershell", "-NoProfile", "-NonInteractive", "-Command", script], capture_output=True, text=True, creationflags=NOWIN).stdout.strip()


def make_lnk(path, target):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    ps(f"$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{path}'); $s.TargetPath='{target}'; $s.Save()")


def lnk_target(path):
    return ps(f"(New-Object -ComObject WScript.Shell).CreateShortcut('{path}').TargetPath") if os.path.exists(path) else None


def reg_set(name, value):
    with winreg.CreateKey(winreg.HKEY_CURRENT_USER, RUN) as k:
        winreg.SetValueEx(k, name, 0, winreg.REG_SZ, value)


def reg_get(name):
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN) as k:
            return winreg.QueryValueEx(k, name)[0]
    except OSError:
        return None


def reg_delete_tree(path):
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, path, 0, winreg.KEY_ALL_ACCESS) as k:
            while True:
                try:
                    reg_delete_tree(path + "\\" + winreg.EnumKey(k, 0))
                except OSError:
                    break
        winreg.DeleteKey(winreg.HKEY_CURRENT_USER, path)
    except OSError:
        pass


shutil.rmtree(ROOT, ignore_errors=True)
reg_delete_tree(REG)
local, roaming = os.path.join(ROOT, "Local"), os.path.join(ROOT, "Roaming")
own = os.path.join(local, "FlashCal-Rust")
app = os.path.join(own, "app")
v13 = os.path.join(ROOT, "v13", "FlashCal.exe")
os.makedirs(app); os.makedirs(os.path.dirname(v13)); os.makedirs(os.path.join(local, "FlashCal"))
shutil.copy(EXE, v13)  # stands in for the 1.3 exe: only its path matters here
installed = os.path.join(app, "FlashCal.exe")
shutil.copy(EXE, installed)
json.dump({"theme": "dark", "hotkeyModifiers": 3, "hotkeyKey": "C", "reminderLeadMinutes": 10}, open(os.path.join(local, "FlashCal", "settings.json"), "w"))
# preview state: 1.3 originals saved, live shortcuts and the preview Run entry on FlashCal 2
start_lnk = os.path.join(roaming, r"Microsoft\Windows\Start Menu\Programs\FlashCal.lnk")
bar_lnk = os.path.join(roaming, r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar\FlashCal.lnk")
hb = os.path.join(own, "handback")
make_lnk(os.path.join(hb, "FlashCal.lnk"), v13)
make_lnk(os.path.join(hb, "FlashCal-taskbar.lnk"), v13)
make_lnk(start_lnk, installed)
make_lnk(bar_lnk, installed)
v13_run = f'"{v13}" --background'
json.dump({"v13Run": v13_run}, open(os.path.join(own, "handback.json"), "w"))
reg_set("FlashCal Native", f'"{installed}" --background')

env = dict(os.environ, LOCALAPPDATA=local, APPDATA=roaming, FLASHCAL_SANDBOX=NAME)
new_exe = os.path.join(ROOT, "FlashCal-new.exe")
shutil.copy(EXE, new_exe)
checks = []


def check(name, ok):
    checks.append({"check": name, "pass": bool(ok)})


# 1. locked install
busy = subprocess.Popen([installed, "--run-offscreen", "30"], env=env, creationflags=NOWIN)
# wait until the running copy has applied its start-with-Windows setting (it writes the Run key)
log = os.path.join(own, "flashcal-rs.log")
t0 = time.time()
while time.time() - t0 < 15 and "start with Windows" not in (open(log, encoding="utf-8", errors="replace").read() if os.path.exists(log) else ""):
    time.sleep(0.1)
time.sleep(0.5)
before = (reg_get("FlashCal Native"), reg_get("FlashCal"))  # the running copy may set its own entry at start
r = subprocess.run([new_exe, "--takeover"], env=env, capture_output=True, text=True, creationflags=NOWIN, timeout=60)
check("locked exe: takeover stops with exit code 1", r.returncode == 1)
after = (reg_get("FlashCal Native"), reg_get("FlashCal"))
check("locked exe: Run entries untouched", after == before)
if after != before: print("   run entries before/after:", before, after)
busy.kill(); busy.wait(); time.sleep(0.5)

# 2. takeover
r = subprocess.run([new_exe, "--takeover"], env=env, capture_output=True, text=True, creationflags=NOWIN, timeout=60)
check("takeover exit code 0", r.returncode == 0)
check("installed exe is the new build", open(installed, "rb").read() == open(EXE, "rb").read())
check('Run "FlashCal" -> FlashCal 2', (reg_get("FlashCal") or "").lower().startswith(f'"{installed}"'.lower()))
check('preview Run entry "FlashCal Native" removed', reg_get("FlashCal Native") is None)
check("Start menu shortcut -> FlashCal 2", (lnk_target(start_lnk) or "").lower() == installed.lower())
check("pinned taskbar shortcut -> FlashCal 2", (lnk_target(bar_lnk) or "").lower() == installed.lower())
check("saved 1.3 entry kept in handback.json", json.load(open(os.path.join(own, "handback.json"))).get("v13Run") == v13_run)
st = json.load(open(os.path.join(own, "settings.json"), encoding="utf-8-sig"))
check("shortcut Ctrl+Alt+C, reminders 10 min, autostart on", (st.get("rustHotkey"), st.get("reminderLeadMinutes"), st.get("autoStart")) == ("Ctrl+Alt+C", 10, True))
# a second takeover keeps everything (idempotent)
r2 = subprocess.run([new_exe, "--takeover"], env=env, capture_output=True, creationflags=NOWIN, timeout=60)
check("second takeover exits 0", r2.returncode == 0)
check("second takeover keeps the saved 1.3 entry and shortcuts", json.load(open(os.path.join(own, "handback.json"))).get("v13Run") == v13_run and lnk_target(os.path.join(hb, "FlashCal-taskbar.lnk")).lower() == v13.lower())

# 3. handback
r = subprocess.run([new_exe, "--handback"], env=env, capture_output=True, text=True, creationflags=NOWIN, timeout=60)
check("handback exit code 0", r.returncode == 0)
check('Run "FlashCal" back to 1.3', reg_get("FlashCal") == v13_run)
check("Start menu shortcut back to 1.3", (lnk_target(start_lnk) or "").lower() == v13.lower())
check("pinned taskbar shortcut back to 1.3", (lnk_target(bar_lnk) or "").lower() == v13.lower())
st = json.load(open(os.path.join(own, "settings.json"), encoding="utf-8-sig"))
check("FlashCal 2 autostart off after handback", st.get("autoStart") is False)

reg_delete_tree(REG)
res = {"ok": all(c["pass"] for c in checks), "checks": checks}
json.dump(res, open(OUT, "w"), indent=1)
for c in checks:
    print("  ", "ok  " if c["pass"] else "FAIL", c["check"])
print("takeover sandbox:", "ALL PASS" if res["ok"] else "FAILURES")
sys.exit(0 if res["ok"] else 1)
