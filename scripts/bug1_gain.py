"""Bug 1 gain: the same FlashCal 2 exe started on the old uncapped cache (3.86 MB, up to 807
attendees on one event) and on a capped cache (25 attendees max), 5 runs each, --bench."""
import json, os, shutil, statistics as st, subprocess, sys
exe, old_cache, new_cache, out = sys.argv[1:5]
root = os.path.join(os.environ["TEMP"], "fc-bug1")
res = {}
for name, cache in (("uncapped", old_cache), ("capped", new_cache)):
    runs = []
    for i in range(5):
        d = os.path.join(root, name)
        shutil.rmtree(d, ignore_errors=True)
        os.makedirs(os.path.join(d, "FlashCal-Rust"))
        shutil.copy(cache, os.path.join(d, "FlashCal-Rust", "cache.json"))
        env = dict(os.environ, LOCALAPPDATA=d, FLASHCAL_SANDBOX="bug1")
        o = os.path.join(root, f"{name}-{i}.json")
        subprocess.run([exe, "--bench", o], env=env, check=True, creationflags=0x08000000, timeout=120)
        runs.append(json.load(open(o, encoding="utf-8-sig")))
    keys = ("msToFirstFrameComposited", "privateMB_firstFrame", "privateMB_idle2s", "privateMB_hiddenReleased")
    res[name] = {"cacheBytes": os.path.getsize(cache), **{k: round(st.median(r[k] for r in runs), 1) for k in keys if k in runs[0]}}
json.dump(res, open(out, "w"), indent=1)
print(json.dumps(res, indent=1))
