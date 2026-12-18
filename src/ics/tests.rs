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
