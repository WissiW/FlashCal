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
bad = 0
for name, args in cases.items():
    a, b = out / f"{name}-imm.png", out / f"{name}-lay.png"
    subprocess.run([str(exe), "--snapshot", str(a), "--cache", cache, *args], check=True, creationflags=0x08000000)
    subprocess.run([str(exe), "--snapshot", str(b), "--cache", cache, "--layered", *args], check=True, creationflags=0x08000000)
    ia, ib = Image.open(a).convert("RGBA"), Image.open(b).convert("RGBA")
    d = ImageChops.difference(ia, ib)
    px = d.get_flattened_data() if hasattr(d, "get_flattened_data") else d.getdata()
    n = sum(1 for p in px if max(p) > 2)
    print(f"{name:10s} {ia.size} differing pixels: {n} ({100 * n / (ia.size[0] * ia.size[1]):.3f} %), bbox {d.getbbox()}")
    bad += n
sys.exit(1 if bad else 0)
