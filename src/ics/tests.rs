use super::*;

fn fixture(name: &str) -> String { std::fs::read_to_string(format!("{}/tests/ics/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap() }
fn ts(s: &str) -> i64 { chrono::DateTime::parse_from_rfc3339(s).unwrap().timestamp() }
fn window() -> (i64, i64) { (ts("2026-12-09T00:00:00Z"), ts("2027-01-20T00:00:00Z")) }

#[test]
fn bug9a_never_ending_rule_from_1970_lands_in_the_window_fast() {
    let f = parse(&fixture("rrule-1970.ics")).unwrap();
    let (a, b) = window();
    let t0 = std::time::Instant::now();
    let evs = expand(&f, "ics:t", "preset4", a, b);
    let ms = t0.elapsed().as_millis();
    let daily = evs.iter().filter(|e| e.title == "Daily since 1970").count();
    assert_eq!(daily, 42, "one per day of the 42-day window");
    assert!(ms < 200, "no stepping from 1970: {ms} ms");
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
    for (name, text) in [("yearly x every minute", one), ("30 SECONDLY rules", many)] {
        let f = parse(&text).unwrap();
        let t0 = std::time::Instant::now();
        let evs = expand(&f, "ics:t", "preset4", a, b);
        let ms = t0.elapsed().as_millis();
        assert!(evs.len() <= MAX_OCCURRENCES, "{name}");
        assert!(ms < 1500, "{name}: {ms} ms (a hostile feed must not stall the worker)");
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
