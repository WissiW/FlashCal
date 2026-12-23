"""Upgrade test in a sandbox: a copy of the v1.3 install folder, the release zip extracted over it
(the users' gesture), then FlashCal.exe started with its data, Start menu and registry redirected
(LOCALAPPDATA / APPDATA / FLASHCAL_SANDBOX), so nothing real is touched.

usage: python scripts/sandbox_upgrade.py <zip> <name> <out.json> [--ics-only]
  default    : copy of the real v1.3 settings + cache (read-only), plus one ICS feed protected the
               way v1.3 does it (.NET ProtectedData, v1.3 entropy) -> Work IQ + ICS
  --ics-only : synthetic v1.3 settings without Work IQ, one ICS feed -> ICS alone
env: V13_DIST (v1.3 build folder, default ../FlashCal/dist/FlashCal), SANDBOX_ROOT, ICS_TEST_URL
"""
import hashlib, json, os, re, shutil, subprocess, sys, time, zipfile, winreg

NOWIN = 0x08000000
ZIP, NAME, OUT = sys.argv[1], sys.argv[2], sys.argv[3]
ICS_ONLY = "--ics-only" in sys.argv
HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
V13_DIST = os.environ.get("V13_DIST", os.path.join(HERE, "..", "FlashCal", "dist", "FlashCal"))
ROOT = os.path.join(os.environ.get("SANDBOX_ROOT", os.environ.get("TEMP", ".")), f"fc-sandbox-{NAME}")
URL = os.environ.get("ICS_TEST_URL", "https://calendar.google.com/calendar/ical/en.uk%23holiday%40group.v.calendar.google.com/public/basic.ics")
REAL_V13_DATA = os.path.join(os.environ["LOCALAPPDATA"], "FlashCal")
V13_ENTROPY, OWN_ENTROPY = "FlashCal.IcsFeedSecret.v1", "FlashCal2.IcsFeedSecret.v2"
REG = rf"Software\FlashCal-Sandbox\{NAME}"


def ps(script):
    r = subprocess.run(["powershell", "-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command",
                        "[Console]::OutputEncoding = [Text.Encoding]::UTF8; " + script],
                       capture_output=True, encoding="utf-8-sig", creationflags=NOWIN)
    return r.stdout.strip()


def shortcut_matches(lnk, exe):
    if not os.path.isfile(lnk) or not os.path.isfile(exe):
        return False
    path = lnk.replace("'", "''")
    target = ps(f"(New-Object -ComObject WScript.Shell).CreateShortcut('{path}').TargetPath")
    return os.path.normcase(target) == os.path.normcase(os.path.abspath(exe))


def close_windows(pid):
    """WM_CLOSE to the top-level windows of a process (the app quits as from its menu)"""
    import ctypes
    from ctypes import wintypes
    u = ctypes.windll.user32
    found = []
    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def cb(h, _):
        p = wintypes.DWORD()
        u.GetWindowThreadProcessId(h, ctypes.byref(p))
        if p.value == pid: found.append(h)
        return True
    u.EnumWindows(cb, 0)
    for h in found: u.PostMessageW(h, 0x0010, 0, 0)
    return len(found)


def expected_hotkey(settings):
    # WinForms key names and Win32 modifier bits, in FlashCal's display order.
    mods = settings.get("hotkeyModifiers")
    if type(mods) is not int or not 0 <= mods < 2**64:
        mods = 3
    key = settings.get("hotkeyKey")
    key = key.strip() if isinstance(key, str) else "C"
    if re.fullmatch(r"[Dd][0-9]", key):
        key = key[1:]
    parts = [name for bit, name in ((2, "Ctrl"), (1, "Alt"), (4, "Shift"), (8, "Win")) if mods & bit]
    if not parts or not re.fullmatch(r"[a-zA-Z0-9]|[Ff]\+?0*(?:[1-9]|1[0-9]|2[0-4])", key):
        return "Ctrl+Alt+C"
    return "+".join([*parts, key.upper()])


def dpapi(op, value, entropy):
    v = value.replace("'", "''")
    if op == "protect":
        return "dpapi:" + ps(f"Add-Type -AssemblyName System.Security; [Convert]::ToBase64String([Security.Cryptography.ProtectedData]::Protect([Text.Encoding]::UTF8.GetBytes('{v}'), [Text.Encoding]::UTF8.GetBytes('{entropy}'), 'CurrentUser'))")
    b = v[len("dpapi:"):]
    return ps(f"Add-Type -AssemblyName System.Security; try {{ [Text.Encoding]::UTF8.GetString([Security.Cryptography.ProtectedData]::Unprotect([Convert]::FromBase64String('{b}'), [Text.Encoding]::UTF8.GetBytes('{entropy}'), 'CurrentUser')) }} catch {{ 'FAIL' }}")


def tree_hash(d):
    h = {}
    for base, _, files in os.walk(d):
        for f in files:
            p = os.path.join(base, f)
            h[os.path.relpath(p, d)] = hashlib.sha256(open(p, "rb").read()).hexdigest()
    return h


def reg_get(path, name):
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, path) as k:
            return winreg.QueryValueEx(k, name)[0]
    except OSError:
        return None


def reg_delete_tree(path):
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, path, 0, winreg.KEY_ALL_ACCESS) as k:
            while True:
                try:
                    sub = winreg.EnumKey(k, 0)
                except OSError:
                    break
                reg_delete_tree(path + "\\" + sub)
        winreg.DeleteKey(winreg.HKEY_CURRENT_USER, path)
    except OSError:
        pass


shutil.rmtree(ROOT, ignore_errors=True)
reg_delete_tree(REG)
local, roaming, app = (os.path.join(ROOT, x) for x in ("Local", "Roaming", os.path.join("Programs", "FlashCal")))
v13data = os.path.join(local, "FlashCal")
os.makedirs(v13data); os.makedirs(roaming)
real_before = tree_hash(REAL_V13_DATA) if os.path.isdir(REAL_V13_DATA) else {}

# 1. the user's v1.3 install and data
shutil.copytree(V13_DIST, app)
dotnet_files = sorted(os.listdir(app))
if ICS_ONLY or not os.path.exists(os.path.join(REAL_V13_DATA, "settings.json")):
    s13 = {"theme": "light", "language": "en", "enabledCalendarIds": [], "showDeclined": True, "hotkeyModifiers": 3, "hotkeyKey": "C",
           "autoStart": True, "reminderLeadMinutes": 5, "syncIntervalMinutes": 5, "workIqPath": None, "windowWidth": 460, "windowHeight": 760, "icsFeeds": []}
else:
    s13 = json.load(open(os.path.join(REAL_V13_DATA, "settings.json"), encoding="utf-8-sig"))
    shutil.copy(os.path.join(REAL_V13_DATA, "cache.json"), os.path.join(v13data, "cache.json"))
feed_id = "ics:5a4db0c1e2f3"
v13_protected = dpapi("protect", URL, V13_ENTROPY)
s13.setdefault("icsFeeds", []).append({"id": feed_id, "name": "UK holidays", "protectedUrl": v13_protected, "url": None, "colorPreset": "preset8", "enabled": True})
s13.setdefault("enabledCalendarIds", []).append(feed_id)  # v1.3 enables a feed when it is added
json.dump(s13, open(os.path.join(v13data, "settings.json"), "w", encoding="utf-8"), indent=2)
lnk_dir = os.path.join(roaming, "Microsoft", "Windows", "Start Menu", "Programs")
os.makedirs(lnk_dir)
lnk = os.path.join(lnk_dir, "FlashCal.lnk")
exe = os.path.join(app, "FlashCal.exe")
lnk_ps, exe_ps = (path.replace("'", "''") for path in (lnk, exe))
ps(f"$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{lnk_ps}'); $s.TargetPath='{exe_ps}'; $s.Save()")
v13_before = tree_hash(v13data)

# 2. the gesture: extract the 2.0 zip over the 1.3 folder
with zipfile.ZipFile(ZIP) as z:
    names = z.namelist()
    z.extractall(app)

# 3. start it like the Run entry / Start menu would, with everything redirected
env = dict(os.environ, LOCALAPPDATA=local, APPDATA=roaming, FLASHCAL_SANDBOX=NAME)
if ICS_ONLY:
    env["PATH"] = ";".join(
        p for p in env.get("PATH", "").split(";")
        if p.strip() and not any(os.path.isfile(os.path.join(p.strip().strip('"'), name))
                                 for name in ("workiq.exe", "workiq.cmd"))
    )
    env.pop("FLASHCAL_WORKIQ_PATH", None)
# until its startup sync is done (Work IQ and ICS, cache saved), then closed like a quit: no
# fixed wait. --run-offscreen stops it anyway after 120 s.
t0 = time.time()
p = subprocess.Popen([exe, "--run-offscreen", "120", "--background"], env=env, creationflags=NOWIN)
log_path = os.path.join(local, "FlashCal-Rust", "flashcal-rs.log")
synced = re.compile(r"\[sync\] (fast|full) ok|\[sync\] error")
while p.poll() is None and time.time() - t0 < 110:
    if os.path.exists(log_path) and synced.search(open(log_path, encoding="utf-8", errors="replace").read()):
        break
    time.sleep(0.25)
close_windows(p.pid)
rc = p.wait(timeout=60)
assert rc == 0, f"--run-offscreen exited {rc}"
ran_s = round(time.time() - t0, 1)

own = os.path.join(local, "FlashCal-Rust")
st = json.load(open(os.path.join(own, "settings.json"), encoding="utf-8-sig"))
cache = json.load(open(os.path.join(own, "cache.json"), encoding="utf-8-sig")) if os.path.exists(os.path.join(own, "cache.json")) else {}
log = open(os.path.join(own, "flashcal-rs.log"), encoding="utf-8", errors="replace").read()
feeds = st.get("icsFeeds") or []
f0 = next((f for f in feeds if f.get("id") == feed_id), {})
evs = cache.get("events") or []
ics_evs = [e for e in evs if (e.get("calendarId") or "").startswith("ics:")]
wiq_evs = [e for e in evs if not (e.get("calendarId") or "").startswith("ics:")]
run_val = reg_get(REG + r"\Microsoft\Windows\CurrentVersion\Run", "FlashCal")
aumid = reg_get(REG + r"\Classes\AppUserModelId\FlashCal.App", "DisplayName")
install_path = reg_get(REG + r"\WissiW\FlashCal", "InstallPath")
ics_files = os.listdir(os.path.join(own, "ics")) if os.path.isdir(os.path.join(own, "ics")) else []
url_path = URL.split("/", 3)[3]
checks = [
    ("zip holds FlashCal.exe, README.md, LICENSE at its root", sorted(names) == ["FlashCal.exe", "LICENSE", "README.md"]),
    ("settings imported from v1.3: theme, language", st.get("theme") == s13.get("theme") and st.get("language") == s13.get("language")),
    ("shortcut from hotkeyModifiers + hotkeyKey", st.get("rustHotkey") == expected_hotkey(s13)),
    ("reminders, sync interval, window size", st.get("reminderLeadMinutes") == s13.get("reminderLeadMinutes") and st.get("syncIntervalMinutes") == s13.get("syncIntervalMinutes") and st.get("windowWidth") == s13.get("windowWidth")),
    ("calendars enabled as in v1.3", st.get("enabledCalendarIds") == s13.get("enabledCalendarIds")),
    ("Work IQ path kept", st.get("workIqPath") == s13.get("workIqPath")),
    ("ICS feed imported, URL re-protected for FlashCal 2", bool(f0) and f0.get("protectedUrl") != v13_protected and dpapi("unprotect", f0.get("protectedUrl", "dpapi:"), OWN_ENTROPY) == URL),
    ("v1.3's key can no longer read the new copy", dpapi("unprotect", f0.get("protectedUrl", "dpapi:"), V13_ENTROPY) == "FAIL"),
    ("ICS events in the cache, with the feed colour", len(ics_evs) > 0 and all(e.get("colorPreset") == "preset8" for e in ics_evs)),
    ("Work IQ events in the cache" if not ICS_ONLY else "ICS alone: no Work IQ needed, no error", len(wiq_evs) > 0 if not ICS_ONLY else not cache.get("lastError")),
    ("start with Windows: Run value FlashCal -> this exe", run_val == f'"{exe}" --background'),
    ("notifications: AUMID FlashCal.App registered (DisplayName FlashCal)", aumid == "FlashCal"),
    ("Command Palette: InstallPath = this exe's folder", bool(install_path) and os.path.normcase(install_path) == os.path.normcase(os.path.dirname(os.path.abspath(exe)))),
    ("import logged", "[import] settings from v1.3" in log),
    ("feed URL never in the log", url_path not in log and "holiday%40group" not in log),
    ("feed URL never in cache file names", all("holiday" not in f and "google" not in f for f in ics_files) and len(ics_files) >= 1),
    ("v1.3 data folder unchanged (read-only)", tree_hash(v13data) == v13_before),
    ("real v1.3 data unchanged", (tree_hash(REAL_V13_DATA) if os.path.isdir(REAL_V13_DATA) else {}) == real_before),
    ("old .NET files left in place (rollback = extract 1.3 again)", all(os.path.exists(os.path.join(app, f)) for f in dotnet_files)),
    ("Start menu shortcut still points at FlashCal.exe", shortcut_matches(lnk, exe)),
]
res = {"name": NAME, "icsOnly": ICS_ONLY, "zip": os.path.basename(ZIP), "ranSeconds": ran_s, "events": len(evs), "icsEvents": len(ics_evs), "workIqEvents": len(wiq_evs),
       "lastError": cache.get("lastError"), "feedErrors": cache.get("feedErrors"), "leftoverFiles": len(dotnet_files),
       "logTail": [l for l in log.splitlines() if "[import]" in l or "start with Windows" in l or "[ics]" in l or "[sync]" in l][-8:],
       "checks": [{"check": c, "pass": bool(p)} for c, p in checks]}
res["ok"] = all(c["pass"] for c in res["checks"])
json.dump(res, open(OUT, "w", encoding="utf-8"), indent=2)
for c in res["checks"]:
    print(("PASS " if c["pass"] else "FAIL ") + c["check"])
print("ok" if res["ok"] else "FAILED", f"events {len(evs)} (ICS {len(ics_evs)}, Work IQ {len(wiq_evs)}), ran {ran_s}s")
reg_delete_tree(REG)
sys.exit(0 if res["ok"] else 1)
