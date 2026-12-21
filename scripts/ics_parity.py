"""ICS parity: FlashCal v1.3's own parser (FlashCal.Core + Ical.Net, via the .NET harness) vs
the Rust port, on the same test feeds and window. Prints every difference; exit 1 if any.
usage: python ics_parity.py v13.json rust.json [report.json]"""
import json, re, sys
from datetime import datetime

# Intentional differences, reported apart:
# - an event without UID: Ical.Net invents a random GUID at each parse (so v1.3's id changes on
#   every sync); the port uses v1.3's own fallback, a hash of title + start, which is stable.
GUID = re.compile(r"::[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}::")
# - 2.0.4: a join link must be a meeting link (same rules as invitations, src/links.rs). v1.3
#   kept any allowed https link as a fallback (an Outlook item, an OWA page): the port drops it.
from urllib.parse import urlsplit
def is_meeting(u):
    try: p = urlsplit(u)
    except Exception: return False
    h, path = (p.hostname or "").lower(), (p.path or "").lower()
    teams = h in ("teams.microsoft.com", "teams.live.com") or h.endswith(".teams.microsoft.us")
    zoom = h == "zoom.us" or h.endswith(".zoom.us")
    webex = h == "webex.com" or h.endswith(".webex.com")
    return p.scheme == "https" and ((teams and (path.startswith("/l/meetup-join/") or path.startswith("/meet/")))
        or (zoom and any(path.startswith(x) for x in ("/j/", "/w/", "/my/", "/s/")))
        or (h == "meet.google.com" and len(path) > 1 and not path.startswith("/_"))
        or (webex and ("j.php" in path or path.startswith("/meet/") or path.startswith("/join/") or "/joinservice/" in path)))
LINK_KEYS = ("joinUrl", "teamsDeepLink", "isOnlineMeeting", "meeting", "teams")

def ts(s):
    if not s: return None
    return int(datetime.fromisoformat(s.replace("Z", "+00:00")).timestamp())

def norm(e):
    blank = lambda v: v if v not in ("", None) else None
    return {
        "id": e["id"], "calendarId": e.get("calendarId"), "seriesMasterId": blank(e.get("seriesMasterId")), "title": e.get("title"),
        "start": ts(e.get("startUtc")), "end": ts(e.get("endUtc")), "isAllDay": e.get("isAllDay", False), "isCancelled": e.get("isCancelled", False),
        "isRecurring": e.get("isRecurring", False), "showAs": blank(e.get("showAs")), "responseStatus": blank(e.get("responseStatus")),
        "location": blank(e.get("location")), "organizerName": blank(e.get("organizerName")), "organizerEmail": blank(e.get("organizerEmail")),
        "attendees": [{k: blank(a.get(k)) for k in ("name", "email", "response", "type")} for a in e.get("attendees") or []],
        "categories": e.get("categories") or [], "colorPreset": e.get("colorPreset"), "joinUrl": blank(e.get("joinUrl")),
        "teamsDeepLink": blank(e.get("teamsDeepLink")), "isOnlineMeeting": e.get("isOnlineMeeting", False), "webLink": blank(e.get("webLink")),
        "totalAttendeeCount": e.get("totalAttendeeCount") or 0,
    }

a = json.load(open(sys.argv[1], encoding="utf-8-sig"))
b = json.load(open(sys.argv[2], encoding="utf-8-sig"))
diffs, checked, known = [], 0, []
for name in sorted(set(a["feeds"]) | set(b["feeds"])):
    fa, fb = a["feeds"].get(name), b["feeds"].get(name)
    if fa is None or fb is None: diffs.append((name, "missing feed", fa is None, fb is None)); continue
    if "error" in fa or "error" in fb:
        checked += 1
        if ("error" in fa) != ("error" in fb): diffs.append((name, "error", fa.get("error"), fb.get("error")))
        continue
    if (fa.get("name") or None) != (fb.get("name") or None): diffs.append((name, "calendar name", fa.get("name"), fb.get("name")))
    ea = {e["id"]: norm(e) for e in fa["events"]}
    eb = {e["id"]: norm(e) for e in fb["events"]}
    for i in [i for i in ea if GUID.search(i)]:
        twin = [j for j in eb if j not in ea and eb[j]["title"] == ea[i]["title"] and eb[j]["start"] == ea[i]["start"]]
        if len(twin) == 1:
            known.append((name, "no UID: v1.3 random GUID", i, twin[0]))
            x, y = ea.pop(i), eb.pop(twin[0])
            x["id"] = y["id"] = "uid-less"
            ea["uid-less::" + twin[0]] = x; eb["uid-less::" + twin[0]] = y
    for i in sorted(set(ea) | set(eb)):
        checked += 1
        if i not in ea: diffs.append((name, i, "only in Rust", eb[i]["title"])); continue
        if i not in eb: diffs.append((name, i, "only in v1.3", ea[i]["title"])); continue
        for k in ea[i]:
            if ea[i][k] != eb[i][k]:
                v13_link = ea[i].get("joinUrl")
                if k in LINK_KEYS and not eb[i].get("joinUrl") and v13_link and not is_meeting(v13_link):
                    known.append((name, "2.0.4 non-meeting join link dropped", i, k)); continue
                diffs.append((name, i, k, ea[i][k], eb[i][k]))
ua = {u["input"]: u for u in a["urls"]}
for u in b["urls"]:
    for k in ("feed", "meeting", "web", "teams"):
        checked += 1
        if (ua[u["input"]].get(k) or None) != (u.get(k) or None):
            v13m = ua[u["input"]].get("meeting")
            if k in LINK_KEYS and not u.get("meeting") and v13m and not is_meeting(v13m):
                known.append(("url", "2.0.4 non-meeting join link dropped", u["input"], k)); continue
            diffs.append(("url", u["input"], k, ua[u["input"]].get(k), u.get(k)))
for d in diffs: print("DIFF", *d)
for k in known: print("KNOWN", *k)
print(f"{checked} checks, {len(diffs)} differences, {len(known)} intentional")
if len(sys.argv) > 3:
    json.dump({"checks": checked, "differences": len(diffs), "diffs": [list(map(str, d)) for d in diffs], "intentional": [list(map(str, k)) for k in known]}, open(sys.argv[3], "w"), indent=1)
sys.exit(1 if diffs else 0)
