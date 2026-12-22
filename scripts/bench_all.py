"""Runs the Rust bench N times (and the floor variants) and prints medians, so every number
in the report comes from repeated real runs. Usage: python bench_all.py [runs]"""
import json, os, statistics as st, subprocess, sys, pathlib

root = pathlib.Path(__file__).resolve().parents[1]
exe = pathlib.Path(os.environ.get("FCR_EXE") or root / "target" / "release" / "FlashCalRs.exe")
mdir = pathlib.Path(os.environ.get("FCR_METRICS") or root / "docs" / "metrics")
mdir.mkdir(parents=True, exist_ok=True)
runs = int(sys.argv[1]) if len(sys.argv) > 1 else 5

def bench(tag, env_extra=None, args=()):
    res = []
    for i in range(runs):
        out = mdir / f"{tag}-{i + 1}.json"
        out.unlink(missing_ok=True)  # a run that writes nothing must not reuse an older file
        env = dict(os.environ, **(env_extra or {}))
        subprocess.run([str(exe), "--bench", str(out), *args], env=env, check=True, creationflags=0x08000000, timeout=120)
        res.append(json.load(open(out)))
    keys = [k for k, v in res[0].items() if isinstance(v, (int, float)) and not isinstance(v, bool)]
    med = {k: round(st.median(r[k] for r in res), 2) for k in keys}
    json.dump({"runs": runs, "median": med}, open(mdir / f"{tag}-median.json", "w"), indent=2)
    return med

full = bench("rust-v2")
floor = bench("floor-clear-only", {"FCR_DBG": "clear"})
show = ["msToMain", "msToGpuReady", "msToFirstFrameComposited", "privateMB_firstFrame", "privateMB_idle2s",
        "privateMB_afterScrollAndSheet", "privateMB_hiddenWarm", "privateMB_hiddenReleased", "toggleShowMs_median",
        "openFromHiddenWarmMs_median", "openFromReleasedMs_median", "scroll_immediate_cpuMsPerFrame_allThreads",
        "scroll_layered_cpuMsPerFrame_allThreads", "scroll_layered_fps", "exeMB"]
print(f"{'metric':45s} {'FlashCal-Rust':>14s} {'floor (clear only)':>20s}")
for k in show:
    print(f"{k:45s} {full.get(k, ''):>14} {floor.get(k, ''):>20}")
