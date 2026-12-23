"""Proof that the layered window (base layer + scrolled content surface) gives the same pixels
as the one-pass render, on several views. Prints differing pixel counts."""
import os, subprocess, sys, pathlib
from PIL import Image, ImageChops

root = pathlib.Path(__file__).resolve().parents[1]
exe = pathlib.Path(os.environ.get("FCR_EXE") or root / "target" / "release" / "FlashCalRs.exe")
cache = os.environ.get("FCR_CACHE") or os.path.join(os.environ["LOCALAPPDATA"], "FlashCal", "cache.json")
out = pathlib.Path(os.environ.get("TMPDIR") or os.environ["TEMP"]) / "layered-check"
out.mkdir(exist_ok=True)
cases = {
    "day-dark": ["--theme", "dark", "--at", "2026-12-16 14:22"],
    "day-light": ["--theme", "light", "--at", "2026-12-16 14:22"],
    "day-late": ["--theme", "dark", "--at", "2026-12-17 21:40"],
    "agenda": ["--theme", "dark", "--at", "2026-12-16 14:22", "--view", "agenda"],
    "search": ["--theme", "dark", "--at", "2026-12-16 14:22", "--search", os.environ.get("FCR_SEARCH", "Teams")],
}
# 2.0.8: the answer ring turns in its own surface over the detail sheet (drawn once): the frame
# with the ring composed over it gives the one-pass pixels. Inside the ring's box only, a few rim
# pixels may move by a few levels (the ring rasterized at its surface's own origin).
demo = str(root / "tests" / "fixtures" / "readme_demo.json")
ring_cases = {
    f"ring-{th}": ([ "--theme", th, "--at", "2026-12-16 09:40", "--detail", "Design review"], {"FCR_SNAP_RSVP": "tentativelyAccept"})
    for th in ("dark", "light")
}
# 2.0.11: out-of-office titles with the colour emoji (palm tree, sea and sun), fictional fixture
oof = str(root / "tests" / "fixtures" / "oof_demo.json")
oof_cases = {
    f"oof-{v}-{th}": ([ "--theme", th, "--at", "2026-12-16 09:40", "--lang", "en"] + (["--view", "agenda"] if v == "agenda" else []), {}, oof)
    for v in ("day", "agenda") for th in ("dark", "light")
}
bad = 0
for name, args in list(cases.items()) + list(ring_cases.items()) + list(oof_cases.items()):
    env, cc = None, cache
    if isinstance(args, tuple):
        args, extra, cc = args if len(args) == 3 else (*args, demo)
        env = dict(os.environ, **extra)
    a, b = out / f"{name}-imm.png", out / f"{name}-lay.png"
    subprocess.run([str(exe), "--snapshot", str(a), "--cache", cc, *args], check=True, env=env, creationflags=0x08000000)
    r = subprocess.run([str(exe), "--snapshot", str(b), "--cache", cc, "--layered", *args], check=True, env=env, creationflags=0x08000000, capture_output=True, text=True)
    ia, ib = Image.open(a).convert("RGBA"), Image.open(b).convert("RGBA")
    d = ImageChops.difference(ia, ib)
    px = list(d.get_flattened_data() if hasattr(d, "get_flattened_data") else d.getdata())
    w = ia.size[0]
    over = [i for i, p in enumerate(px) if max(p) > 2]
    n = len(over)
    box = (min(i % w for i in over), min(i // w for i in over), max(i % w for i in over) + 1, max(i // w for i in over) + 1) if over else None
    print(f"{name:10s} {ia.size} differing pixels: {n} ({100 * n / (ia.size[0] * ia.size[1]):.3f} %), bbox {box} {r.stderr.strip()}")
    if name.startswith("ring-"):
        # the ring must really be in its own surface, and differ only on a few rim pixels
        ok = "ring surface at" in r.stderr and n <= 12 and (box is None or (box[2] - box[0] <= 40 and box[3] - box[1] <= 40))
        bad += 0 if ok else max(n, 1)
    else:
        bad += n
sys.exit(1 if bad else 0)
