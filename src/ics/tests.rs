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
    let t0 = std::time::Instant::now();
    let (_, cut, _) = expand_checked(&f, "ics:t", "preset4", a, b);
    let ms = t0.elapsed().as_millis();
    assert!(ms < 1500, "{ms} ms for a 7 KB feed");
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
    let t0 = std::time::Instant::now();
    let _ = expand_checked(&f, "ics:t", "preset4", a, b);
    assert!(t0.elapsed().as_millis() < 1500, "RDATE x EXDATE: {} ms", t0.elapsed().as_millis());
    let mut junk = String::from("BEGIN:VEVENT\r\nUID:j\r\nDTSTART:20261201T000000Z\r\nDTEND:20261201T003000Z\r\nRRULE:FREQ=HOURLY\r\nSUMMARY:j\r\n");
    for k in 0..150_000 { junk.push_str(&format!("X-J{k}:v\r\n")); }
    junk.push_str("END:VEVENT\r\n");
    let f = parse(&cal(&junk)).unwrap();
    let t0 = std::time::Instant::now();
    let (evs, _, _) = expand_checked(&f, "ics:t", "preset4", a, b);
    assert!(!evs.is_empty());
    assert!(t0.elapsed().as_millis() < 1500, "junk properties: {} ms", t0.elapsed().as_millis());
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
    // timed against reading one whole list on the same machine (a ratio, not a load-dependent bar)
    let t = std::time::Instant::now();
    assert_eq!(prop_dts(e.get("RDATE").unwrap()).into_iter().count(), n as usize);
    let full = t.elapsed().as_micros();
    let t0 = std::time::Instant::now();
    assert_eq!(prop_dts(e.get("RDATE").unwrap()).into_iter().take(MAX_DATES_PER_EVENT + 1).count(), MAX_DATES_PER_EVENT + 1);
    let one = t0.elapsed().as_micros();
    let (a, b) = window();
    let t1 = std::time::Instant::now();
    let (_, cut, _) = expand_checked(&f, "ics:t", "preset4", a, b);
    let all = t1.elapsed().as_micros();
    assert!(cut, "a list past the cap is reported");
    assert!(one * 5 < full && all * 3 < full, "lists read in full: {one} us for one list, {all} us for the event, {full} us for a whole list");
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
    let t0 = std::time::Instant::now();
    let (evs, cut, capped) = expand_checked(&f, "ics:t", "preset4", a, b);
    let ms = t0.elapsed().as_millis();
    // a busy feed, not a too complex one: known up to the first series skipped (in the days
    // read ahead of the window here, so no day of it reads as free)
    assert!(!cut && capped.is_some_and(|t| t < a), "more occurrences than the feed budget: cut {cut}, capped {capped:?}");
    assert!(evs.len() <= MAX_OCCURRENCES);
    // 120 ms alone on the ARM64 dev PC, up to 420 ms beside the other tests on a busy PC: the bar
    // sits above that noise and far under the 10 s it guards against
    assert!(ms < 1500, "{ms} ms for a 300 KB feed");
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
    for rule in ["RRULE:FREQ=MINUTELY;COUNT=1000".to_string(), format!("RDATE;TZID=Europe/Paris:{rd}")] {
        let n = if rule.starts_with("RDATE") { 300 } else { 2000 };
        let mut body = String::new();
        for k in 0..n { body.push_str(&format!("BEGIN:VEVENT\r\nUID:m{k}\r\nDTSTART;TZID=Europe/Paris:{ds}\r\nDTEND;TZID=Europe/Paris:{ds}\r\n{rule}\r\nSUMMARY:x\r\nEND:VEVENT\r\n")); }
        let f = parse(&cal(&body)).unwrap();
        let t0 = std::time::Instant::now();
        let (_, cut, capped) = expand_checked(&f, "ics:t", "preset4", a, b);
        let ms = t0.elapsed().as_millis();
        // about 140 ms alone on ARM64; the bar of the other hostile-feed tests (a loaded PC)
        assert!(!cut && capped.is_some_and(|t| t <= a) && ms < 1500, "{} KB with {}: {ms} ms, cut {cut}, capped {capped:?}", body.len() / 1024, &rule[..5]);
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
    let t0 = std::time::Instant::now();
    let (evs, cut, capped) = expand_checked(&f, "ics:t", "preset4", a, b);
    let ms = t0.elapsed().as_millis();
    assert!(!cut, "size only: reported like the 1,000 cap");
    assert!(capped.is_some(), "the feed says where it stops being known");
    assert!(evs.iter().any(|e| e.title == "plain"));
    // 235 ms alone on ARM64, 277 ms under x64 emulation, over 600 ms beside the other tests on
    // a fully loaded PC: the bar sits above that and far under the 10 s of an unbounded read
    assert!(ms < 2000, "{ms} ms");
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
    let t0 = std::time::Instant::now();
    let (evs, _, _) = expand_checked(&f, "ics:t", "preset4", a, b);
    let ms = t0.elapsed().as_millis();
    assert!(evs.iter().any(|e| e.title == "plain"));
    assert!(ms < 1500, "{} KB: {ms} ms", body.len() / 1024);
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
    for (tag, body) in [("shared UID", shared), ("repeated time", repeated)] {
        let f = parse(&cal(&(body.clone() + plain))).unwrap();
        let t0 = std::time::Instant::now();
        let (evs, _, _) = expand_checked(&f, "ics:t", "preset4", a, b);
        let ms = t0.elapsed().as_millis();
        assert!(evs.iter().any(|e| e.title == "plain"), "{tag}: a plain meeting is still read");
        // d8b50c0: 4.9 s alone on the ARM64 dev PC. Bounded: 220 ms alone (470 ms under x64
        // emulation), up to 870 ms beside the other tests (1.3 s under x64): the bar sits above
        // that and under the unbounded read
        assert!(ms < 3000, "{tag}, {} KB: {ms} ms", body.len() / 1024);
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
    let t0 = std::time::Instant::now();
    let (evs, cut, _) = expand_checked(&f, "ics:t", "preset4", a, b);
    let ms = t0.elapsed().as_millis();
    assert!(cut, "past the conversion budget the feed is reported, never free time");
    assert!(evs.iter().any(|e| e.title == "plain"));
    // 4.1 s alone on d6f443b (ARM64 dev PC). Bounded: 190 ms alone (380 ms under x64
    // emulation), up to 940 ms beside the other tests (1.2 s under x64): the bar of the others
    assert!(ms < 3000, "{} KB: {ms} ms", body.len() / 1024);
}
