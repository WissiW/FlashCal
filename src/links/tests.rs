use super::*;
use crate::mcp::{Fetcher, Item};
use serde_json::{Value, json};

// Synthetic invitations (Contoso / example names only): the shapes come from real Outlook and
// Teams invitations (SafeLinks wrappers with originalsrc, "Join:" paragraphs, the new
// teams.microsoft.com/meet/<n>?p= short link, a hidden 1 px meetup-join anchor).
const MEET: &str = "https://teams.microsoft.com/meet/2941234567890?p=AbCdEf123XyZ";
const JOIN_THREAD: &str = "https://teams.microsoft.com/l/meetup-join/19%3ameeting_ZmFrZTEyMzQ1Njc4OTA%40thread.v2/0?context=%7b%22Tid%22%3a%2200000000-0000-0000-0000-000000000000%22%7d";

fn safelink(u: &str) -> String {
    let enc: String = u.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    format!("https://nam06.safelinks.protection.outlook.com/ap/t-59584e83/?url={enc}&amp;data=05%7C02%7Cx%40contoso.com&amp;sdata=abc%3D&amp;reserved=0")
}

#[test]
fn safelinks_are_unwrapped() {
    let html = format!(r#"<p>Join: <a href="{}">Click here</a></p>"#, safelink(MEET));
    assert_eq!(find_join_link(&html).as_deref(), Some(MEET));
    assert_eq!(unwrap_safelinks("https://contoso.example/x?url=y"), "https://contoso.example/x?url=y", "only SafeLinks hosts are unwrapped");
}

#[test]
fn originalsrc_is_preferred_over_the_href() {
    // the href wraps something else (an expired or rewritten wrapper): the original URL wins
    let html = format!(r#"<div>Join: <a href="{}" originalsrc="{MEET}" shash="x">{MEET}</a></div>"#, safelink("https://contoso.sharepoint.com/sites/x"));
    assert_eq!(find_join_link(&html).as_deref(), Some(MEET));
    // both are meeting links but disagree (a wrapper rewritten by a forward): the original wins
    let html = format!(r#"<div>Join: <a href="{}" originalsrc="{MEET}">Join the meeting</a></div>"#, safelink("https://teams.microsoft.com/meet/1110000000000?p=Old"));
    assert_eq!(find_join_link(&html).as_deref(), Some(MEET));
    // &amp; inside attributes is decoded
    let html = r#"<a href="https://contoso.zoom.us/j/123456789?pwd=AbC&amp;uname=x" title="Join">Zoom</a>"#;
    assert_eq!(find_join_link(html).as_deref(), Some("https://contoso.zoom.us/j/123456789?pwd=AbC&uname=x"));
}

#[test]
fn the_link_after_join_wins_among_several() {
    // the new Teams block: "Join:" + the /meet/ link (tooltip "Meeting join"), then a hidden 1 px
    // anchor to the long meetup-join link, then "Meeting options"
    let html = format!(concat!(
        r#"<div><span>Microsoft Teams</span> <a href="https://aka.ms/JoinTeamsMeeting">Need help?</a></div>"#,
        r#"<div><span>Join:</span><span><a href="{s}" originalsrc="{m}" title="Meeting join">{m}</a></span>"#,
        r#"<a href="{j}"><img src="cid:abc" width="1" height="1"></a></div><div>Meeting ID: 294 123 456 789</div>"#,
        r#"<div>For organizers: <a href="https://teams.microsoft.com/meetingOptions/?organizerId=1">Meeting options</a></div>"#),
        s = safelink(MEET), m = MEET, j = JOIN_THREAD);
    assert_eq!(find_join_link(&html).as_deref(), Some(MEET));
    // an earlier session's link in the agenda, then "Join the meeting now" on the real one
    let html = format!(r#"<p>Last week: <a href="https://teams.microsoft.com/l/meetup-join/19%3ameeting_old%40thread.v2/0">recording</a></p><p>Agenda...</p><p><a href="{JOIN_THREAD}">Join the meeting now</a></p>"#);
    assert_eq!(find_join_link(&html).as_deref(), Some(JOIN_THREAD));
    // French invitation, label before the link in plain text
    let html = format!("<p>Rejoindre la réunion :</p><p>{MEET}</p><p>Autre lien https://meet.google.com/abc-defg-hij</p>");
    assert_eq!(find_join_link(&html).as_deref(), Some(MEET));
}

#[test]
fn non_meeting_links_are_refused() {
    for bad in [
        "https://contoso.sharepoint.com/:v:/s/x/recording.mp4", "https://teams.microsoft.com/meetingOptions/?organizerId=1",
        "https://teams.microsoft.com/l/team/19%3aabc%40thread.tacv2/conversations", "https://dialin.teams.microsoft.com/usp/pstnconferencing",
        "http://teams.microsoft.com/l/meetup-join/19%3ameeting_x%40thread.v2/0", "https://contoso.zoom.us/rec/share/abc",
        "https://www.microsoft.com/microsoft-teams/join-a-meeting", "https://teams.microsoft.com.evil.example/meet/1?p=x", "javascript:alert(1)",
    ] {
        assert_eq!(classify(bad).map(|x| x.1).filter(|k| *k == Kind::Meeting), None, "{bad}");
        assert_eq!(find_join_link(&format!(r#"<p>Join: <a href="{bad}">Join here</a></p>"#)), None, "{bad}");
    }
    // aka.ms: only right after a Join label, and only when no meeting host is there
    assert_eq!(find_join_link("<p>Need help? https://aka.ms/JoinTeamsMeeting</p>"), None);
    assert_eq!(find_join_link("Join the call at: https://aka.ms/ContosoTownHall").as_deref(), Some("https://aka.ms/ContosoTownHall"));
    assert_eq!(find_join_link(&format!("<p>Join: https://aka.ms/ContosoTownHall</p><p>{MEET}</p>")).as_deref(), Some(MEET));
    assert_eq!(find_join_link("<p>Nothing online here, room 4.12</p>"), None);
    // a town hall: "How to participate: submit your questions at aka.ms/..." is not a join link
    assert_eq!(find_join_link("<p>How to participate: Have a question? Submit it at aka.ms/ContosoQuestions https://aka.ms/ContosoQuestions</p><p>Stream the broadcast at https://aka.ms/ContosoEvent</p>"), None);
}

#[test]
fn the_location_link_beats_a_weak_invitation_link() {
    // aka.ms alone in the location is where the meeting is
    assert_eq!(from_location("https://aka.ms/ContosoEvent").map(|x| x.1), Some(Kind::Weak));
    let mut e = ev("th", 3600, "https://aka.ms/ContosoEvent");
    apply_one(&mut e, Some("https://aka.ms/ContosoQuestions"));
    assert_eq!(e.join_url.as_deref(), Some("https://aka.ms/ContosoEvent"));
    // a meeting host in the invitation beats the location's aka.ms
    apply_one(&mut e, Some(MEET));
    assert_eq!(e.join_url.as_deref(), Some(MEET));
    // nothing in the location: the invitation's aka.ms (it came after a Join label)
    let mut e = ev("th2", 3600, "");
    apply_one(&mut e, Some("https://aka.ms/ContosoEvent"));
    assert_eq!(e.join_url.as_deref(), Some("https://aka.ms/ContosoEvent"));
}

#[test]
fn location_links_need_no_request() {
    assert_eq!(from_location("Online - Zoom; https://contoso.zoom.us/j/987654321?pwd=QwErTy").map(|x| x.0).as_deref(), Some("https://contoso.zoom.us/j/987654321?pwd=QwErTy"));
    assert_eq!(from_location("https://meet.google.com/abc-defg-hij").map(|x| x.1), Some(Kind::Meeting));
    assert_eq!(from_location("Join the meeting at: https://aka.ms/ContosoAllHands").map(|x| x.1), Some(Kind::Weak));
    assert_eq!(from_location("Join via Teams Details Below"), None);
    assert_eq!(from_location("https://developer.microsoft.com/reactor/events/123"), None);
    let mut e = ev("loc", 3600, "Join the call at: https://aka.ms/ContosoTownHall");
    apply_one(&mut e, None);
    assert_eq!((e.join_url.as_deref(), e.join_found), (Some("https://aka.ms/ContosoTownHall"), true));
}

#[test]
fn chat_only_when_the_found_link_has_a_thread_id() {
    assert!(crate::ics::teams_chat_link(MEET).is_none() && crate::ics::teams_deep_link(MEET).is_none());
    assert!(crate::ics::teams_chat_link(JOIN_THREAD).is_some());
    let mut e = ev("a", 3600, "Join via Teams Details Below");
    apply_one(&mut e, Some(MEET));
    assert_eq!(e.join_url.as_deref(), Some(MEET));
    assert!(e.teams_deep_link.is_none() && e.join_url.as_deref().and_then(crate::ics::teams_chat_link).is_none());
}

fn ev(id: &str, starts_in: i64, loc: &str) -> Event {
    let now = chrono::Utc::now().timestamp();
    let iso = |t: i64| chrono::DateTime::from_timestamp(t, 0).unwrap().to_rfc3339();
    let mut e = Event { id: id.into(), calendar_id: Some("cal1".into()), title: "Contoso sync".into(), start_utc: iso(now + starts_in), end_utc: iso(now + starts_in + 1800),
        location: Some(loc.into()).filter(|l: &String| !l.is_empty()), last_modified: Some("2026-12-01T10:00:00Z".into()), ..Default::default() };
    e.finalize();
    e
}

/// Scripted Work IQ: answers each body URL, counts the calls
struct Fake { answer: Box<dyn FnMut(&str, usize) -> Value>, n: std::collections::HashMap<String, usize>, calls: usize, sleeps: Vec<u64> }
impl Fake { fn new(f: impl FnMut(&str, usize) -> Value + 'static) -> Fake { Fake { answer: Box::new(f), n: Default::default(), calls: 0, sleeps: vec![] } } }
impl Fetcher for Fake {
    fn fetch_once(&mut self, urls: &[String]) -> Result<Vec<Item>, String> {
        self.calls += 1;
        Ok(urls.iter().map(|u| {
            let k = { let c = self.n.entry(u.clone()).or_insert(0); *c += 1; *c };
            let v = (self.answer)(u, k);
            let code = v.get("statusCode").and_then(|c| c.as_i64()).unwrap_or(200);
            Item { code, data: v.get("data").cloned(), retry_after_s: v.get("retryAfter").and_then(|x| x.as_u64()) }
        }).collect())
    }
    fn sleep_ms(&mut self, ms: u64) { self.sleeps.push(ms); }
}
fn body(html: &str) -> Value { json!({"statusCode": 200, "data": {"body": {"contentType": "html", "content": html}, "lastModifiedDateTime": "2026-12-01T10:00:00Z"}}) }

#[test]
fn found_links_survive_a_sync_that_replaces_the_event() {
    let now = chrono::Utc::now().timestamp();
    let mut c = Cache { events: vec![ev("e1", 3600, "Join via Teams Details Below")], ..Default::default() };
    let mut map = LinkMap::new();
    let mut f = Fake::new(|_, _| body(&format!(r#"<p>Join: <a href="{MEET}">{MEET}</a></p>"#)));
    let res = lookup(&mut f, &["e1".to_string()], &c, &mut map, now, &mut || false);
    assert_eq!(res, vec![("e1".to_string(), Some(MEET.to_string()))]);
    // only the link is kept, never the invitation text
    let saved = serde_json::to_string(&map).unwrap();
    assert!(!saved.contains("<p>") && !saved.contains("Join:") && saved.contains("2941234567890"), "{saved}");
    // the next sync brings Outlook's copy back, without a link: the map puts it back
    c.events = vec![ev("e1", 3600, "Join via Teams Details Below")];
    assert!(c.events[0].join_url.is_none());
    apply(&mut c, &map);
    assert_eq!((c.events[0].join_url.as_deref(), c.events[0].join_found), (Some(MEET), true));
    // a link that left the invitation goes away on the next pass, Outlook's own link is never replaced
    map.get_mut("e1").unwrap().link = None;
    apply(&mut c, &map);
    assert!(c.events[0].join_url.is_none() && !c.events[0].join_found);
    let mut own = ev("e1", 3600, "");
    own.join_url = Some(JOIN_THREAD.into());
    let mut c2 = Cache { events: vec![own], ..Default::default() };
    map.get_mut("e1").unwrap().link = Some(MEET.into());
    apply(&mut c2, &map);
    assert_eq!((c2.events[0].join_url.as_deref(), c2.events[0].join_found), (Some(JOIN_THREAD), false));
    // persisted in the app's own folder and read back
    save(&mut map, &c, now);
    assert_eq!(load().get("e1").map(|x| x.link.clone()), Some(Some(MEET.to_string())));
}

#[test]
fn no_lookup_while_a_sync_waits() {
    let now = chrono::Utc::now().timestamp();
    let c = Cache::default();
    let ids: Vec<String> = (0..20).map(|k| format!("e{k}")).collect();
    // a sync is already queued: not a single request
    let mut f = Fake::new(|_, _| body(""));
    let mut map = LinkMap::new();
    assert!(lookup(&mut f, &ids, &c, &mut map, now, &mut || true).is_empty());
    assert_eq!(f.calls, 0);
    // a sync arrives after the first call: the lookup stops there
    let mut asked = 0;
    let mut f = Fake::new(|_, _| body(""));
    let res = lookup(&mut f, &ids, &c, &mut map, now, &mut || { asked += 1; asked > 1 });
    assert_eq!((f.calls, res.len()), (1, 16));
}

#[test]
fn one_sync_worth_of_bodies_is_one_call() {
    // 2.0.16: 10 invitation bodies in one call took about 0.4 s on the ARM64 dev PC, against
    // about 1.1 s in 4 calls of 3
    let now = chrono::Utc::now().timestamp();
    let ids: Vec<String> = (0..MAX_PER_SYNC).map(|k| format!("e{k}")).collect();
    let mut f = Fake::new(|_, _| body(""));
    let mut map = LinkMap::new();
    let res = lookup(&mut f, &ids, &Cache::default(), &mut map, now, &mut || false);
    assert_eq!((f.calls, res.len()), (1, MAX_PER_SYNC));
}

#[test]
fn throttled_lookup_honours_retry_after() {
    let now = chrono::Utc::now().timestamp();
    let mut f = Fake::new(|_, k| if k == 1 { json!({"statusCode": 429, "retryAfter": 5}) } else { body(&format!("Join: {MEET}")) });
    let mut map = LinkMap::new();
    let res = lookup(&mut f, &["e1".to_string()], &Cache::default(), &mut map, now, &mut || false);
    assert_eq!(f.sleeps, vec![5000]);
    assert_eq!(res[0].1.as_deref(), Some(MEET));
}

#[test]
fn background_lookup_targets_hinted_events_of_the_next_48_hours() {
    let now = chrono::Utc::now().timestamp();
    let mut c = Cache::default();
    c.events.push(ev("soon", 3600, "Join via Teams Details Below"));
    c.events.push(ev("live", -600, "Microsoft Teams Meeting"));
    c.events.push(ev("far", 3 * 86400, "Teams Meeting"));
    c.events.push(ev("room", 7200, "Room 4.12"));
    c.events.push(ev("zoomloc", 7200, "https://contoso.zoom.us/j/1"));
    let mut own = ev("own", 7200, "Microsoft Teams Meeting");
    own.join_url = Some(JOIN_THREAD.into());
    c.events.push(own);
    let mut ics = ev("ics", 7200, "Teams");
    ics.calendar_id = Some("ics:1".into());
    c.events.push(ics);
    let mut gone = ev("cancelled", 7200, "Teams");
    gone.is_cancelled = true;
    c.events.push(gone);
    let mut map = LinkMap::new();
    assert_eq!(due(&c, &map, now), vec!["live".to_string(), "soon".to_string()]);
    // read once: not again on the next syncs, unless the invitation changed or 6 h passed
    for id in ["live", "soon"] { map.insert(id.into(), Found { link: None, modified: Some("2026-12-01T10:00:00Z".into()), checked_at: now }); }
    assert!(due(&c, &map, now + 180).is_empty());
    c.events[0].last_modified = Some("2026-12-02T08:00:00Z".into());
    assert_eq!(due(&c, &map, now + 180), vec!["soon".to_string()]);
    let later = Cache { events: vec![ev("later", 30 * 3600, "Teams Meeting")], ..Default::default() };
    let mut m2 = LinkMap::new();
    m2.insert("later".into(), Found { link: Some(MEET.into()), modified: Some("2026-12-01T10:00:00Z".into()), checked_at: now });
    assert!(due(&later, &m2, now + RECHECK_S - 60).is_empty());
    assert_eq!(due(&later, &m2, now + RECHECK_S), vec!["later".to_string()], "a found link is read again after 6 h (it may change)");
    // capped per sync
    let mut many = Cache::default();
    for k in 0..25 { many.events.push(ev(&format!("m{k}"), 600 + k, "Teams Meeting")); }
    assert_eq!(due(&many, &LinkMap::new(), now).len(), MAX_PER_SYNC);
    // the sheet asks for any Work IQ event without a link, hint or not
    assert!(sheet_due(&c.events[3], &map, now) && !sheet_due(&c.events[5], &map, now) && !sheet_due(&c.events[6], &map, now));
}
