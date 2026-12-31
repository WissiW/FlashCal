use super::*;

fn fixture(name: &str) -> String { std::fs::read_to_string(format!("{}/tests/ics/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap() }
fn ts(s: &str) -> i64 { chrono::DateTime::parse_from_rfc3339(s).unwrap().timestamp() }
fn window() -> (i64, i64) { (ts("2026-12-09T00:00:00Z"), ts("2027-01-20T00:00:00Z")) }
use super::work::{self, Work};
/// The work a hostile feed may cost, about twice what it costs now: counted (src/ics.rs `work`),
/// so the same on every PC. A busy PC or x64 emulation never turns these tests red, a change that
/// makes a feed read twice as much does. Order: dates read, time zone conversions, rule
/// candidates, properties scanned. The 10 s wall-clock promise is checked in prove_all.sh --full.
fn within(tag: &str, w: Work, max: [usize; 4]) {
    let got = [w.dates, w.conversions, w.candidates, w.props];
    assert!(got.iter().zip(max).all(|(g, m)| *g <= m), "{tag}: work {got:?} over {max:?} (dates, conversions, candidates, properties)");
}

#[test]
fn bug9a_never_ending_rule_from_1970_lands_in_the_window_fast() {
    let f = parse(&fixture("rrule-1970.ics")).unwrap();
    let (a, b) = window();
    let (evs, w) = work::of(|| expand(&f, "ics:t", "preset4", a, b));
    let daily = evs.iter().filter(|e| e.title == "Daily since 1970").count();
    assert_eq!(daily, 42, "one per day of the 42-day window");
    within("no stepping from 1970", w, [100, 680, 280, 4_600]);
}

#[test]
fn bug9c_interval_and_wkst_rules() {
    let f = parse(&fixture("rrule-1970.ics")).unwrap();
    let (a, b) = window();
    let evs = expand(&f, "ics:t", "preset4", a, b);
    let starts = |t: &str| -> Vec<String> { evs.iter().filter(|e| e.title == t).map(|e| e.start_utc.clone()).collect() };
    // 5 Jan 1970 is a Monday; 21 Dec 2026 is 2972 weeks later (even), so 21 Dec, 4 and 18 Jan
    assert_eq!(starts("Every other Monday since 1970"), vec!["2026-12-21T09:00:00Z", "2027-01-04T09:00:00Z", "2027-01-18T09:00:00Z"]);
    assert_eq!(starts("Every 2 days since 1970").len(), 21);
    let x = starts("Biweekly Mon Thu WKST SU");
    assert!(!x.is_empty() && x.len() <= 12, "{x:?}");
}

#[test]
fn bug9c_multi_day_all_day() {
    let f = parse(&fixture("multiday.ics")).unwrap();
    let (a, b) = window();
    let evs = expand(&f, "ics:t", "preset4", a, b);
    let conf = evs.iter().find(|e| e.title == "Three-day conference").unwrap();
    assert!(conf.is_all_day);
    assert_eq!((conf.start_utc.as_str(), conf.end_utc.as_str()), ("2026-12-21T00:00:00Z", "2026-12-24T00:00:00Z"));
    assert_eq!(conf.d0, NaiveDate::from_ymd_opt(2026, 12, 21));
    assert_eq!(conf.d1, NaiveDate::from_ymd_opt(2026, 12, 24));
}

#[test]
fn bug9b_corrupt_or_not_a_calendar_is_an_error() {
    assert!(parse(&fixture("not-calendar.html")).is_err());
    assert!(parse(&fixture("corrupt.ics")).is_err());
}

#[test]
fn bug9d_feed_urls_https_public_only() {
    assert_eq!(normalize_feed_url("webcal://p01-caldav.icloud.com/published/2/ABC").as_deref(), Some("https://p01-caldav.icloud.com/published/2/ABC"));
    for bad in ["http://example.org/c.ics", "https://localhost/c.ics", "https://127.0.0.1/c.ics", "https://10.0.0.1/c.ics", "https://172.20.1.1/c.ics", "https://192.168.0.2/c.ics",
                "https://169.254.169.254/latest", "https://[::1]/c.ics", "https://[fe80::1]/c.ics", "https://[fd12::1]/c.ics", "https://[::ffff:10.0.0.1]/c.ics", "https://nas.local/c.ics",
                "https://user:pw@example.org/c.ics", "ftp://example.org/c.ics", "https://2130706433/c.ics"] {
        assert_eq!(normalize_feed_url(bad), None, "{bad}");
    }
    assert_eq!(normalize_feed_url("https://Example.ORG:443/Path?Q=1").as_deref(), Some("https://example.org/Path?Q=1"));
}

#[test]
fn unknown_tzid_falls_back_to_local_instead_of_dropping_the_feed() {
    let t = std::fs::read_to_string(format!("{}/tests/ics-v13-fails/tz-t7.ics", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let f = parse(&t).unwrap();
    let (a, b) = window();
    let evs = expand(&f, "ics:t", "preset4", a, b);
    assert_eq!(evs.len(), 1);
    assert_eq!(evs[0].s, crate::tz::local_to_utc(NaiveDate::from_ymd_opt(2026, 12, 22).unwrap().and_hms_opt(10, 0, 0).unwrap()));
}

#[test]
fn cap_at_1000_occurrences() {
    let f = parse(&fixture("big.ics")).unwrap();
    let (a, b) = window();
    assert_eq!(expand(&f, "ics:t", "preset4", a, b).len(), 1000);
}

#[test]
fn chat_link_from_the_join_link() {
    let j = "https://teams.microsoft.com/l/meetup-join/19%3ameeting_ABCdef123%40thread.v2/0?context=%7b%22Tid%22%3a%22x%22%7d";
    assert_eq!(super::teams_chat_link(j).as_deref(), Some("msteams:/l/chat/19:meeting_ABCdef123@thread.v2/conversations"));
    assert_eq!(super::teams_chat_link("https://zoom.us/j/123"), None);
    assert_eq!(super::teams_chat_link("https://teams.microsoft.com/meet/123456?p=abc"), None);
    assert_eq!(super::teams_chat_link("https://teams.microsoft.com.evil.com/l/meetup-join/19%3ameeting_A%40thread.v2/0"), None);
    assert_eq!(super::teams_chat_link("https://teams.microsoft.com/l/meetup-join/19%3ameeting_A%40thread.v2%22%3E/0"), None);
}

// ---- 2.0.4 (strict maintainer review) ----

#[test]
fn bug17_hostile_rules_are_bounded() {
    let list = |n: u32| (0..n).map(|x| x.to_string()).collect::<Vec<_>>().join(",");
    let one = format!("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:h\r\nDTSTART:20261201T000000Z\r\nDTEND:20261201T000001Z\r\nRRULE:FREQ=YEARLY;BYDAY=MO,TU,WE,TH,FR,SA,SU;BYHOUR={};BYMINUTE={}\r\nSUMMARY:x\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n", list(24), list(60));
    let mut many = String::from("BEGIN:VCALENDAR\r\n");
    for k in 0..30 { many.push_str(&format!("BEGIN:VEVENT\r\nUID:s{k}\r\nDTSTART:20261201T000000Z\r\nDTEND:20261201T000001Z\r\nRRULE:FREQ=SECONDLY\r\nSUMMARY:s\r\nEND:VEVENT\r\n")); }
    many.push_str("END:VCALENDAR\r\n");
    let (a, b) = window();
    for (name, text, max) in [("yearly x every minute", one, [100, 6_100, 17_000, 21_000]), ("30 SECONDLY rules", many, [120, 130_000, 43_000, 2_700])] {
        let f = parse(&text).unwrap();
        let (evs, w) = work::of(|| expand(&f, "ics:t", "preset4", a, b));
        assert!(evs.len() <= MAX_OCCURRENCES, "{name}");
        within(name, w, max);
    }
}

#[test]
fn bug18_lenient_ipv4_trailing_dot_and_compatible_ipv6_are_private() {
    for u in ["https://127.1/x", "https://localhost./x", "https://127.0.0.1./x", "https://0x7f000001/x", "https://0177.0.0.1/x", "https://[::127.0.0.1]/x",
              "https://[64:ff9b::a00:1]/x", "https://10.1/x", "https://0x0a.0.0.1/x", "https://LOCALHOST/x", "https://foo.localhost./x", "https://printer.local./x"] {
        assert_eq!(normalize_feed_url(u), None, "{u}");
    }
    for u in ["https://calendar.google.com/x.ics", "https://8.8.8.8/x", "https://example.org./x", "https://0x.example/x", "https://1e100.net/x"] {
        assert!(normalize_feed_url(u).is_some(), "{u}");
    }
}

#[test]
fn bug19_ics_meeting_links_follow_the_invitation_rules() {
    assert_eq!(extract_meeting_url(&[Some("https://outlook.office.com/calendar/item/abc")]), None, "an Outlook item is not a meeting link");
    assert_eq!(extract_meeting_url(&[Some("see https://zoom.us/signin?next=x")]), None, "a Zoom sign-in page is not a meeting");
    let wrapped = "Join: https://nam06.safelinks.protection.outlook.com/?url=https%3A%2F%2Fteams.microsoft.com%2Fl%2Fmeetup-join%2F19%253ameeting_abc%2540thread.v2%2F0&data=x";
    assert_eq!(extract_meeting_url(&[Some(wrapped)]).as_deref(), Some("https://teams.microsoft.com/l/meetup-join/19%3ameeting_abc%40thread.v2/0"), "SafeLinks unwrapped");
    assert_eq!(extract_meeting_url(&[None, Some("Room 4"), Some("Zoom: https://us02web.zoom.us/j/123?pwd=abc")]).as_deref(), Some("https://us02web.zoom.us/j/123?pwd=abc"));
    assert!(teams_chat_link("https://teams.microsoft.com/L/Meetup-Join/19%3ameeting_abc%40thread.v2/0").is_some(), "chat link: path case like the deep link");
}

#[test]
fn huge_titles_and_category_lists_are_capped() {
    let cats = (0..100).map(|k| format!("c{k}")).collect::<Vec<_>>().join(",");
    let text = format!("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:big\r\nDTSTART:20261216T090000Z\r\nDTEND:20261216T100000Z\r\nSUMMARY:{}\r\nLOCATION:{}\r\nCATEGORIES:{cats}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n", "t".repeat(5000), "l".repeat(5000));
    let f = parse(&text).unwrap();
    let (a, b) = window();
    let e = &expand(&f, "ics:t", "preset4", a, b)[0];
    assert!(e.title.chars().count() <= crate::model::MAX_TEXT && e.location.as_deref().unwrap().chars().count() <= crate::model::MAX_TEXT);
    assert!(e.categories.len() <= crate::model::MAX_CATEGORIES);
}

// ---- 2.0.5 (second strict review) ----

fn cal(body: &str) -> String { format!("BEGIN:VCALENDAR\r\n{body}END:VCALENDAR\r\n") }

#[test]
fn tek2_feed_strings_are_capped_per_occurrence() {
    let big = "u".repeat(100_000);
    let body = format!("BEGIN:VEVENT\r\nUID:{big}\r\nDTSTART:20261201T000000Z\r\nDTEND:20261201T003000Z\r\nRRULE:FREQ=HOURLY\r\nORGANIZER;CN={big}:mailto:{big}@x.example\r\nATTENDEE;CN={big}:mailto:{big}@y.example\r\nURL:https://zoom.us/j/{big}\r\nSUMMARY:s\r\nEND:VEVENT\r\n");
    let f = parse(&cal(&body)).unwrap();
    let (a, b) = window();
    let evs = expand(&f, "ics:t", "preset4", a, b);
    assert!(!evs.is_empty());
    let json = serde_json::to_string(&evs).unwrap();
    assert!(json.len() < 4 << 20, "cache JSON {} bytes for a 400 KB feed", json.len());
    let e = &evs[0];
    assert!(e.id.len() <= 300 && e.series_master_id.as_deref().unwrap().len() <= 64, "long UID becomes a hash");
    assert!(e.organizer_name.as_deref().unwrap().chars().count() <= crate::model::MAX_PERSON && e.organizer_email.as_deref().unwrap().chars().count() <= crate::model::MAX_PERSON);
    let at = &e.attendees[0];
    assert!(at.name.as_deref().unwrap().chars().count() <= crate::model::MAX_PERSON && at.email.as_deref().unwrap().chars().count() <= crate::model::MAX_PERSON);
    assert!(e.join_url.as_deref().map(|u| u.len() <= crate::model::MAX_LINK).unwrap_or(true) && e.web_link.as_deref().map(|u| u.len() <= crate::model::MAX_LINK).unwrap_or(true));
    // two long UIDs that differ only at the end stay two series
    let u2 = format!("{}x", "u".repeat(300));
    let u3 = format!("{}y", "u".repeat(300));
    let f2 = parse(&cal(&format!("BEGIN:VEVENT\r\nUID:{u2}\r\nDTSTART:20261216T090000Z\r\nDTEND:20261216T100000Z\r\nSUMMARY:a\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:{u3}\r\nDTSTART:20261216T090000Z\r\nDTEND:20261216T100000Z\r\nSUMMARY:b\r\nEND:VEVENT\r\n"))).unwrap();
    assert_eq!(expand(&f2, "ics:t", "preset4", a, b).len(), 2);
}

#[test]
fn tek2_count_rules_from_long_ago_are_bounded_and_flagged() {
    let list = |n: u32| (0..n).map(|x| x.to_string()).collect::<Vec<_>>().join(",");
    let mut body = String::new();
    for k in 0..12 { body.push_str(&format!("BEGIN:VEVENT\r\nUID:c{k}\r\nDTSTART:19000101T000000Z\r\nDTEND:19000101T000001Z\r\nRRULE:FREQ=DAILY;COUNT=2000000000;BYHOUR={};BYMINUTE={};BYSECOND={}\r\nSUMMARY:x\r\nEND:VEVENT\r\n", list(24), list(60), list(60))); }
    let f = parse(&cal(&body)).unwrap();
    let (a, b) = window();
    let ((_, cut, _), w) = work::of(|| expand_checked(&f, "ics:t", "preset4", a, b));
    within("12 COUNT rules from 1900, 7 KB", w, [100, 100, 4_100_000, 1_100]);
    assert!(cut, "a rule cut by the work limit is reported, never silent free time");
}

#[test]
fn tek2_ended_series_do_not_hide_a_current_meeting() {
    let mut body = String::new();
    for k in 0..120 { body.push_str(&format!("BEGIN:VEVENT\r\nUID:old{k}\r\nDTSTART:20120101T0900{:02}Z\r\nDTEND:20120101T1000{:02}Z\r\nRRULE:FREQ=DAILY;COUNT=4200\r\nSUMMARY:old\r\nEND:VEVENT\r\n", k % 60, k % 60)); }
    body.push_str("BEGIN:VEVENT\r\nUID:weekly\r\nDTSTART:20261201T100000Z\r\nDTEND:20261201T110000Z\r\nRRULE:FREQ=WEEKLY\r\nSUMMARY:weekly review\r\nEND:VEVENT\r\n");
    let f = parse(&cal(&body)).unwrap();
    let (a, b) = window();
    let (evs, cut, _) = expand_checked(&f, "ics:t", "preset4", a, b);
    assert_eq!(evs.iter().filter(|e| e.title == "weekly review").count(), 6);
    assert!(!cut);
}

#[test]
fn tek2_rdate_exdate_and_junk_properties_are_fast() {
    let n = 20_000;
    let days: Vec<String> = (0..n).map(|k| (chrono::NaiveDate::from_ymd_opt(1980, 1, 1).unwrap() + chrono::Duration::days(k)).format("%Y%m%d").to_string()).collect();
    let rd = days.join(",");
    let ex: Vec<String> = days.iter().map(|d| format!("{d}T000000Z")).collect();
    let body = format!("BEGIN:VEVENT\r\nUID:r\r\nDTSTART;VALUE=DATE:20261216\r\nRDATE;VALUE=DATE:{rd}\r\nEXDATE:{}\r\nSUMMARY:r\r\nEND:VEVENT\r\n", ex.join(","));
    let f = parse(&cal(&body)).unwrap();
    let (a, b) = window();
    let (_, w) = work::of(|| expand_checked(&f, "ics:t", "preset4", a, b));
    within("RDATE x EXDATE", w, [21_000, 10_000, 100, 270]);
    let mut junk = String::from("BEGIN:VEVENT\r\nUID:j\r\nDTSTART:20261201T000000Z\r\nDTEND:20261201T003000Z\r\nRRULE:FREQ=HOURLY\r\nSUMMARY:j\r\n");
    for k in 0..150_000 { junk.push_str(&format!("X-J{k}:v\r\n")); }
    junk.push_str("END:VEVENT\r\n");
    let f = parse(&cal(&junk)).unwrap();
    let ((evs, _, _), w) = work::of(|| expand_checked(&f, "ics:t", "preset4", a, b));
    assert!(!evs.is_empty());
    within("junk properties", w, [100, 6_100, 2_100, 20_000]);
}

#[test]
fn tek2_occurrence_cap_is_reported() {
    let f = parse(&cal("BEGIN:VEVENT\r\nUID:m\r\nDTSTART:20261216T090000Z\r\nDTEND:20261216T090100Z\r\nRRULE:FREQ=MINUTELY\r\nSUMMARY:m\r\nEND:VEVENT\r\n")).unwrap();
    let (a, b) = window();
    let (evs, cut, capped) = expand_checked(&f, "ics:t", "preset4", a, b);
    assert!(evs.len() <= MAX_OCCURRENCES);
    assert!(!cut && capped.is_some(), "1000 occurrences kept of many more: known up to the last one (2.0.5 list)");
    let ok = parse(&cal("BEGIN:VEVENT\r\nUID:d\r\nDTSTART:20261216T090000Z\r\nDTEND:20261216T100000Z\r\nRRULE:FREQ=DAILY\r\nSUMMARY:d\r\nEND:VEVENT\r\n")).unwrap();
    assert!(!expand_checked(&ok, "ics:t", "preset4", a, b).1);
}

#[test]
fn tek2_feed_hosts_are_plain_ascii() {
    for u in ["https://\u{ff4c}\u{ff4f}\u{ff43}\u{ff41}\u{ff4c}\u{ff48}\u{ff4f}\u{ff53}\u{ff54}/x", "https://127\u{3002}0\u{3002}0\u{3002}1/x", "https://LOCALHOST\u{3002}/x", "https://local%68ost/x", "https://[::1%25x]/x", "https://caf\u{e9}.example/x"] {
        assert_eq!(normalize_feed_url(u), None, "{u}");
    }
    assert!(normalize_feed_url("https://xn--caf-dma.example/x.ics").is_some(), "the xn-- form is the way");
    assert!(normalize_feed_url("https://[2001:db8::1]/x").is_some());
}

#[test]
fn r3_the_occurrence_cap_marks_where_the_feed_stops() {
    // 1,100 one-off meetings: 1,000 kept in start order, the first dropped start is reported
    let mut body = String::new();
    let d0 = chrono::NaiveDate::from_ymd_opt(2026, 12, 9).unwrap();
    for k in 0..1100 { let d = (d0 + chrono::Duration::days((k % 42) as i64)).format("%Y%m%d"); let h = 7 + (k / 42) % 14; body.push_str(&format!("BEGIN:VEVENT
UID:m{k}
DTSTART:{d}T{h:02}0000Z
DTEND:{d}T{h:02}3000Z
SUMMARY:m
END:VEVENT
")); }
    let f = parse(&cal(&body)).unwrap();
    let (a, b) = window();
    let (evs, cut, capped) = expand_checked(&f, "ics:t", "preset4", a, b);
    assert!(!cut, "a busy calendar is not a work limit");
    assert_eq!(evs.len(), MAX_OCCURRENCES);
    let at = capped.expect("the cap says where the feed stops");
    assert!(evs.iter().all(|e| ts(&e.start_utc) <= at), "every kept meeting starts before the first dropped one");
    let ok = parse(&cal("BEGIN:VEVENT
UID:d
DTSTART:20261216T090000Z
DTEND:20261216T100000Z
RRULE:FREQ=DAILY
SUMMARY:d
END:VEVENT
")).unwrap();
    assert_eq!(expand_checked(&ok, "ics:t", "preset4", a, b).2, None);
}

#[test]
fn l205_a_long_tzid_is_not_copied_into_every_date() {
    // a 10 KB TZID is no zone: it reads as local time (unknown TZID, as before) and is never
    // kept in the dates of a series or of an EXDATE list
    let z = "Z".repeat(10_000);
    let ex: Vec<String> = (0..50).map(|k| format!("202612{:02}T090000", 1 + k % 28)).collect();
    let f = parse(&cal(&format!("BEGIN:VEVENT\r\nUID:z\r\nDTSTART;TZID={z}:20261201T090000\r\nDTEND;TZID={z}:20261201T100000\r\nRRULE:FREQ=DAILY\r\nEXDATE;TZID={z}:{}\r\nSUMMARY:z\r\nEND:VEVENT\r\n", ex.join(",")))).unwrap();
    let e = &f.events[0];
    let long = |d: &Dt| matches!(d, Dt::Wall(_, Some(t)) if t.len() > 128);
    assert!(!long(&prop_dt(e.get("DTSTART").unwrap()).unwrap()), "DTSTART keeps no 10 KB zone name");
    assert!(!prop_dts(e.get("EXDATE").unwrap()).into_iter().any(|d| long(&d)), "EXDATE dates keep no 10 KB zone name");
    let (a, b) = window();
    assert!(!expand(&f, "ics:t", "preset4", a, b).is_empty());
}

#[test]
fn l205_rdate_and_exdate_lists_are_capped_while_they_are_read() {
    // one RDATE line and one EXDATE line of 400,000 dates each: only the first 5,001 are read,
    // never a 400,000-entry list per property
    let n = 400_000;
    let d0 = chrono::NaiveDate::from_ymd_opt(1900, 1, 1).unwrap();
    let days: Vec<String> = (0..n).map(|k| (d0 + chrono::Duration::days(k % 36_000)).format("%Y%m%d").to_string()).collect();
    let list = days.join(",");
    let f = parse(&cal(&format!("BEGIN:VEVENT\r\nUID:r\r\nDTSTART;VALUE=DATE:20261216\r\nRDATE;VALUE=DATE:{list}\r\nEXDATE;VALUE=DATE:{list}\r\nSUMMARY:r\r\nEND:VEVENT\r\n"))).unwrap();
    let e = &f.events[0];
    // dates read, not time: one list stops at the cap, never all 400,000
    let (k, w) = work::of(|| prop_dts(e.get("RDATE").unwrap()).take(MAX_DATES_PER_EVENT + 1).count());
    assert_eq!((k, w.dates), (MAX_DATES_PER_EVENT + 1, MAX_DATES_PER_EVENT + 1), "one list read up to the cap only ({n} dates in it)");
    let (a, b) = window();
    let ((_, cut, _), w) = work::of(|| expand_checked(&f, "ics:t", "preset4", a, b));
    assert!(cut, "a list past the cap is reported");
    within("RDATE and EXDATE of 400,000 dates each", w, [21_000, 100, 100, 270]);
}

#[test]
fn l205_a_feed_of_many_busy_series_is_bounded_per_feed() {
    // 2,000 hourly series with an ordinary TZID (about 300 KB): 2 million occurrences in the
    // window. The per-feed budget stops the read early and reports it, never 10 s and 400 MB
    let mut body = String::new();
    for k in 0..2000 { body.push_str(&format!("BEGIN:VEVENT\r\nUID:h{k}\r\nDTSTART;TZID=Europe/Paris:20261201T{:02}0000\r\nDTEND;TZID=Europe/Paris:20261201T{:02}3000\r\nRRULE:FREQ=HOURLY\r\nSUMMARY:h\r\nEND:VEVENT\r\n", k % 24, k % 24)); }
    let f = parse(&cal(&body)).unwrap();
    assert!(body.len() < 330_000);
    let (a, b) = window();
    let ((evs, cut, capped), w) = work::of(|| expand_checked(&f, "ics:t", "preset4", a, b));
    // a busy feed, not a too complex one: known up to the first series skipped (in the days
    // read ahead of the window here, so no day of it reads as free)
    assert!(!cut && capped.is_some_and(|t| t < a), "more occurrences than the feed budget: cut {cut}, capped {capped:?}");
    assert!(evs.len() <= MAX_OCCURRENCES);
    // unbounded, it was 2 million conversions (10 s, 400 MB)
    within("2,000 hourly series, 300 KB", w, [8_000, 150_000, 66_000, 190_000]);
}

#[test]
fn l205_occurrences_next_to_the_window_count_in_the_feed_budget() {
    // the same work just before the window (1,000 minutes of each series in the 2 days read
    // ahead) and as RDATE lists: bounded the same way
    let (a, b) = window();
    let d = chrono::DateTime::from_timestamp(a - 86400 - 3600 * 20, 0).unwrap().naive_utc();
    let ds = d.format("%Y%m%dT%H%M%S");
    let rd: Vec<String> = (0..1000).map(|k| (d + chrono::Duration::minutes(k)).format("%Y%m%dT%H%M%S").to_string()).collect();
    let rd = rd.join(",");
    for (rule, max) in [("RRULE:FREQ=MINUTELY;COUNT=1000".to_string(), [8_000, 150_000, 62_000, 170_000]), (format!("RDATE;TZID=Europe/Paris:{rd}"), [44_000, 130_000, 100, 25_000])] {
        let n = if rule.starts_with("RDATE") { 300 } else { 2000 };
        let mut body = String::new();
        for k in 0..n { body.push_str(&format!("BEGIN:VEVENT\r\nUID:m{k}\r\nDTSTART;TZID=Europe/Paris:{ds}\r\nDTEND;TZID=Europe/Paris:{ds}\r\n{rule}\r\nSUMMARY:x\r\nEND:VEVENT\r\n")); }
        let f = parse(&cal(&body)).unwrap();
        let ((_, cut, capped), w) = work::of(|| expand_checked(&f, "ics:t", "preset4", a, b));
        // a1fb402: the RDATE lists of the series skipped past the budget were read (2.4x the time)
        within(&rule[..5], w, max);
        assert!(!cut && capped.is_some_and(|t| t <= a), "{} KB with {}: cut {cut}, capped {capped:?}", body.len() / 1024, &rule[..5]);
    }
}

#[test]
fn l205_one_series_that_reaches_the_cap_is_known_up_to_its_last_start() {
    // an hourly series has 1,000 occurrences before the window ends: a busy calendar, not a
    // work limit. The feed is known up to the last start kept
    let f = parse(&cal("BEGIN:VEVENT\r\nUID:h\r\nDTSTART:20261201T000000Z\r\nDTEND:20261201T003000Z\r\nRRULE:FREQ=HOURLY\r\nSUMMARY:h\r\nEND:VEVENT\r\n")).unwrap();
    let (a, b) = window();
    let (evs, cut, capped) = expand_checked(&f, "ics:t", "preset4", a, b);
    assert!(!cut, "one busy series is not too complex");
    let at = capped.expect("the series cap says where the feed stops");
    let last = evs.iter().map(|e| ts(&e.start_utc)).max().unwrap();
    assert_eq!(at, last, "known up to the series' last start");
    assert!(at < b - 86400, "the series stops before the window ends");
}

#[test]
fn l205_the_occurrence_cap_counts_after_duplicates() {
    // 1,000 meetings, then the same meeting sent twice, then one more on a later day: the copy
    // is not a dropped meeting, the feed is known up to the later one
    let d0 = chrono::NaiveDate::from_ymd_opt(2026, 12, 10).unwrap().and_hms_opt(0, 0, 0).unwrap();
    let ev = |uid: String, t: chrono::NaiveDateTime| format!("BEGIN:VEVENT\r\nUID:{uid}\r\nDTSTART:{}\r\nDTEND:{}\r\nSUMMARY:m\r\nEND:VEVENT\r\n", t.format("%Y%m%dT%H%M%SZ"), (t + chrono::Duration::minutes(20)).format("%Y%m%dT%H%M%SZ"));
    let mut body = String::new();
    for k in 0..1000 { body.push_str(&ev(format!("m{k}"), d0 + chrono::Duration::minutes(30 * k))); }
    body.push_str(&ev("m999".into(), d0 + chrono::Duration::minutes(30 * 999)));
    let later = chrono::NaiveDate::from_ymd_opt(2027, 1, 10).unwrap().and_hms_opt(12, 0, 0).unwrap();
    body.push_str(&ev("late".into(), later));
    let f = parse(&cal(&body)).unwrap();
    let (a, b) = window();
    let (evs, cut, capped) = expand_checked(&f, "ics:t", "preset4", a, b);
    assert!(!cut);
    assert_eq!(evs.len(), MAX_OCCURRENCES);
    assert_eq!(capped, Some(later.and_utc().timestamp()), "the first meeting really dropped");
}

#[test]
fn l205_an_all_day_cap_west_of_utc_is_on_its_own_date() {
    // UTC-5: 30 all-day events a day from 10 Dec. The cap drops the first ones of 12 Jan; the
    // feed is known up to the start of 12 Jan local time, not from 11 Jan 19:00
    let west = |d: chrono::NaiveDate| d.and_hms_opt(5, 0, 0).unwrap().and_utc().timestamp();
    let d0 = chrono::NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
    let mut body = String::new();
    for k in 0..1110 { let d = d0 + chrono::Duration::days(k / 30); body.push_str(&format!("BEGIN:VEVENT\r\nUID:a{k}\r\nDTSTART;VALUE=DATE:{}\r\nSUMMARY:a\r\nEND:VEVENT\r\n", d.format("%Y%m%d"))); }
    let f = parse(&cal(&body)).unwrap();
    let (a, b) = window();
    let (evs, cut, capped) = expand_in(&f, "ics:t", "preset4", a, b, &west);
    assert!(!cut);
    assert_eq!(evs.len(), MAX_OCCURRENCES);
    assert_eq!(capped, Some(west(chrono::NaiveDate::from_ymd_opt(2027, 1, 12).unwrap())), "known up to 12 Jan, local");
}

#[test]
fn last_rdate_values_outside_the_window_are_not_counted() {
    // 600 class series, each 34 past RDATE values and one date in the window (21,000 values in
    // all), then a plain meeting: 34f0343 read it in full, the feed budget must not cut it
    let mut body = String::new();
    let d0 = chrono::NaiveDate::from_ymd_opt(2026, 6, 1).unwrap();
    for k in 0..600 {
        let mut rd: Vec<String> = (1..35).map(|w| (d0 + chrono::Duration::days(w * 5)).format("%Y%m%dT100000Z").to_string()).collect();
        rd.push(format!("202612{:02}T{:02}0000Z", 10 + (k % 20), 8 + (k % 10)));
        body.push_str(&format!("BEGIN:VEVENT\r\nUID:c{k}\r\nDTSTART:20260601T100000Z\r\nDTEND:20260601T110000Z\r\nRDATE:{}\r\nSUMMARY:class\r\nEND:VEVENT\r\n", rd.join(",")));
    }
    body.push_str("BEGIN:VEVENT\r\nUID:plain\r\nDTSTART:20261222T090000Z\r\nDTEND:20261222T100000Z\r\nSUMMARY:plain\r\nEND:VEVENT\r\n");
    let f = parse(&cal(&body)).unwrap();
    let (a, b) = window();
    let (evs, cut, capped) = expand_checked(&f, "ics:t", "preset4", a, b);
    assert!(!cut && capped.is_none(), "600 meetings in the window: read in full (cut {cut}, capped {capped:?})");
    assert_eq!(evs.len(), 601);
    assert!(evs.iter().any(|e| e.title == "plain"));
}

#[test]
fn last_a_feed_past_the_budget_keeps_its_plain_meetings_and_is_known_up_to_the_first_series_skipped() {
    // 20 minutely series of 999 occurrences in the 2 days read ahead of the window (19,980),
    // then 10 daily series from 10 Jan (13 each in the days read): the second one passes 20,000
    // and is skipped with the rest. A plain meeting after them is still read; the feed is busy,
    // not too complex, and known up to 10 Jan 10:00 (the first start of the first series skipped)
    let mut body = String::new();
    for k in 0..20 { body.push_str(&format!("BEGIN:VEVENT\r\nUID:m{k}\r\nDTSTART:20261207T000000Z\r\nDTEND:20261207T000100Z\r\nRRULE:FREQ=MINUTELY;COUNT=999\r\nSUMMARY:m\r\nEND:VEVENT\r\n")); }
    for k in 0..10 { body.push_str(&format!("BEGIN:VEVENT\r\nUID:j{k}\r\nDTSTART:20270110T100000Z\r\nDTEND:20270110T103000Z\r\nRRULE:FREQ=DAILY\r\nSUMMARY:late\r\nEND:VEVENT\r\n")); }
    body.push_str("BEGIN:VEVENT\r\nUID:plain\r\nDTSTART:20270115T090000Z\r\nDTEND:20270115T100000Z\r\nSUMMARY:plain\r\nEND:VEVENT\r\n");
    let f = parse(&cal(&body)).unwrap();
    let (a, b) = window();
    let (evs, cut, capped) = expand_checked(&f, "ics:t", "preset4", a, b);
    assert!(!cut, "only the size: not too complex");
    assert_eq!(capped, Some(ts("2027-01-10T10:00:00Z")), "known up to the first start skipped");
    assert!(evs.iter().any(|e| e.title == "plain"), "a plain meeting after the budget is still read");
    assert!(evs.iter().any(|e| e.id.contains("::j0::")), "the series read before the budget is kept");
    assert!(!evs.iter().any(|e| e.id.contains("::j1::")), "the series past the budget is skipped whole");
}

#[test]
fn last_many_weekly_series_past_the_budget_are_busy_not_too_complex() {
    // 3,000 weekly series (about 21,000 occurrences in the window read), then a plain meeting
    let mut body = String::new();
    for k in 0..3000 { body.push_str(&format!("BEGIN:VEVENT\r\nUID:w{k}\r\nDTSTART;TZID=Europe/Paris:20260907T{:02}0000\r\nDTEND;TZID=Europe/Paris:20260907T{:02}3000\r\nRRULE:FREQ=WEEKLY;BYDAY={}\r\nSUMMARY:w\r\nEND:VEVENT\r\n", 8 + k % 10, 8 + k % 10, ["MO", "TU", "WE", "TH", "FR"][k % 5])); }
    body.push_str("BEGIN:VEVENT\r\nUID:plain\r\nDTSTART:20261209T050000Z\r\nDTEND:20261209T053000Z\r\nSUMMARY:plain\r\nEND:VEVENT\r\n");
    let f = parse(&cal(&body)).unwrap();
    let (a, b) = window();
    let ((evs, cut, capped), w) = work::of(|| expand_checked(&f, "ics:t", "preset4", a, b));
    assert!(!cut, "size only: reported like the 1,000 cap");
    assert!(capped.is_some(), "the feed says where it stops being known");
    assert!(evs.iter().any(|e| e.title == "plain"));
    within("3,000 weekly series", w, [13_000, 140_000, 54_000, 420_000]);
}

#[test]
fn last_a_long_rdate_occurrence_that_reaches_into_the_window_is_kept() {
    // a 5-day trip from 5 Dec (DTSTART) and again from 4 Dec (RDATE): both reach into the
    // window from before the days read, and stay shown like before the budget
    let f = parse(&cal("BEGIN:VEVENT\r\nUID:trip\r\nDTSTART:20261205T080000Z\r\nDTEND:20261210T080000Z\r\nRDATE:20261204T120000Z\r\nSUMMARY:trip\r\nEND:VEVENT\r\n")).unwrap();
    let (a, b) = window();
    let (evs, cut, capped) = expand_checked(&f, "ics:t", "preset4", a, b);
    assert!(!cut && capped.is_none());
    let mut starts: Vec<&str> = evs.iter().map(|e| e.start_utc.as_str()).collect();
    starts.sort();
    assert_eq!(starts.len(), 2, "{starts:?}");
}

// daily series whose days are almost all excluded (EXDATE): one meeting each in the window
fn polish_exdate_feed(n: usize) -> Feed {
    let mut body = String::new();
    let d0 = chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
    for k in 0..n {
        let keep = d0 + chrono::Duration::days(9 + (k % 30) as i64);
        let ex: Vec<String> = (0..60).map(|i| d0 + chrono::Duration::days(i)).filter(|d| *d != keep).map(|d| d.format("%Y%m%dT090000Z").to_string()).collect();
        body.push_str(&format!("BEGIN:VEVENT\r\nUID:x{k}\r\nDTSTART:20261201T090000Z\r\nDTEND:20261201T093000Z\r\nRRULE:FREQ=DAILY\r\nEXDATE:{}\r\nSUMMARY:x{k}\r\nEND:VEVENT\r\n", ex.join(",")));
    }
    body.push_str("BEGIN:VEVENT\r\nUID:plain\r\nDTSTART:20261222T090000Z\r\nDTEND:20261222T100000Z\r\nSUMMARY:plain\r\nEND:VEVENT\r\n");
    parse(&cal(&body)).unwrap()
}

#[test]
fn polish_the_recurring_budget_counts_the_meetings_left_after_exdate() {
    // 440 daily series with every day but one excluded: 440 meetings, read in full by 34f0343.
    // Counted before EXDATE (21,000 starts) the budget skipped the last ones without an error
    let (a, b) = window();
    let (evs, cut, capped) = expand_checked(&polish_exdate_feed(440), "ics:t", "preset4", a, b);
    assert!(!cut && capped.is_none(), "440 meetings: read in full ({} shown, cut {cut}, capped {capped:?})", evs.len());
    assert_eq!(evs.len(), 441);
}

#[test]
fn polish_the_recurring_budget_counts_a_repeated_date_once() {
    // 6 series listing their own date 4,000 times (a broken exporter): one meeting each
    let mut body = String::new();
    for k in 0..6 {
        let rd: Vec<String> = (0..4000).map(|_| format!("202612{:02}T100000Z", 10 + k)).collect();
        body.push_str(&format!("BEGIN:VEVENT\r\nUID:d{k}\r\nDTSTART:202612{:02}T100000Z\r\nDTEND:202612{:02}T110000Z\r\nRDATE:{}\r\nSUMMARY:d\r\nEND:VEVENT\r\n", 10 + k, 10 + k, rd.join(",")));
    }
    body.push_str("BEGIN:VEVENT\r\nUID:plain\r\nDTSTART:20261222T090000Z\r\nDTEND:20261222T100000Z\r\nSUMMARY:plain\r\nEND:VEVENT\r\n");
    let (a, b) = window();
    let (evs, cut, capped) = expand_checked(&parse(&cal(&body)).unwrap(), "ics:t", "preset4", a, b);
    assert!(!cut && capped.is_none(), "7 meetings: read in full ({} shown, cut {cut}, capped {capped:?})", evs.len());
    assert_eq!(evs.len(), 7);
}

#[test]
fn polish_series_emptied_by_exdate_stay_bounded() {
    // 2,000 minutely series of 1,000 starts in the days read ahead, each removed by one date
    // EXDATE, in a time zone (about 400 KB): never counted as meetings, so the feed budget bounds
    // the time zone conversions
    let (a, b) = window();
    let d = chrono::DateTime::from_timestamp(a - 2 * 86400, 0).unwrap().naive_utc();
    let ds = d.format("%Y%m%dT%H%M%S");
    let ex = format!("{},{}", d.format("%Y%m%d"), (d + chrono::Duration::days(1)).format("%Y%m%d"));
    let mut body = String::new();
    for k in 0..2000 { body.push_str(&format!("BEGIN:VEVENT\r\nUID:e{k}\r\nDTSTART;TZID=Europe/Paris:{ds}\r\nDTEND;TZID=Europe/Paris:{ds}\r\nRRULE:FREQ=MINUTELY;COUNT=1000\r\nEXDATE;VALUE=DATE:{ex}\r\nSUMMARY:e\r\nEND:VEVENT\r\n")); }
    body.push_str("BEGIN:VEVENT\r\nUID:plain\r\nDTSTART:20261222T090000Z\r\nDTEND:20261222T100000Z\r\nSUMMARY:plain\r\nEND:VEVENT\r\n");
    let f = parse(&cal(&body)).unwrap();
    let ((evs, _, _), w) = work::of(|| expand_checked(&f, "ics:t", "preset4", a, b));
    assert!(evs.iter().any(|e| e.title == "plain"));
    within("2,000 series emptied by a date EXDATE", w, [16_000, 8_100, 2_100_000, 220_000]);
}

/// A feed past the budget is known up to a time: every meeting it leaves out (each event read
/// alone, with no feed budget, shows them) starts there or later, and that time is not in the
/// days read ahead of the window when no meeting is left out there
fn polish_known_until(events: &[String]) -> i64 {
    let (a, b) = window();
    let (evs, cut, capped) = expand_checked(&parse(&cal(&events.concat())).unwrap(), "ics:t", "preset4", a, b);
    assert!(!cut, "only the size: not too complex");
    let at = capped.expect("past the budget: known up to a time");
    let shown: std::collections::HashSet<&str> = evs.iter().map(|e| e.id.as_str()).collect();
    let mut first_left_out = i64::MAX;
    for ev in events {
        for e in expand(&parse(&cal(ev)).unwrap(), "ics:t", "preset4", a, b) {
            if !shown.contains(e.id.as_str()) { first_left_out = first_left_out.min(ts(&e.start_utc)); }
        }
    }
    assert!(at <= first_left_out, "known until {at}, a meeting left out at {first_left_out}");
    assert!(at >= a.min(first_left_out), "known until {at}: in the days read ahead of the window ({a})");
    at
}

#[test]
fn polish_a_series_skipped_past_the_budget_is_known_from_its_first_meeting_in_the_window() {
    // 19,980 counted starts, then weekly Tuesday series (12:00 UTC from 3 Nov, 7 starts in the
    // days read): the third one passes the budget, the fourth comes after it. Their last start
    // ahead of the window (8 Dec) ends before it: the feed is known up to 15 Dec, not 8 Dec
    let mut events: Vec<String> = (0..20).map(|k| format!("BEGIN:VEVENT\r\nUID:m{k}\r\nDTSTART:20261207T000000Z\r\nDTEND:20261207T000100Z\r\nRRULE:FREQ=MINUTELY;COUNT=999\r\nSUMMARY:m\r\nEND:VEVENT\r\n")).collect();
    for k in 0..4 { events.push(format!("BEGIN:VEVENT\r\nUID:t{k}\r\nDTSTART:20261103T120000Z\r\nDTEND:20261103T130000Z\r\nRRULE:FREQ=WEEKLY\r\nSUMMARY:t\r\nEND:VEVENT\r\n")); }
    events.push("BEGIN:VEVENT\r\nUID:plain\r\nDTSTART:20261222T090000Z\r\nDTEND:20261222T100000Z\r\nSUMMARY:plain\r\nEND:VEVENT\r\n".into());
    assert_eq!(polish_known_until(&events), ts("2026-12-15T12:00:00Z"));
}

#[test]
fn polish_many_weekly_series_past_the_budget_are_known_up_to_the_first_meeting_left_out() {
    // the reviewer's probe: 3,000 weekly series (Paris), then a plain meeting
    let mut events: Vec<String> = (0..3000).map(|k| format!("BEGIN:VEVENT\r\nUID:w{k}\r\nDTSTART;TZID=Europe/Paris:20260907T{:02}0000\r\nDTEND;TZID=Europe/Paris:20260907T{:02}3000\r\nRRULE:FREQ=WEEKLY;BYDAY={}\r\nSUMMARY:w\r\nEND:VEVENT\r\n", 8 + k % 10, 8 + k % 10, ["MO", "TU", "WE", "TH", "FR"][k % 5])).collect();
    events.push("BEGIN:VEVENT\r\nUID:plain\r\nDTSTART:20261209T060000Z\r\nDTEND:20261209T063000Z\r\nSUMMARY:plain\r\nEND:VEVENT\r\n".into());
    polish_known_until(&events);
}

#[test]
fn polish_daily_series_skipped_past_the_budget_are_known_from_the_window() {
    // the reviewer's probe: 450 daily series of 4 from 9 Dec, then 450 daily series from 1 Nov
    // (12:00 UTC), read in file order: the ones past the budget meet first on 9 Dec at 12:00
    let mut events: Vec<String> = (0..450).map(|k| format!("BEGIN:VEVENT\r\nUID:a{k}\r\nDTSTART:20261209T{:02}{:02}00Z\r\nDTEND:20261209T{:02}{:02}00Z\r\nRRULE:FREQ=DAILY;COUNT=4\r\nSUMMARY:a\r\nEND:VEVENT\r\n", k / 60 % 24, k % 60, k / 60 % 24, k % 60)).collect();
    events.extend((0..450).map(|k| format!("BEGIN:VEVENT\r\nUID:b{k}\r\nDTSTART:20261101T120000Z\r\nDTEND:20261101T123000Z\r\nRRULE:FREQ=DAILY\r\nSUMMARY:b\r\nEND:VEVENT\r\n")));
    assert_eq!(polish_known_until(&events), ts("2026-12-09T12:00:00Z"));
}

#[test]
fn polish_starts_removed_after_their_time_zone_conversion_stay_bounded() {
    // the delta check's probes (about 300 KB each, Paris): 1,000 series sharing one UID whose
    // 1,000 overrides remove every start, and 1,000 series repeating one time 1,000 times
    // (BYHOUR, BYMINUTE and BYSECOND listed 10 times), each with a timed EXDATE. None is shown,
    // so the recurring budget never counts them: the conversions themselves are bounded
    let d0 = chrono::NaiveDate::from_ymd_opt(2026, 12, 9).unwrap().and_hms_opt(0, 0, 0).unwrap();
    let mut shared = String::new();
    for i in 0..1000 { let s = (d0 + chrono::Duration::minutes(i)).format("%Y%m%dT%H%M%S"); shared.push_str(&format!("BEGIN:VEVENT\r\nUID:x\r\nRECURRENCE-ID;TZID=Europe/Paris:{s}\r\nDTSTART;TZID=Europe/Paris:{s}\r\nDTEND;TZID=Europe/Paris:{s}\r\nSUMMARY:o\r\nEND:VEVENT\r\n")); }
    for _ in 0..1000 { shared.push_str("BEGIN:VEVENT\r\nUID:x\r\nDTSTART;TZID=Europe/Paris:20261209T000000\r\nDTEND;TZID=Europe/Paris:20261209T000100\r\nRRULE:FREQ=MINUTELY;COUNT=1000\r\nEXDATE;TZID=Europe/Paris:20261201T000000\r\nSUMMARY:m\r\nEND:VEVENT\r\n"); }
    let mut repeated = String::new();
    for k in 0..1000 { repeated.push_str(&format!("BEGIN:VEVENT\r\nUID:h{k}\r\nDTSTART;TZID=Europe/Paris:20261209T090000\r\nDTEND;TZID=Europe/Paris:20261209T093000\r\nRRULE:FREQ=DAILY;COUNT=1000;BYHOUR=9,9,9,9,9,9,9,9,9,9;BYMINUTE=0,0,0,0,0,0,0,0,0,0;BYSECOND=0,0,0,0,0,0,0,0,0,0\r\nEXDATE;TZID=Europe/Paris:20261201T000000\r\nSUMMARY:h\r\nEND:VEVENT\r\n")); }
    let plain = "BEGIN:VEVENT\r\nUID:plain\r\nDTSTART:20261222T090000Z\r\nDTEND:20261222T100000Z\r\nSUMMARY:plain\r\nEND:VEVENT\r\n";
    let (a, b) = window();
    for (tag, body, max) in [("shared UID", shared, [13_000, 120_000, 2_100_000, 320_000]), ("repeated time", repeated, [6_100, 110_000, 2_700_000, 110_000])] {
        let f = parse(&cal(&(body.clone() + plain))).unwrap();
        let ((evs, _, _), w) = work::of(|| expand_checked(&f, "ics:t", "preset4", a, b));
        assert!(evs.iter().any(|e| e.title == "plain"), "{tag}: a plain meeting is still read");
        // d8b50c0 (unbounded): 4.9 s alone on the ARM64 dev PC
        within(tag, w, max);
    }
}

/// 21 minutely series of 999 starts from `from` (20,979 counted): the next series is skipped
fn polish_budget_filler(from: &str) -> String {
    (0..21).map(|k| format!("BEGIN:VEVENT\r\nUID:m{k}\r\nDTSTART:{from}\r\nDTEND:{from}\r\nRRULE:FREQ=MINUTELY;COUNT=999\r\nSUMMARY:m\r\nEND:VEVENT\r\n")).collect()
}

#[test]
fn polish_a_skipped_series_in_a_clock_change_gap_is_known_from_its_earliest_meeting() {
    // Adelaide skips 02:00-03:00 on 4 Oct: 02:30 is read as 03:30 (17:00 UTC) and 03:00 is
    // 16:30 UTC, so the first start in wall order is not the first meeting
    let (a, b) = (ts("2026-10-01T00:00:00Z"), ts("2026-11-12T00:00:00Z"));
    let ev = "BEGIN:VEVENT\r\nUID:adel\r\nDTSTART;TZID=Australia/Adelaide:20261004T023000\r\nDTEND;TZID=Australia/Adelaide:20261004T024500\r\nRRULE:FREQ=MINUTELY;INTERVAL=30;COUNT=2\r\nSUMMARY:adel\r\nEND:VEVENT\r\n";
    let (_, cut, capped) = expand_checked(&parse(&cal(&(polish_budget_filler("20260929T000000Z") + ev))).unwrap(), "ics:t", "preset4", a, b);
    let first = expand(&parse(&cal(ev)).unwrap(), "ics:t", "preset4", a, b).iter().map(|e| ts(&e.start_utc)).min().unwrap();
    assert!(!cut && capped.is_some_and(|t| t <= first), "known until {capped:?}, first meeting left out {first}");
}

#[test]
fn polish_a_skipped_all_day_series_with_dates_in_other_zones_is_known_from_its_local_date() {
    // an all-day series with RDATE values in two zones (Kiritimati is UTC+14): its 15 Dec 13:30
    // there is 14 Dec on the UTC calendar, the date the event is shown on; Paris day starts
    let paris_day = |d: NaiveDate| d.and_time(NaiveTime::MIN).and_utc().timestamp() - 3600;
    let mut rd = vec!["RDATE;TZID=Pacific/Kiritimati:20261215T133000".to_string()];
    for i in 0..25 { rd.push(format!("RDATE:202612{:02}T{:02}0000Z", 15 + i / 2, 14 + i % 2)); }
    let ev = format!("BEGIN:VEVENT\r\nUID:mix\r\nDTSTART;VALUE=DATE:20261201\r\nDTEND;VALUE=DATE:20261202\r\n{}\r\nSUMMARY:mix\r\nEND:VEVENT\r\n", rd.join("\r\n"));
    let mut body: String = (0..20).map(|k| format!("BEGIN:VEVENT\r\nUID:m{k}\r\nDTSTART:20261207T000000Z\r\nDTEND:20261207T000100Z\r\nRRULE:FREQ=MINUTELY;COUNT=999\r\nSUMMARY:m\r\nEND:VEVENT\r\n")).collect();
    body.push_str(&ev);
    let (a, b) = window();
    let (_, cut, capped) = expand_in(&parse(&cal(&body)).unwrap(), "ics:t", "preset4", a, b, &paris_day);
    assert!(!cut && capped.is_some_and(|t| t <= paris_day(NaiveDate::from_ymd_opt(2026, 12, 14).unwrap())), "known until {capped:?}: after the start of 14 Dec in Paris");
}

#[test]
fn polish_a_skipped_all_day_event_without_length_counts_as_one_day() {
    // DTEND equal to DTSTART on an all-day event is one day (as shown); a window that starts at
    // 15:00 still leaves that day out
    let (a, b) = (ts("2026-12-09T15:00:00Z"), ts("2027-01-20T15:00:00Z"));
    let ev = "BEGIN:VEVENT\r\nUID:ad0\r\nDTSTART;VALUE=DATE:20261209\r\nDTEND;VALUE=DATE:20261209\r\nRRULE:FREQ=DAILY;COUNT=1\r\nSUMMARY:ad0\r\nEND:VEVENT\r\n";
    assert_eq!(expand(&parse(&cal(ev)).unwrap(), "ics:t", "preset4", a, b).len(), 1, "shown when read alone");
    let (_, cut, capped) = expand_checked(&parse(&cal(&(polish_budget_filler("20261208T000000Z") + ev))).unwrap(), "ics:t", "preset4", a, b);
    assert!(!cut && capped.is_some_and(|t| t <= ts("2026-12-09T00:00:00Z")), "known until {capped:?}: the all-day meeting of 9 Dec is left out");
}

#[test]
fn polish_an_all_day_series_mixing_dates_and_floating_times_takes_the_safe_bound() {
    // DATE values and floating times both read as local, but an all-day occurrence keeps a DATE
    // as written and moves a floating time to its UTC date: east of UTC that date is the day
    // before, so the wall order says nothing and the bound is the one for mixed zones
    let f = parse(&cal("BEGIN:VEVENT\r\nUID:mix\r\nDTSTART;VALUE=DATE:20261215\r\nSUMMARY:mix\r\nEND:VEVENT\r\n")).unwrap();
    let d = |s: &str| NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M").unwrap();
    let starts = [Dt::Date(NaiveDate::from_ymd_opt(2026, 12, 15).unwrap()), Dt::Wall(d("2026-12-15T05:00"), None)];
    let got = first_start_key(&starts, &f.events[0], 86400, true, &|a, _| a, ts("2026-12-09T00:00:00Z"));
    assert!(got.is_some_and(|t| t <= ts("2026-12-14T00:00:00Z")), "{got:?}: later than 14 Dec, the UTC date of 15 Dec 05:00 at UTC+9");
}

#[test]
fn polish_series_that_end_near_the_window_stay_bounded() {
    // the third delta check's probe, made larger: 2,000 Paris minutely series that end by UNTIL
    // in the days read ahead, each removed by a date EXDATE (about 400 KB). Every start next to
    // UNTIL is converted to check it: those conversions share the feed's budget
    let mut body = String::new();
    for k in 0..2000 { body.push_str(&format!("BEGIN:VEVENT\r\nUID:u{k}\r\nDTSTART;TZID=Europe/Paris:20261207T000000\r\nDTEND;TZID=Europe/Paris:20261207T000000\r\nRRULE:FREQ=MINUTELY;UNTIL=20261207T163000Z\r\nEXDATE;VALUE=DATE:20261207\r\nSUMMARY:u\r\nEND:VEVENT\r\n")); }
    body.push_str("BEGIN:VEVENT\r\nUID:plain\r\nDTSTART:20261222T090000Z\r\nDTEND:20261222T100000Z\r\nSUMMARY:plain\r\nEND:VEVENT\r\n");
    let f = parse(&cal(&body)).unwrap();
    let (a, b) = window();
    let ((evs, cut, _), w) = work::of(|| expand_checked(&f, "ics:t", "preset4", a, b));
    assert!(cut, "past the conversion budget the feed is reported, never free time");
    assert!(evs.iter().any(|e| e.title == "plain"));
    // d6f443b (each start next to UNTIL converted outside the budget): 4.1 s alone on ARM64
    within("2,000 minutely series ending by UNTIL", w, [17_000, 120_000, 110_000, 220_000]);
}

/// 2.0.12, guarantee 4 (no crash): non-ASCII where the parser cuts text by bytes. Each property
/// once in Chinese and emoji, with a 3-byte character across the byte where an ASCII cut falls
#[test]
fn zh15_chinese_and_emoji_in_every_cut_field_never_panic() {
    let long: String = "季度规划会议🌴".repeat(200);
    let feed = format!("BEGIN:VCALENDAR\r\nX-WR-CALNAME:团队日历🌊\r\nBEGIN:VEVENT\r\nUID:中文-1\r\nDTSTART:20261216T090000Z\r\nDTEND:20261216T100000Z\r\n\
SUMMARY:{long}\r\nLOCATION:上海 · 4.2 会议室\r\nDESCRIPTION:加入会议 https://teams.microsoft.com/l/meetup-join/19%3ameeting_abc%40thread.v2/0 详情\r\n\
ORGANIZER;CN=王芳:mailto€€€x\r\nATTENDEE;CN=李明:abcdef€x@example.com\r\nATTENDEE:ma€\r\n\
RRULE:FREQ=WEEKLY;BYDAY=1€,€,MO,中文,2🌴;COUNT=3\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:中文-2\r\nDTSTART;VALUE=DATE:2026121€\r\nSUMMARY:年假\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n");
    let f = parse(&feed).unwrap();
    let (a, b) = window();
    let evs = expand(&f, "ics:t", "preset4", a, b);
    let e = evs.iter().find(|e| e.title.starts_with("季度")).expect("the meeting is read");
    assert!(long.starts_with(e.title.as_str()) && e.title.chars().count() == 512, "the title cut by its cap, on a character: {}", e.title.chars().count());
    assert_eq!(calendar_name(&f).as_deref(), Some("团队日历🌊"));
    assert_eq!(strip_mailto("abcdef€x"), "abcdef€x");
    assert_eq!(strip_mailto("mailto:王芳@example.com"), "王芳@example.com");
}

// ---- 2.0.12 review: a huge DURATION crashed every sync (pre-existing since 2.0.x) ----

fn one_event(dtstart: &str, duration: &str) -> String {
    cal(&format!("BEGIN:VEVENT\r\nUID:big\r\n{dtstart}\r\nDURATION:{duration}\r\nSUMMARY:big\r\nEND:VEVENT\r\n"))
}

#[test]
fn r212_a_huge_duration_never_crashes_and_stays_busy_to_the_end_of_the_window() {
    let (a, b) = window();
    for (st, d) in [("DTSTART:20261216T100000Z", "P99999999D"), ("DTSTART:20261216T100000Z", "PT192026121630M"), ("DTSTART:20261216T100000Z", "P1000000000D"),
                    ("DTSTART;VALUE=DATE:20261216", "P1000000000D"), ("DTSTART:20261216T100000Z", "P99999999999999999999W"), ("DTSTART;TZID=Europe/Dublin:20261216T100000", "PT99999999999999999999S")] {
        let f = parse(&one_event(st, d)).unwrap();
        let (evs, _, _) = expand_checked(&f, "ics:t", "preset4", a, b);
        assert_eq!(evs.len(), 1, "{st} {d}: the event is kept");
        let e = &evs[0];
        // never shrunk: the rest of the window reads busy, not free
        assert!(ts(&e.end_utc) >= b, "{st} {d}: ends {} before the window end", e.end_utc);
    }
}

#[test]
fn r212_durations_saturate_at_a_hundred_years() {
    let cap = 36_500 * 86_400;
    assert_eq!(parse_duration("P99999999D"), Some(cap));
    assert_eq!(parse_duration("P1000000000D"), Some(cap));
    assert_eq!(parse_duration("PT192026121630M"), Some(cap));
    assert_eq!(parse_duration("P99999999999999999999W"), Some(cap), "a number past i64 saturates, it is never dropped");
    assert_eq!(parse_duration("-P1000000000D"), Some(-cap));
    // ordinary values are unchanged
    assert_eq!(parse_duration("PT1H30M"), Some(5400));
    assert_eq!(parse_duration("P1W2D"), Some(9 * 86400));
    assert_eq!(parse_duration("P36500D"), Some(cap));
    assert_eq!(parse_duration("PX"), None);
}

#[test]
fn r212_instants_out_of_range_never_panic() {
    for t in [i64::MIN, i64::MIN / 2, -62_135_596_801, 253_402_300_800, i64::MAX / 2, i64::MAX] { assert!(!iso(t).is_empty()); }
    assert_eq!(iso(0), "1970-01-01T00:00:00Z");
    // an all-day occurrence placed on a timed start at the edge of the calendar, a day count past it
    let f = parse(&one_event("DTSTART;VALUE=DATE:99991231", "P1D")).unwrap();
    let e = &f.events[0];
    for (start, dur) in [(Dt::Utc(NaiveDate::from_ymd_opt(9999, 12, 31).unwrap().and_hms_opt(23, 0, 0).unwrap()), i64::MAX), (Dt::Date(NaiveDate::from_ymd_opt(9999, 12, 31).unwrap()), 400 * 86400),
                         (Dt::Utc(NaiveDate::from_ymd_opt(1, 1, 1).unwrap().and_hms_opt(0, 0, 0).unwrap()), i64::MIN)] {
        for all_day in [true, false] {
            let (s, x) = occ_bounds(&Occ { src: e, start: start.clone(), dur_s: dur, all_day });
            assert!(x > s, "{start:?} {dur} {all_day}: {s}..{x}");
        }
    }
}

/// Seeded ICS feeds built from hostile pieces (2.0.12 review fuzz, kept as a test): dates at the
/// edges of the calendar and in clock-change gaps, odd zones, huge or broken DURATION, DTEND and
/// rule parts, CJK text in every field. No feed may panic, and every event read keeps a real
/// start and an end after it. `cargo test` runs 20,000 feeds; r212_fuzz_long runs 500,000.
fn fuzz_feed(seed: u64) -> String {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut r = move |n: usize| -> usize { x ^= x << 13; x ^= x >> 7; x ^= x << 17; (x % n as u64) as usize };
    let pick = |r: &mut dyn FnMut(usize) -> usize, v: &[&str]| -> String { v[r(v.len())].to_string() };
    let num = |r: &mut dyn FnMut(usize) -> usize| -> String {
        match r(6) { 0 => "0".into(), 1 => (r(10) + 1).to_string(), 2 => (r(400)).to_string(), 3 => "99999999".into(), 4 => "99999999999999999999".into(), _ => (r(100_000) as u64 * 1_000_003).to_string() }
    };
    let date = |r: &mut dyn FnMut(usize) -> usize| -> String {
        let y = [0, 1, 1970, 2025, 2026, 2026, 2026, 2027, 2027, 9998, 9999][r(11)];
        let (m, d) = if r(8) == 0 { (r(14), r(33)) } else { ([12, 1][r(2)], 1 + r(28)) };
        format!("{y:04}{:02}{:02}", m % 100, d % 100)
    };
    let time = |r: &mut dyn FnMut(usize) -> usize| -> String {
        if r(10) == 0 { format!("T{:02}{:02}{:02}", r(26), r(61), r(62)) } else { format!("T{:02}{:02}00", r(24), [0, 15, 30, 45][r(4)]) }
    };
    let zones = ["Europe/Dublin", "Asia/Shanghai", "America/New_York", "Pacific/Kiritimati", "Pacific/Pago_Pago", "中国标准时间", "Nope/Zone", "W. Europe Standard Time", "China Standard Time", ""];
    let dtprop = |r: &mut dyn FnMut(usize) -> usize, name: &str| -> String {
        match r(6) {
            0 => format!("{name};VALUE=DATE:{}", date(r)),
            1 => format!("{name}:{}", date(r)),
            2 => format!("{name}:{}{}Z", date(r), time(r)),
            3 => format!("{name}:{}{}", date(r), time(r)),
            4 => format!("{name};TZID={}:{}{}", zones[r(zones.len())], date(r), time(r)),
            _ => format!("{name}:2027{:02}{:02}T013000", [3, 10][r(2)], 20 + r(12)),
        }
    };
    let dur = |r: &mut dyn FnMut(usize) -> usize| -> String {
        let mut s = String::from(["", "-", "+", " "][r(4)]);
        s.push('P');
        for _ in 0..1 + r(3) {
            if r(3) == 0 { s.push('T'); }
            s.push_str(&num(r));
            s.push(['W', 'D', 'H', 'M', 'S', 'Y', '时'][r(7)]);
        }
        s
    };
    let mut body = String::new();
    for i in 0..1 + r(4) {
        body.push_str("BEGIN:VEVENT\r\n");
        body.push_str(&format!("UID:u{}\r\n", r(3) + i * (r(2))));
        body.push_str(&dtprop(&mut r, "DTSTART")); body.push_str("\r\n");
        match r(4) { 0 => { body.push_str(&dtprop(&mut r, "DTEND")); body.push_str("\r\n"); } 1 | 2 => body.push_str(&format!("DURATION:{}\r\n", dur(&mut r))), _ => {} }
        if r(3) == 0 {
            let freq = pick(&mut r, &["DAILY", "WEEKLY", "MONTHLY", "YEARLY", "DAILY", "WEEKLY", "HOURLY", "MINUTELY", "SECONDLY", "每天"]);
            let mut rule = format!("RRULE:FREQ={freq}");
            let fast = matches!(freq.as_str(), "HOURLY" | "MINUTELY" | "SECONDLY");
            if fast || r(3) == 0 { rule.push_str(&format!(";COUNT={}", if fast { r(40) } else { r(5000) })); }
            if r(3) == 0 { rule.push_str(&format!(";INTERVAL={}", num(&mut r))); }
            if r(4) == 0 { rule.push_str(&format!(";UNTIL={}{}", date(&mut r), if r(2) == 0 { time(&mut r) + "Z" } else { String::new() })); }
            if r(3) == 0 { rule.push_str(&format!(";BYDAY={}", pick(&mut r, &["MO,WE,FR", "1MO,-1FR", "周一", "+53SU,99TU", "-5SA", "MO,周二,TU", "", "SU"]))); }
            if r(4) == 0 { rule.push_str(&format!(";BYMONTHDAY={}", pick(&mut r, &["1,15,-1", "31", "0", "-32", "30,31", "二"]))); }
            if r(5) == 0 { rule.push_str(&format!(";BYSETPOS={}", pick(&mut r, &["1", "-1", "0", "366", "-367"]))); }
            if r(5) == 0 { rule.push_str(&format!(";BYMONTH={}", pick(&mut r, &["2", "13", "0", "1,12", "十二"]))); }
            if r(6) == 0 { rule.push_str(&format!(";BYYEARDAY={}", pick(&mut r, &["1", "-1", "366", "60"]))); }
            if r(6) == 0 { rule.push_str(&format!(";BYWEEKNO={}", pick(&mut r, &["1", "53", "-1", "20"]))); }
            if r(6) == 0 { rule.push_str(&format!(";WKST={}", pick(&mut r, &["SU", "MO", "周日"]))); }
            body.push_str(&rule); body.push_str("\r\n");
        }
        for _ in 0..r(3) { let k = r(3); let p = dtprop(&mut r, ["RDATE", "EXDATE", "RECURRENCE-ID"][k]); body.push_str(&p); body.push_str("\r\n"); }
        body.push_str(&format!("SUMMARY:{}\r\n", pick(&mut r, &["周会", "会议 🌴", "x", "", "\u{200b}\u{fe0f}", "a\\nb\\,c"])));
        if r(3) == 0 { body.push_str(&format!("ATTENDEE;CN={}:{}\r\n", pick(&mut r, &["张三", "", "李四<a@x.com>"]), pick(&mut r, &["mailto:张三@例子.公司", "MAILTO:a@x.com", "mailto:", "邮件:a@x.com", "mail"]))); }
        if r(4) == 0 { body.push_str(&format!("X-MICROSOFT-CDO-BUSYSTATUS:{}\r\n", pick(&mut r, &["OOF", "FREE", "忙", ""]))); }
        if r(5) == 0 { body.push_str("STATUS:CANCELLED\r\n"); }
        body.push_str("END:VEVENT\r\n");
    }
    cal(&body)
}

fn fuzz_run(from: u64, n: u64) {
    let (a, b) = window();
    let (mut feeds, mut events) = (0u64, 0usize);
    for seed in from..from + n {
        let text = fuzz_feed(seed);
        let got = std::panic::catch_unwind(|| {
            let Ok(f) = parse(&text) else { return 0 };
            let (evs, _, _) = expand_checked(&f, "ics:t", "preset4", a, b);
            for e in &evs {
                let (s, x) = (ts(&e.start_utc), ts(&e.end_utc));
                assert!(x > s, "an event ends after it starts: {} .. {}", e.start_utc, e.end_utc);
            }
            evs.len()
        });
        match got { Ok(k) => { feeds += 1; events += k; } Err(_) => panic!("seed {seed} panicked on:\n{text}") }
    }
    eprintln!("fuzz: {feeds} feeds, {events} events, no panic");
    assert_eq!(feeds, n);
}

#[test]
fn r212_fuzz_20k_hostile_feeds_never_panic() { fuzz_run(1, 20_000); }

#[test]
#[ignore]
fn r212_fuzz_long() { fuzz_run(1_000_000, std::env::var("FCR_FUZZ_N").ok().and_then(|v| v.parse().ok()).unwrap_or(500_000)); }


#[test]
fn r212_a_huge_interval_never_crashes_and_keeps_its_first_meeting() {
    let (a, b) = window();
    for freq in ["DAILY", "WEEKLY", "MONTHLY", "YEARLY", "HOURLY", "MINUTELY", "SECONDLY"] {
        for iv in ["31069093207", "9223372036854775807"] {
            let body = format!("BEGIN:VEVENT\r\nUID:i\r\nDTSTART:20261216T100000Z\r\nDTEND:20261216T110000Z\r\nRRULE:FREQ={freq};INTERVAL={iv}\r\nSUMMARY:i\r\nEND:VEVENT\r\n");
            let f = parse(&cal(&body)).unwrap();
            let (evs, _, _) = expand_checked(&f, "ics:t", "preset4", a, b);
            assert_eq!(evs.iter().map(|e| e.start_utc.as_str()).collect::<Vec<_>>(), vec!["2026-12-16T10:00:00Z"], "{freq} INTERVAL={iv}: the first meeting, then none in the window");
        }
    }
    // a real long step in a small unit is unchanged: every 30 days in minutes, hours and seconds
    for (freq, iv) in [("MINUTELY", 43_200), ("HOURLY", 720), ("SECONDLY", 2_592_000)] {
        let body = format!("BEGIN:VEVENT\r\nUID:i\r\nDTSTART:20261216T100000Z\r\nDTEND:20261216T110000Z\r\nRRULE:FREQ={freq};INTERVAL={iv}\r\nSUMMARY:i\r\nEND:VEVENT\r\n");
        let evs = expand(&parse(&cal(&body)).unwrap(), "ics:t", "preset4", a, b);
        assert_eq!(evs.iter().map(|e| e.start_utc.as_str()).collect::<Vec<_>>(), vec!["2026-12-16T10:00:00Z", "2027-01-15T10:00:00Z"], "{freq} INTERVAL={iv}");
    }
}

mod alloc_probe {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    pub struct CountingAlloc;

    #[derive(Clone, Copy, Default, Debug)]
    pub struct Stats {
        pub active: bool,
        pub allocs: usize,
        pub bytes: usize,
        pub live: isize,
        pub peak: isize,
    }

    thread_local! {
        static S: Cell<Stats> = const { Cell::new(Stats { active: false, allocs: 0, bytes: 0, live: 0, peak: 0 }) };
    }

    unsafe impl GlobalAlloc for CountingAlloc {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let p = unsafe { System.alloc(layout) };
            if !p.is_null() {
                let _ = S.try_with(|c| {
                    let mut s = c.get();
                    if s.active {
                        s.allocs += 1;
                        s.bytes += layout.size();
                        s.live += layout.size() as isize;
                        if s.live > s.peak { s.peak = s.live; }
                        c.set(s);
                    }
                });
            }
            p
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            let _ = S.try_with(|c| {
                let mut s = c.get();
                if s.active {
                    s.live -= layout.size() as isize;
                    c.set(s);
                }
            });
            unsafe { System.dealloc(ptr, layout) }
        }
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            let p = unsafe { System.realloc(ptr, layout, new_size) };
            if !p.is_null() {
                let _ = S.try_with(|c| {
                    let mut s = c.get();
                    if s.active {
                        s.allocs += 1;
                        if new_size > layout.size() { s.bytes += new_size - layout.size(); }
                        s.live += new_size as isize - layout.size() as isize;
                        if s.live > s.peak { s.peak = s.live; }
                        c.set(s);
                    }
                });
            }
            p
        }
    }

    #[global_allocator]
    static GLOBAL: CountingAlloc = CountingAlloc;

    pub fn measure<R>(f: impl FnOnce() -> R) -> (R, Stats) {
        S.with(|c| c.set(Stats { active: true, allocs: 0, bytes: 0, live: 0, peak: 0 }));
        let r = f();
        let mut st = S.with(|c| {
            let mut s = c.get();
            s.active = false;
            c.set(s);
            s
        });
        if st.peak < 0 { st.peak = 0; }
        (r, st)
    }
}

fn build_10mb_outlook_feed() -> String {
    let eol = "\x0d\x0a";
    let mut out = String::with_capacity(10_200_000);
    for l in [
        "BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//Contoso//Outlook 16.0//EN", "X-WR-CALNAME:Team Schedule",
        "BEGIN:VTIMEZONE", "TZID:Europe/Dublin", "BEGIN:STANDARD", "DTSTART:19701025T020000",
        "TZOFFSETFROM:+0100", "TZOFFSETTO:+0000", "TZNAME:GMT", "END:STANDARD", "END:VTIMEZONE",
    ] {
        out.push_str(l);
        out.push_str(eol);
    }
    let mut html_fold = format!("X-ALT-DESC;FMTTYPE=text/html:<!DOCTYPE HTML PUBLIC \"-//W3C//DTD HTML 3.2//EN\"><HTML><BODY>{eol}");
    let chunk = format!(" <P>Sprint review notes, rollout checklist, customer metrics and architecture links 0123456789.</P>{eol}");
    for _ in 0..155 { html_fold.push_str(&chunk); }
    for k in 0..600 {
        let day = 9 + (k % 20);
        let hr = 8 + (k % 10);
        for l in [
            "BEGIN:VEVENT".to_string(),
            format!("UID:evt-{k:04}@example.com"),
            "DTSTAMP:20261201T080000Z".into(),
            "CREATED:20261115T120000Z".into(),
            "LAST-MODIFIED:20261201T080000Z".into(),
            "SEQUENCE:2".into(),
            "CLASS:PUBLIC".into(),
            "PRIORITY:5".into(),
            "X-MICROSOFT-CDO-INSTTYPE:0".into(),
            "X-MICROSOFT-CDO-APPT-SEQUENCE:2".into(),
            format!("DTSTART;TZID=Europe/Dublin:202612{day:02}T{hr:02}0000"),
            format!("DTEND;TZID=Europe/Dublin:202612{day:02}T{hr:02}3000"),
            "SUMMARY:Architecture sync".into(),
            format!(" #{k}"),
            format!("LOCATION:Room 4.{k}"),
            "ORGANIZER;CN=\"Alex Rivera\":mailto:alex@example.com".into(),
            "ATTENDEE;CN=\"Sam Chen\";PARTSTAT=ACCEPTED:mailto:sam@example.com".into(),
            "ATTENDEE;CN=\"Pat Lee\";ROLE=OPT-PARTICIPANT;PARTSTAT=TENTATIVE:mailto:pat@example.com".into(),
        ] {
            out.push_str(&l);
            out.push_str(eol);
        }
        out.push_str("DESCRIPTION:Join: https://teams.microsoft.com/l/meetup-join/19%3ameeting_abc%40thread.v2/0");
        out.push_str(eol);
        out.push_str(&html_fold);
        for l in ["BEGIN:VALARM", "TRIGGER:-PT15M", "ACTION:DISPLAY", "DESCRIPTION:Reminder", "END:VALARM", "END:VEVENT"] {
            out.push_str(l);
            out.push_str(eol);
        }
    }
    out.push_str("END:VCALENDAR");
    out.push_str(eol);
    out
}

#[test]
fn blood_zero_copy_10mb_feed_allocates_only_kept_props() {
    let raw = build_10mb_outlook_feed();
    assert!(raw.len() > 9_800_000 && raw.len() <= MAX_FEED_BYTES, "feed size: {}", raw.len());
    let (res, st) = alloc_probe::measure(|| parse(&raw));
    let f = res.unwrap();
    assert_eq!(f.events.len(), 600);
    assert_eq!(calendar_name(&f).as_deref(), Some("Team Schedule"));
    assert!(st.bytes < 1_200_000, "10 MB feed allocated {} bytes (peak {} bytes, {} allocs)", st.bytes, st.peak, st.allocs);
    assert!(st.allocs < 15_000, "10 MB feed did {} heap allocs ({} bytes)", st.allocs, st.bytes);
}

#[test]
fn blood_zero_copy_edge_cases_and_10mb_flat_junk() {
    for k in KEPT {
        assert_eq!(kept_prop(k.as_bytes()), Some(k), "KEPT table mismatch for {k}");
        assert_eq!(kept_prop(k.to_ascii_lowercase().as_bytes()), Some(k), "lowercase KEPT mismatch for {k}");
    }
    // SWAR alignment + 0x8A UTF-8 byte ('Ċ' = C4 8A) across every byte offset 0..=40 for both LF and CRLF.
    for pad in 0..=40 {
        let s_title: String = std::iter::repeat_n('Ċ', pad).collect();
        for eol in ["\n", "\x0d\x0a"] {
            let doc = format!(
                "BEGIN:VCALENDAR{eol}BEGIN:VEVENT{eol}UID:swar-{pad}{eol}DTSTART:20261215T090000Z{eol}DTEND:20261215T093000Z{eol}SUMMARY:{s_title}{eol} 📅{eol}END:VEVENT{eol}END:VCALENDAR{eol}"
            );
            let f = parse(&doc).unwrap();
            let evs = expand(&f, "ics:s", "preset1", ts("2026-12-01T00:00:00Z"), ts("2026-12-31T00:00:00Z"));
            assert_eq!(evs.len(), 1);
            assert_eq!(evs[0].title, format!("{s_title}📅"));
        }
    }
    let eol = "\x0d\x0a";
    // Edge parity: mixed case, folded prop names, blank-then-space fold, quoted ;/:, malformed lines, custom nested component.
    let edge = [
        "  begin:vcalendar",
        "version:2.0",
        "x-wr-calname:Mixed",
        " Case Cal",
        "BEGIN:VEVENT",
        "UID:edge-1",
        "DTSTART:20261215T090000Z",
        "DTEND:20261215T093000Z",
        "SUM",
        " MARY;LANGUAGE=en:Folded",
        "\tName",
        "",
        " LOCATION:AfterBlankFold",
        "ORGANIZER;CN=\"Doe; Jane: Lead\":mailto:jane@example.com",
        "ATTENDEE;CN=\"unclosed:quote_no_close",
        "ATTENDEE;BAD_NO_COLON",
        "BEGIN:X-CUSTOM",
        "SUMMARY:MustNotLeakIntoVEvent",
        "END:X-CUSTOM",
        "END",
        " :VEVENT",
        "end:vcalendar",
    ].join(eol);
    let fe = parse(&edge).unwrap();
    assert_eq!(calendar_name(&fe).as_deref(), Some("MixedCase Cal"));
    assert_eq!(fe.events.len(), 1);
    assert_eq!(fe.events[0].extra_attendees, 0);
    let evs = expand(&fe, "ics:e", "preset1", ts("2026-12-01T00:00:00Z"), ts("2026-12-31T00:00:00Z"));
    assert_eq!(evs.len(), 1);
    assert_eq!(evs[0].title, "FoldedName");
    assert_eq!(evs[0].location.as_deref(), Some("AfterBlankFold"));
    assert_eq!(evs[0].organizer_name.as_deref(), Some("Doe; Jane: Lead"));
    assert_eq!(evs[0].attendees.len(), 0);

    // 10 MB flat-junk feed: ~550,000 unkept lines + 10 real events.
    let mut junk = String::with_capacity(10_100_000);
    junk.push_str("BEGIN:VCALENDAR\x0d\x0aVERSION:2.0\x0d\x0aNAME:Junk Stress\x0d\x0a");
    for i in 0..550_000 {
        use std::fmt::Write;
        let _ = write!(junk, "X-J{i:06}:payload\x0d\x0a");
    }
    for k in 0..10 {
        use std::fmt::Write;
        let _ = write!(
            junk,
            "BEGIN:VEVENT\x0d\x0aUID:j-{k}\x0d\x0aDTSTART:20261215T1{k}0000Z\x0d\x0aDTEND:20261215T1{k}3000Z\x0d\x0aSUMMARY:Keep {k}\x0d\x0aEND:VEVENT\x0d\x0a"
        );
    }
    junk.push_str("END:VCALENDAR\x0d\x0a");
    assert!(junk.len() > 9_800_000 && junk.len() <= MAX_FEED_BYTES, "junk size: {}", junk.len());
    let (rj, st) = alloc_probe::measure(|| parse(&junk));
    let fj = rj.unwrap();
    assert_eq!(fj.events.len(), 10);
    assert!(!fj.truncated);
    assert!(st.bytes < 64 * 1024, "10 MB junk feed allocated {} bytes (peak {} bytes, {} allocs)", st.bytes, st.peak, st.allocs);
    assert!(st.allocs < 200, "10 MB junk feed did {} allocs ({} bytes)", st.allocs, st.bytes);
}
