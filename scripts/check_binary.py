"""Release gate: no build-machine path in a shipped exe.

Rust embeds the source path of every panic location. Without --remap-path-prefix those are the
build PC's folders (user name, cargo registry, repo folder). This fails when one of these terms
appears in FlashCal.exe, as ASCII or UTF-16 (either byte order), case-insensitive: this PC's user
name, user folders, OneDrive and every line of the untracked file .private-terms (private host
names and the like).
usage: python scripts/check_binary.py <FlashCal.exe or release zip>...
"""
import os, sys, zipfile


def terms():
    t = [os.environ.get("USERNAME", ""), "Users\\", "Users/", "OneDrive"]
    private = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".private-terms")
    if os.path.exists(private):
        t += open(private, encoding="utf-8").read().splitlines()
    short = [x for x in t if 0 < len(x.strip()) < 4]
    if short:
        print(f"warning: {len(short)} term(s) under 4 characters not checked")
    return [x.strip() for x in t if len(x.strip()) >= 4]


def exes(path):
    if path.lower().endswith(".zip"):
        with zipfile.ZipFile(path) as z:
            for n in z.namelist():
                if n.lower().endswith(".exe"):
                    yield f"{path}:{n}", z.read(n)
    else:
        yield path, open(path, "rb").read()


def hits(data, words):
    low = data.lower()
    out = []
    for w in words:
        for enc in ("ascii", "utf-16-le", "utf-16-be"):
            needle = w.lower().encode(enc)
            n = low.count(needle)
            if n:
                # the term itself is never printed: this output lands in tracked proof logs
                out.append(f"term #{words.index(w) + 1} as {enc}: {n}x")
    return out


def main(paths):
    words = terms()
    bad = 0
    for p in paths:
        for name, data in exes(p):
            h = hits(data, words)
            if h:
                bad = 1
                print(f"FAIL {name}: build-machine traces: " + ", ".join(h))
            else:
                print(f"ok   {name}: {len(data)} bytes, no build-machine path ({len(words)} terms, ASCII and UTF-16 LE/BE)")
    return bad


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    sys.exit(main(sys.argv[1:]))
