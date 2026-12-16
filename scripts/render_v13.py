"""Render FlashCal v1.3's own HTML UI (wwwroot) in headless Edge with the real cache, for a
side-by-side with the Rust prototype. Read-only on the v1.3 folder and data; works on a copy.

usage: python render_v13.py out.png --at "2026-12-16 14:22" [--theme dark|light] [--detail "title part"] [--slots] [--view agenda]
"""
import argparse, json, os, re, shutil, tempfile, pathlib

ap = argparse.ArgumentParser()
ap.add_argument("out")
ap.add_argument("--at", required=True)
ap.add_argument("--theme", default="dark")
ap.add_argument("--detail")
ap.add_argument("--slots", action="store_true")
ap.add_argument("--view")
ap.add_argument("--click", action="append", default=[], help="CSS selector to click after load (repeatable)")
ap.add_argument("--prepare-native", help="folder: write native.html + state.json for the WebView2 baseline and exit")
ap.add_argument("--v13", default=str(pathlib.Path(__file__).resolve().parents[2] / "FlashCal"), help="v1.3 repo (sibling folder by default)")
a = ap.parse_args()

local = os.environ["LOCALAPPDATA"]
cache = json.load(open(os.path.join(local, "FlashCal", "cache.json"), encoding="utf-8-sig"))
settings = json.load(open(os.path.join(local, "FlashCal", "settings.json"), encoding="utf-8-sig"))
pal_src = open(os.path.join(a.v13, "src", "FlashCal.Core", "Services", "OutlookCategoryPalette.cs"), encoding="utf-8").read()
palette = {}
for k, d, l in re.findall(r'\["(\w+)"\]\s*=\s*\(\s*new CategoryColorTokens\(([^)]*)\),\s*new CategoryColorTokens\(([^)]*)\)\)', pal_src):
    palette[k] = {"dark": [c.strip().strip('"') for c in d.split(",")], "light": [c.strip().strip('"') for c in l.split(",")]}

work = pathlib.Path(tempfile.gettempdir()) / "flashcal-v13-render"
if work.exists():
    shutil.rmtree(work)
shutil.copytree(os.path.join(a.v13, "src", "FlashCal.App", "wwwroot"), work / "www")

msg = {
    "type": "state",
    "settings": {"theme": a.theme, "resolvedTheme": a.theme, "language": settings.get("language", "fr"),
                 "enabledCalendarIds": settings.get("enabledCalendarIds", []), "showDeclined": settings.get("showDeclined", True),
                 "workdayStartHour": 9, "workdayEndHour": 18, "minFreeSlotMinutes": 30, "isPinned": False},
    "palette": palette, "icsFeeds": [], "snapshot": cache, "isSyncing": False, "providerName": "Work IQ MCP",
    "canWrite": True, "appVersion": "1.3.0", "hotkeyDisplay": "Ctrl+Alt+C",
}
y, mo, d = map(int, a.at.split(" ")[0].split("-"))
hh, mm = map(int, a.at.split(" ")[1].split(":"))
inject = f"""<script>
(() => {{
  const fixed = new Date({y}, {mo - 1}, {d}, {hh}, {mm}, 0).getTime();
  const R = Date;
  class FD extends R {{ constructor(...x) {{ if (x.length === 0) super(fixed); else super(...x); }} static now() {{ return fixed; }} }}
  window.Date = FD;
  let cb = null;
  window.chrome = window.chrome || {{}};
  window.chrome.webview = {{ postMessage() {{}}, addEventListener(t, f) {{ cb = f; }} }};
  window.__push = (m) => cb && cb({{ data: m }});
}})();
</script>"""
after = f"""<script>
setTimeout(() => {{
  window.__push({json.dumps(msg)});
  const view = {json.dumps(a.view)};
  if (view === "agenda") document.getElementById("viewAgendaBtn").click();
  const det = {json.dumps(a.detail)};
  if (det) {{ const c = [...document.querySelectorAll('.event-card, .agenda-item, .next-pill-main')].find(e => e.textContent.toLowerCase().includes(det.toLowerCase())); if (c) c.click(); }}
  if ({json.dumps(a.slots)}) document.getElementById("freeSlotsBtn").click();
  for (const sel of {json.dumps(a.click)}) {{ const el = document.querySelector(sel); if (el) el.click(); }}
  document.querySelectorAll('.sheet, .popover').forEach(e => e.style.animation = 'none');
}}, 50);
</script>"""
html = (work / "www" / "index.html").read_text(encoding="utf-8")
if a.prepare_native:
    dest = pathlib.Path(a.prepare_native)
    if dest.exists():
        shutil.rmtree(dest)
    shutil.copytree(work / "www", dest)
    date_only = inject.split("let cb = null;")[0] + "})();\n</script>"
    (dest / "native.html").write_text(html.replace('<script src="js/i18n.js"></script>', date_only + '\n  <script src="js/i18n.js"></script>', 1), encoding="utf-8")
    (dest / "state.json").write_text(json.dumps(msg), encoding="utf-8")
    print(dest / "native.html")
    raise SystemExit(0)
html = html.replace('<script src="js/i18n.js"></script>', inject + '\n  <script src="js/i18n.js"></script>', 1)
html = html.replace("</body>", after + "\n</body>", 1)
(work / "www" / "harness.html").write_text(html, encoding="utf-8")

from playwright.sync_api import sync_playwright
out = os.path.abspath(a.out)
with sync_playwright() as p:
    b = p.chromium.launch(channel="msedge", headless=True)
    pg = b.new_page(viewport={"width": settings.get("windowWidth", 460), "height": settings.get("windowHeight", 760)}, device_scale_factor=2)
    pg.goto((work / "www" / "harness.html").as_uri())
    pg.wait_for_timeout(600)
    pg.screenshot(path=out)
    b.close()
print(out, os.path.exists(out))
