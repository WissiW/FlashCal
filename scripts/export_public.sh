#!/usr/bin/env bash
# Public tree for the GitHub repo: the tracked files minus what must stay on this PC (screenshots
# rendered from a real calendar, raw metrics, the pre-correction infographic, binaries), then a
# check for personal traces. Nothing is pushed.
# usage: scripts/export_public.sh            (out: dist/public/)
set -eu
cd "$(dirname "$0")/.."
mkdir -p dist
git ls-files > dist/.tracked.txt
python - <<'EOF'
import os, re, shutil, sys
out = "dist/public"
shutil.rmtree(out, ignore_errors=True)
files = open("dist/.tracked.txt", encoding="utf-8").read().split()
def public(f):
    if f.startswith("docs/shots/"): return os.path.basename(f).startswith("readme-")  # fictional data only
    if f.startswith("docs/metrics/") or f.startswith("docs/arch"): return False
    if f in ("docs/why-rust-comparison.original.png", "scripts/visual_check.py", "tests/fixtures/edge_cases.json") or f.endswith(".exe"): return False
    return True
keep = [f for f in files if public(f)]
for f in keep:
    os.makedirs(os.path.join(out, os.path.dirname(f)), exist_ok=True)
    shutil.copy2(f, os.path.join(out, f))
# personal traces: this PC's user name and the folders above the repo, OneDrive paths, work mail
# addresses, user folders, plus any terms listed in the untracked file .private-terms (one per line)
terms = [os.environ.get("USERNAME", ""), *os.path.abspath("..").split(os.sep)[1:]]
if os.path.exists(".private-terms"): terms += open(".private-terms", encoding="utf-8").read().split("\n")
terms = [re.escape(t.strip()) for t in terms if len(t.strip()) >= 4 and t.strip().lower() not in ("users", "projects")]
bad = re.compile("|".join(terms + [r"OneDrive - ", r"@microsoft\.com", r"[A-Za-z]:[\\/]+Users[\\/]+(?!<|Public)"]), re.I)
hits = []
for f in keep:
    if f == "scripts/export_public.sh": continue  # holds the patterns themselves, no personal term
    p = os.path.join(out, f)
    try:
        t = open(p, encoding="utf-8").read()
    except UnicodeDecodeError:
        continue
    for i, line in enumerate(t.splitlines(), 1):
        if bad.search(line): hits.append(f"{f}:{i}: {line.strip()[:120]}")
print(f"{len(keep)} files in {out}")
if hits:
    print("personal traces found:"); [print("  " + h) for h in hits]; sys.exit(1)
print(f"no personal traces ({len(terms)} private terms, OneDrive, @microsoft.com, user folders)")
EOF
