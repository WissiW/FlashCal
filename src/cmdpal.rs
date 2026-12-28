//! Command Palette v1 read-only contract.
//!
//! Two entry points, both built only from cache fields this module owns:
//!   `FlashCal.exe --cmdpal-json`       -> one JSON object on stdout. No window, no single-instance
//!                                         lock, no writes. Handled before the GUI starts.
//!   `FlashCal.exe --cmdpal-join <id>`  -> validates the id against FlashCal's own cache, then opens
//!                                         what that meeting's Join button opens. Never accepts a
//!                                         raw URL; exit 2 for an unknown id, 3 when the
//!                                         meeting has no link the Join button would open.
//!
//! Privacy: no invite bodies, no attendee lists, no organiser addresses in the output.
//! Staleness: free slots are refused, never rendered as free time, when the last sync failed,
//! is stale, or is unknown.

use crate::model::Cache;
use chrono::Utc;
use serde_json::{json, Value};

/// JSON contract version. Bump only on a breaking change.
pub const SCHEMA_VERSION: u32 = 1;

/// A successful sync older than this is reported as stale, and free slots are refused.
#[cfg(test)]
pub const STALE_AFTER_MINUTES: i64 = 30;

/// A meeting that started this many minutes ago can still be the next one (joining late).
pub const JOIN_LATE_MINUTES: i64 = 15;

/// Minutes of events the contract exposes. Keeps the payload small and privacy tight.
pub const UPCOMING_MINUTES: i64 = 7 * 24 * 60;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SyncStatus { Ok, Stale, Failed, Empty, Unknown }

impl SyncStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            SyncStatus::Ok => "ok",
            SyncStatus::Stale => "stale",
            SyncStatus::Failed => "failed",
            SyncStatus::Empty => "empty",
            SyncStatus::Unknown => "unknown",
        }
    }

    /// Free slots are only meaningful on a fresh, successful sync.
    pub fn allows_free_slots(self) -> bool { matches!(self, SyncStatus::Ok) }
}

/// The single place that decides `syncStatus` and its human reason.
///
/// Precedence: a failed sync wins over everything (it must never read as free time), then an
/// unknown sync time, then age, then emptiness.
#[cfg(test)]
pub fn classify(event_count: usize, sync_failed: bool, last_sync_age_min: Option<i64>) -> (SyncStatus, String) {
    classify_within(event_count, sync_failed, last_sync_age_min, STALE_AFTER_MINUTES)
}

/// `classify` with the staleness bar of the flyout (three sync periods, 15 minutes at least),
/// so the palette never calls "ok" what the flyout calls doubtful
pub fn classify_within(event_count: usize, sync_failed: bool, last_sync_age_min: Option<i64>, stale_after: i64) -> (SyncStatus, String) {
    if sync_failed {
        return (SyncStatus::Failed, "The last sync failed. Free slots are hidden until a sync succeeds.".into());
    }
    match last_sync_age_min {
        None if event_count == 0 => (SyncStatus::Empty, "No calendar data has been synced yet. Free slots are hidden.".into()),
        None => (SyncStatus::Unknown, "The last sync time is unknown. Free slots are hidden.".into()),
        Some(age) if age > stale_after => (
            SyncStatus::Stale,
            format!("Calendar data is {age} minutes old. Free slots are hidden until the next sync."),
        ),
        Some(_) if event_count == 0 => (SyncStatus::Empty, "No events in the current window. Free slots are hidden.".into()),
        Some(_) => (SyncStatus::Ok, String::new()),
    }
}

/// Empty free-slots text with a populated refusal reason whenever the sync is not fresh.
pub fn free_slots_field(status: SyncStatus, slots_text: &str, refusal: &str) -> (String, String) {
    if status.allows_free_slots() {
        (slots_text.to_string(), String::new())
    } else {
        (String::new(), refusal.to_string())
    }
}

/// True when the last sync recorded an error.
pub fn sync_failed(cache: &Cache) -> bool {
    cache.last_error.as_deref().map(|e| !e.trim().is_empty()).unwrap_or(false)
}

/// True when this launch is the read-only contract query and must never build a window or take the lock.
pub fn is_contract_query(args: &[String]) -> bool {
    args.iter().any(|a| a == "--cmdpal-json")
}

/// The event id for `--cmdpal-join <id>`, if the argument is present and non-empty.
pub fn join_request(args: &[String]) -> Option<String> {
    let i = args.iter().position(|a| a == "--cmdpal-join")?;
    let v = args.get(i + 1)?.trim();
    if v.is_empty() { None } else { Some(v.to_string()) }
}

/// Outcome of validating a join request against FlashCal's own data.
#[derive(Debug, PartialEq)]
pub enum JoinDecision {
    /// A cached, not cancelled event carries this id, and `target` is what its Join button opens.
    Allowed { id: String, target: String },
    /// No cached event carries this id.
    UnknownId,
    /// The id belongs to a cancelled event or to one whose link the Join button would not open.
    NoLink,
}

/// Validates a requested id against the cache. This is the only gate a join passes through, which
/// is why a raw URL can never reach the shell: a URL is not an event id.
pub fn validate_join(cache: &Cache, requested: &str) -> JoinDecision {
    let id = requested.trim();
    if id.is_empty() { return JoinDecision::UnknownId; }
    // A URL or path is not an id. Refuse anything that looks like one.
    if id.contains("://") || id.contains('\\') || id.contains('/') || id.contains('@') {
        return JoinDecision::UnknownId;
    }
    match cache.events.iter().find(|e| e.id == id) {
        None => JoinDecision::UnknownId,
        // a cancelled meeting is never joined; the link must pass the Join button's own filter
        Some(ev) if ev.is_cancelled => JoinDecision::NoLink,
        Some(ev) => match crate::links::join_target(ev) {
            Some(target) => JoinDecision::Allowed { id: ev.id.clone(), target },
            None => JoinDecision::NoLink,
        },
    }
}

/// Exit code of `--cmdpal-join` (frozen contract): 0 when the link was handed to Windows, 2 for
/// an unknown or refused id, 3 for a known meeting without a link the Join button would open
pub fn join_exit_code(d: &JoinDecision) -> i32 {
    match d { JoinDecision::Allowed { .. } => 0, JoinDecision::UnknownId => 2, JoinDecision::NoLink => 3 }
}

/// Exit code and the one JSON line `--cmdpal-join` prints; `opened` says whether Windows took
/// the allowed link
pub fn join_reply(d: &JoinDecision, opened: bool) -> (i32, Value) {
    match d {
        JoinDecision::Allowed { id, .. } if opened => (0, json!({"ok": true, "eventId": id})),
        JoinDecision::Allowed { .. } => (2, json!({"ok": false, "reason": "open-failed"})),
        JoinDecision::UnknownId => (join_exit_code(d), json!({"ok": false, "reason": "unknown-event-id"})),
        JoinDecision::NoLink => (join_exit_code(d), json!({"ok": false, "reason": "no-join-link"})),
    }
}

/// No counts, no addresses, no bodies: title, times, calendar and identifiers only.
fn event_json(e: &crate::model::Event) -> Value {
    json!({
        "id": e.id,
        "title": e.title,
        "startUtc": e.start_utc,
        "endUtc": e.end_utc,
        "isAllDay": e.is_all_day,
        "isCancelled": e.is_cancelled,
        "calendarId": e.calendar_id,
        "location": e.location,
        "hasJoinLink": e.join_url.as_deref().map(|u| !u.trim().is_empty()).unwrap_or(false),
        "isOnline": e.is_online_meeting,
    })
}

/// Builds the full `status` response with the flyout's own rules: the calendars it shows, its
/// staleness bar, and free slots only for a today every calendar they rely on was fetched for.
/// Pure: every input is explicit, so it is unit-testable.
pub fn status_at(cache: &Cache, st: &crate::model::Settings, now: chrono::DateTime<chrono::Local>) -> Value {
    use crate::layout;
    let failed = sync_failed(cache);
    let age = cache.synced_at_utc.as_deref()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|t| now.with_timezone(&Utc).signed_duration_since(t.with_timezone(&Utc)).num_minutes().max(0));
    // what the flyout shows: its calendars, no cancelled meeting, declined ones per its setting
    let vis = layout::visible_in(&cache.events, st, &cache.calendars);
    let stale_after = (st.sync_interval_minutes.max(1) as i64 * 3).max(15);
    let (status, reason) = classify_within(vis.len(), failed, age, stale_after);

    let (t0, t1) = (now.timestamp(), now.timestamp() + UPCOMING_MINUTES * 60);
    let mut up: Vec<usize> = vis.iter().copied().filter(|&i| cache.events[i].e > t0 && cache.events[i].s < t1).collect();
    up.sort_by_key(|&i| (cache.events[i].s, i));
    // the next meeting is the next to start (or one that started up to 15 minutes ago and can
    // still be joined late), never a long block that began days ago
    let next = up.iter().find(|&&i| !cache.events[i].is_all_day && cache.events[i].s >= t0 - JOIN_LATE_MINUTES * 60).map(|&i| event_json(&cache.events[i])).unwrap_or(Value::Null);
    let upcoming: Vec<Value> = up.iter().take(50).map(|&i| event_json(&cache.events[i])).collect();

    // free slots of today, exactly as the flyout's "Copy free slots" says them, and only when
    // today was fetched completely for every calendar they rely on
    let today = now.date_naive();
    let ids = layout::slot_calendars(st, &cache.calendars);
    let covered = !ids.is_empty() && layout::slot_dates(st, today, false, now).iter().all(|d| ids.iter().all(|c| cache.is_covered(c, *d)));
    let (slots_text, refusal) = if status.allows_free_slots() && !covered {
        (String::new(), "Today has not been synced completely yet. Free slots are hidden.".to_string())
    } else {
        let mut s2 = st.clone();
        s2.enabled_calendar_ids = layout::enabled_ids(st, &cache.calendars);
        // no free slot is "" (frozen contract): the flyout's "No free slots" sentence would
        // read as free time to the extension
        let text = if status.allows_free_slots() {
            let (n, t) = layout::free_slots(&cache.events, &s2, today, false, now, &crate::i18n::tr_extension(&st.language));
            if n == 0 { String::new() } else { t }
        } else { String::new() };
        // the PR's guard stays the last word: a sync that is not ok never yields free time
        free_slots_field(status, &text, &reason)
    };

    json!({
        "schemaVersion": SCHEMA_VERSION,
        "syncStatus": status.as_str(),
        "lastSyncIso": cache.synced_at_utc,
        "staleReason": reason,
        "nextMeeting": next,
        "events": upcoming,
        "freeSlotsText": slots_text,
        "freeSlotsRefusalReason": refusal,
    })
}

/// `status_at` with default settings and the real clock (the PR's tests use it)
#[cfg(test)]
pub fn status_response(cache: &Cache, now_min: i64) -> Value {
    let _ = now_min;
    let mut c = cache.clone();
    c.finalize();
    status_at(&c, &crate::model::Settings::default(), chrono::Local::now())
}

/// Serialises the contract response. Never panics: a serialisation error yields a minimal,
/// honest object rather than invalid output.
#[cfg(test)]
pub fn run_json(cache: &Cache) -> String { serialise(status_response(cache, 0)) }

/// What `--cmdpal-json` prints: the response with the user's settings at `now`
pub fn run_json_with(cache: &Cache, st: &crate::model::Settings, now: chrono::DateTime<chrono::Local>) -> String { serialise(status_at(cache, st, now)) }

/// What `--cmdpal-json` prints: the saved settings and cache.json as the flyout would read them
pub fn json_from_disk(now: chrono::DateTime<chrono::Local>) -> String {
    let st = crate::model::load_settings();
    let (mut cache, _src) = crate::model::load_cache();
    cache.finalize();
    crate::model::reconcile_feeds(&mut cache, &st.ics_feeds);
    run_json_with(&cache, &st, now)
}

fn serialise(v: Value) -> String {
    serde_json::to_string(&v).unwrap_or_else(|_| {
        format!("{{\"schemaVersion\":{SCHEMA_VERSION},\"syncStatus\":\"unknown\",\"staleReason\":\"Serialisation failed.\",\"nextMeeting\":null,\"events\":[],\"freeSlotsText\":\"\",\"freeSlotsRefusalReason\":\"Serialisation failed.\"}}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Event;

    fn ev(id: &str, link: Option<&str>) -> Event {
        Event {
            id: id.into(),
            join_url: link.map(|s| s.to_string()),
            start_utc: "2026-12-22T10:00:00Z".into(),
            end_utc: "2026-12-22T10:30:00Z".into(),
            title: "Team sync".into(),
            ..Default::default()
        }
    }

    fn cache_with(events: Vec<Event>, failed: bool, synced: Option<&str>) -> Cache {
        Cache {
            events,
            last_error: if failed { Some("network unreachable".into()) } else { None },
            synced_at_utc: synced.map(|s| s.to_string()),
            ..Default::default()
        }
    }

    #[test]
    fn failed_sync_never_returns_free_slots() {
        let (st, reason) = classify(20, true, Some(1));
        assert_eq!(st, SyncStatus::Failed);
        assert!(!reason.is_empty());
        let (text, refusal) = free_slots_field(st, "10:00-10:30, 14:00-15:00", &reason);
        assert!(text.is_empty(), "free slots must be empty on a failed sync");
        assert!(!refusal.is_empty(), "a refusal reason must be given");
    }

    #[test]
    fn stale_sync_never_returns_free_slots() {
        let (st, reason) = classify(20, false, Some(STALE_AFTER_MINUTES + 5));
        assert_eq!(st, SyncStatus::Stale);
        let (text, refusal) = free_slots_field(st, "10:00-10:30", &reason);
        assert!(text.is_empty());
        assert!(!refusal.is_empty());
    }

    #[test]
    fn unknown_sync_time_is_not_free_time() {
        let (st, reason) = classify(5, false, None);
        assert_eq!(st, SyncStatus::Unknown);
        assert!(!reason.is_empty());
    }

    #[test]
    fn fresh_successful_sync_returns_free_slots() {
        let (st, reason) = classify(20, false, Some(3));
        assert_eq!(st, SyncStatus::Ok);
        assert!(reason.is_empty());
        let (text, refusal) = free_slots_field(st, "10:00-10:30", &reason);
        assert_eq!(text, "10:00-10:30");
        assert!(refusal.is_empty());
    }

    #[test]
    fn empty_calendar_is_empty_not_free() {
        let (st, _r) = classify(0, false, Some(2));
        assert_eq!(st, SyncStatus::Empty);
        assert!(!st.allows_free_slots());
    }

    #[test]
    fn failed_wins_over_fresh() {
        let (st, _r) = classify(20, true, Some(1));
        assert_eq!(st, SyncStatus::Failed);
        assert!(!st.allows_free_slots());
    }

    #[test]
    fn contract_query_detected_without_join() {
        let a = vec!["FlashCal.exe".to_string(), "--cmdpal-json".to_string()];
        assert!(is_contract_query(&a));
        assert!(join_request(&a).is_none());
    }

    #[test]
    fn join_request_reads_the_following_argument() {
        let a = vec!["FlashCal.exe".into(), "--cmdpal-join".into(), "abc-123".into()];
        assert!(!is_contract_query(&a));
        assert_eq!(join_request(&a).as_deref(), Some("abc-123"));
    }

    #[test]
    fn join_request_without_value_is_none() {
        let a = vec!["FlashCal.exe".into(), "--cmdpal-join".into()];
        assert!(join_request(&a).is_none());
    }

    #[test]
    fn join_request_with_blank_value_is_none() {
        let a = vec!["FlashCal.exe".into(), "--cmdpal-join".into(), "   ".into()];
        assert!(join_request(&a).is_none());
    }

    #[test]
    fn unknown_event_id_is_rejected() {
        let c = cache_with(vec![ev("known", Some("https://teams.example/x"))], false, Some("2026-12-22T10:00:00Z"));
        assert_eq!(validate_join(&c, "not-an-id"), JoinDecision::UnknownId);
    }

    #[test]
    fn tampered_id_is_rejected() {
        let c = cache_with(vec![ev("known", Some("https://teams.example/x"))], false, Some("2026-12-22T10:00:00Z"));
        assert_eq!(validate_join(&c, "known' OR 1=1"), JoinDecision::UnknownId);
        assert_eq!(validate_join(&c, "../../etc/passwd"), JoinDecision::UnknownId);
    }

    #[test]
    fn raw_url_is_rejected_even_when_the_value_matches_a_link() {
        let c = cache_with(vec![ev("known", Some("https://teams.example/x"))], false, Some("2026-12-22T10:00:00Z"));
        assert_eq!(validate_join(&c, "https://teams.example/x"), JoinDecision::UnknownId);
    }

    #[test]
    fn event_without_link_is_refused() {
        let c = cache_with(vec![ev("no-link", None)], false, Some("2026-12-22T10:00:00Z"));
        assert_eq!(validate_join(&c, "no-link"), JoinDecision::NoLink);
    }

    #[test]
    fn known_id_with_link_is_allowed() {
        // 2.0.10: the link must be a real meeting link (the Join button's filter)
        let c = cache_with(vec![ev("known", Some(TEAMS))], false, Some("2026-12-22T10:00:00Z"));
        assert!(matches!(validate_join(&c, "known"), JoinDecision::Allowed { ref id, .. } if id == "known"));
    }

    #[test]
    fn status_response_carries_the_documented_schema() {
        let c = cache_with(vec![ev("a", Some("https://x.example"))], false, Some(&Utc::now().to_rfc3339()));
        let v = status_response(&c, 0);
        assert_eq!(v["schemaVersion"], SCHEMA_VERSION);
        assert_eq!(v["syncStatus"], "ok");
        for k in ["lastSyncIso", "staleReason", "nextMeeting", "events", "freeSlotsText", "freeSlotsRefusalReason"] {
            assert!(v.get(k).is_some(), "missing key {k}");
        }
    }

    #[test]
    fn output_carries_no_attendees_or_organiser_addresses() {
        let mut e = ev("a", Some("https://x.example"));
        e.organizer_email = Some("boss@example.com".into());
        e.attendees = vec![crate::model::Attendee { name: Some("Boss".into()), email: Some("boss@example.com".into()), ..Default::default() }];
        let c = cache_with(vec![e], false, Some(&Utc::now().to_rfc3339()));
        let s = run_json(&c);
        assert!(!s.contains("boss@example.com"), "organiser/attendee addresses must not be exposed");
        assert!(!s.contains("attendees"), "attendee lists must not be exposed");
    }

    #[test]
    fn output_is_valid_json_even_when_empty() {
        let c = cache_with(vec![], false, None);
        let s = run_json(&c);
        let v: Value = serde_json::from_str(&s).expect("valid json");
        assert_eq!(v["syncStatus"], "empty");
        assert!(v["freeSlotsText"].as_str().unwrap().is_empty());
        assert!(!v["freeSlotsRefusalReason"].as_str().unwrap().is_empty());
    }
    // ---- 2.0.10 release-bar checks (the flyout's own rules, a fixed clock) ----
    use crate::model::{Calendar, Settings};
    use chrono::{Duration, Local, TimeZone};

    const TEAMS: &str = "https://teams.microsoft.com/l/meetup-join/19%3ameeting_abc%40thread.v2/0";

    fn at(s: &str) -> chrono::DateTime<Local> {
        Local.from_local_datetime(&chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()).earliest().unwrap()
    }
    fn tev(id: &str, cal: &str, from: chrono::DateTime<Local>, mins: i64) -> Event {
        Event {
            id: id.into(), title: format!("Meeting {id}"), calendar_id: Some(cal.into()), join_url: Some(TEAMS.into()),
            start_utc: from.with_timezone(&Utc).to_rfc3339(), end_utc: (from + Duration::minutes(mins)).with_timezone(&Utc).to_rfc3339(),
            ..Default::default()
        }
    }
    /// the default calendar "main", synced `ago` minutes before `now`, today covered unless `covered` is false
    fn day(now: chrono::DateTime<Local>, ago: i64, covered: bool, events: Vec<Event>) -> Cache {
        let mut c = Cache { events, synced_at_utc: Some((now - Duration::minutes(ago)).with_timezone(&Utc).to_rfc3339()), ..Default::default() };
        c.calendars = vec![Calendar { id: "main".into(), name: "Calendar".into(), is_default: true, ..Default::default() }];
        if covered { let d = now.date_naive(); c.add_coverage("main", d - Duration::days(7), d + Duration::days(35)); }
        c.finalize();
        c
    }
    fn en() -> Settings { let mut st = Settings::default(); st.language = "en".into(); st }

    #[test]
    fn r210_free_slots_are_refused_when_today_was_never_fetched() {
        let now = at("2026-12-16 09:30");
        let c = day(now, 1, false, vec![tev("a", "main", at("2026-12-16 11:00"), 30)]);
        let v = status_at(&c, &en(), now);
        assert_eq!(v["freeSlotsText"], "", "a day no sync covered is not free time: {v}");
        assert_ne!(v["freeSlotsRefusalReason"], "");
    }

    #[test]
    fn r210_free_slots_follow_the_flyouts_staleness_rule() {
        // a 3-minute sync interval: data older than 15 minutes is doubtful in the flyout
        let now = at("2026-12-16 09:30");
        let c = day(now, 20, true, vec![tev("a", "main", at("2026-12-16 11:00"), 30)]);
        let v = status_at(&c, &en(), now);
        assert_eq!(v["syncStatus"], "stale", "{v}");
        assert_eq!(v["freeSlotsText"], "");
    }

    #[test]
    fn r210_free_slots_text_is_the_flyouts_text() {
        let now = at("2026-12-16 09:30");
        let st = en();
        let c = day(now, 1, true, vec![tev("a", "main", at("2026-12-16 11:00"), 30)]);
        let v = status_at(&c, &st, now);
        let mut s2 = st.clone();
        s2.enabled_calendar_ids = crate::layout::enabled_ids(&st, &c.calendars);
        let want = crate::layout::free_slots(&c.events, &s2, now.date_naive(), false, now, &crate::i18n::tr("en")).1;
        assert_eq!(v["syncStatus"], "ok", "{v}");
        assert_eq!(v["freeSlotsText"], want.as_str());
    }

    #[test]
    fn zh10_a_chinese_ui_gives_the_extension_the_english_free_slots_and_titles_as_they_are() {
        let now = at("2026-12-16 09:30");
        let mut zh = en(); zh.language = "zh-Hans".into();
        let mut e = tev("a", "main", at("2026-12-16 11:00"), 30); e.title = "周会".into();
        let c = day(now, 1, true, vec![e]);
        let (vz, ve) = (status_at(&c, &zh, now), status_at(&c, &en(), now));
        assert_eq!(vz["freeSlotsText"], ve["freeSlotsText"], "the extension's free slots stay English for a Chinese UI");
        assert!(vz["freeSlotsText"].as_str().unwrap().starts_with("Availability ("), "{vz}");
        assert_eq!(vz["nextMeeting"]["title"], "周会", "the calendar's own title");
        assert_eq!(vz, ve, "nothing else in the JSON depends on the UI language");
    }

    /// The Command Palette extension (Microsoft Store, FlashCalClient.cs) reads these names and
    /// codes as pull request #1 shipped them (head 636d151). Later versions may add fields; they
    /// never rename, drop, retype or renumber one of these.
    #[test]
    fn contract_v1_is_frozen() {
        // the two flags
        let json = vec!["FlashCal.exe".to_string(), "--cmdpal-json".to_string()];
        assert!(is_contract_query(&json));
        let join = vec!["FlashCal.exe".to_string(), "--cmdpal-join".to_string(), "e1".to_string()];
        assert_eq!(join_request(&join).as_deref(), Some("e1"));
        assert_eq!(SCHEMA_VERSION, 1);

        // --cmdpal-json: top-level fields and their JSON types, in every sync state
        let now = at("2026-12-16 09:30");
        let ok = day(now, 1, true, vec![tev("e1", "main", at("2026-12-16 10:00"), 30), tev("e2", "main", at("2026-12-16 11:00"), 30)]);
        let mut failed = ok.clone();
        failed.last_error = Some("workiq:exited".into());
        failed.sync_failed = true;
        let stale = day(now, 120, true, vec![tev("e1", "main", at("2026-12-16 10:00"), 30)]);
        let empty = day(now, 1, true, vec![]);
        let unknown = { let mut c = ok.clone(); c.synced_at_utc = None; c };
        for (want, c) in [("ok", &ok), ("failed", &failed), ("stale", &stale), ("empty", &empty), ("unknown", &unknown)] {
            let v: Value = serde_json::from_str(&run_json_with(c, &en(), now)).expect("one JSON object");
            assert_eq!(v["schemaVersion"], 1, "{v}");
            assert_eq!(v["syncStatus"], want, "{v}");
            assert!(v["lastSyncIso"].is_string() || v["lastSyncIso"].is_null(), "{v}");
            for k in ["staleReason", "freeSlotsText", "freeSlotsRefusalReason"] { assert!(v[k].is_string(), "{k}: {v}"); }
            assert!(v["nextMeeting"].is_object() || v["nextMeeting"].is_null(), "{v}");
            assert!(v["events"].is_array(), "{v}");
            if want == "ok" {
                assert_eq!(v["staleReason"], "", "{v}");
                assert_ne!(v["freeSlotsText"], "", "a free morning: {v}");
                assert_eq!(v["freeSlotsRefusalReason"], "", "{v}");
            } else {
                assert_ne!(v["staleReason"], "", "{v}");
                assert_eq!(v["freeSlotsText"], "", "not ok: never free time: {v}");
                assert_ne!(v["freeSlotsRefusalReason"], "", "{v}");
            }
        }
        // each event (and nextMeeting) carries these fields with these types
        let v: Value = serde_json::from_str(&run_json_with(&ok, &en(), now)).unwrap();
        let evs = v["events"].as_array().unwrap();
        assert_eq!(evs.len(), 2);
        for e in evs.iter().chain(std::iter::once(&v["nextMeeting"])) {
            for k in ["id", "title", "startUtc", "endUtc"] { assert!(e[k].is_string(), "{k}: {e}"); }
            for k in ["isAllDay", "isCancelled", "hasJoinLink", "isOnline"] { assert!(e[k].is_boolean(), "{k}: {e}"); }
            for k in ["calendarId", "location"] { assert!(e[k].is_string() || e[k].is_null(), "{k}: {e}"); }
            let t = chrono::DateTime::parse_from_rfc3339(e["startUtc"].as_str().unwrap());
            assert!(t.is_ok(), "startUtc is RFC 3339: {e}");
        }
        assert_eq!(v["nextMeeting"]["id"], "e1");
        assert_eq!(v["events"][0]["hasJoinLink"], true);

        // --cmdpal-join: one JSON line and the exit code
        let opened = JoinDecision::Allowed { id: "e1".into(), target: TEAMS.into() };
        assert_eq!(join_reply(&opened, true), (0, json!({"ok": true, "eventId": "e1"})));
        assert_eq!(join_reply(&JoinDecision::UnknownId, false), (2, json!({"ok": false, "reason": "unknown-event-id"})));
        assert_eq!(join_reply(&JoinDecision::NoLink, false), (3, json!({"ok": false, "reason": "no-join-link"})));
        // a link Windows would not open is a refusal (2), never a success
        assert_eq!(join_reply(&opened, false).0, 2);
        assert_eq!(join_reply(&opened, false).1["ok"], false);
        // the ids the extension sends are the ids --cmdpal-json printed
        assert!(matches!(validate_join(&ok, "e1"), JoinDecision::Allowed { .. }));
        let mut nolink = ok.clone();
        nolink.events[0].join_url = None;
        assert_eq!(join_exit_code(&validate_join(&nolink, "e1")), 3);
        assert_eq!(join_exit_code(&validate_join(&ok, "nope")), 2);
    }

    #[test]
    fn r210_a_fully_busy_day_has_empty_free_slots_text() {
        // 2.0.10 review B3: the contract (636d151) says "" when a good sync finds no free slot;
        // the extension shows any non-empty text as free time, so never the flyout's sentence
        let now = at("2026-12-16 09:30");
        let c = day(now, 1, true, vec![tev("busy", "main", at("2026-12-16 07:00"), 13 * 60)]);
        for lang in ["en", "fr", "es", "nl", "pt"] {
            let mut st = en();
            st.language = lang.into();
            let v = status_at(&c, &st, now);
            assert_eq!(v["syncStatus"], "ok", "{v}");
            assert_eq!(v["freeSlotsText"], "", "{lang}: {v}");
            assert_eq!(v["freeSlotsRefusalReason"], "", "not refused, just no free time: {v}");
        }
    }

    #[test]
    fn r210_events_of_hidden_calendars_are_not_listed() {
        let now = at("2026-12-16 09:30");
        let c = day(now, 1, true, vec![tev("shown", "main", at("2026-12-16 11:00"), 30), tev("hidden", "other", at("2026-12-16 12:00"), 30)]);
        let s = serde_json::to_string(&status_at(&c, &en(), now)).unwrap();
        assert!(s.contains("Meeting shown"), "{s}");
        assert!(!s.contains("Meeting hidden"), "the flyout does not show that calendar: {s}");
    }

    #[test]
    fn r210_next_meeting_is_the_next_one_not_a_past_one() {
        let now = at("2026-12-16 09:30");
        // cache order: yesterday first, then this afternoon, then this morning
        let c = day(now, 1, true, vec![
            tev("past", "main", at("2026-12-15 10:00"), 30),
            tev("later", "main", at("2026-12-16 15:00"), 30),
            tev("soon", "main", at("2026-12-16 10:00"), 30),
        ]);
        let v = status_at(&c, &en(), now);
        assert_eq!(v["nextMeeting"]["id"], "soon", "{v}");
        let ids: Vec<&str> = v["events"].as_array().unwrap().iter().map(|e| e["id"].as_str().unwrap()).collect();
        assert_eq!(ids, vec!["soon", "later"], "upcoming only, by start");
    }

    #[test]
    fn r210_join_refuses_a_cancelled_meeting() {
        let now = at("2026-12-16 09:30");
        let mut e = tev("x", "main", at("2026-12-16 10:00"), 30);
        e.is_cancelled = true;
        let c = day(now, 1, true, vec![e]);
        assert_eq!(validate_join(&c, "x"), JoinDecision::NoLink);
    }

    #[test]
    fn r210_join_opens_only_what_the_join_button_opens() {
        let now = at("2026-12-16 09:30");
        let mut bad = tev("bad", "main", at("2026-12-16 10:00"), 30);
        bad.join_url = Some("file:///C:/Windows/System32/calc.exe".into());
        let mut web = tev("web", "main", at("2026-12-16 11:00"), 30);
        web.join_url = Some("https://example.com/agenda".into());
        let good = tev("good", "main", at("2026-12-16 12:00"), 30);
        let c = day(now, 1, true, vec![bad, web, good.clone()]);
        assert_eq!(validate_join(&c, "bad"), JoinDecision::NoLink);
        assert_eq!(validate_join(&c, "web"), JoinDecision::NoLink);
        let want = crate::links::join_target(&good).unwrap();
        assert_eq!(validate_join(&c, "good"), JoinDecision::Allowed { id: "good".into(), target: want });
    }

    #[test]
    fn r210_join_exit_codes_are_the_contracts() {
        // 2.0.10 review B2: the Store extension's contract (pull request #1 head 636d151) says
        // 2 for an unknown id, 3 for a known meeting without a link it may open
        assert_eq!(join_exit_code(&JoinDecision::UnknownId), 2);
        assert_eq!(join_exit_code(&JoinDecision::NoLink), 3);
        assert_eq!(join_exit_code(&JoinDecision::Allowed { id: "a".into(), target: TEAMS.into() }), 0);
    }

    #[test]
    fn r210_the_json_query_writes_no_log_line() {
        let dir = std::env::temp_dir().join(format!("fcr-cmdpal-quiet-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let f = dir.join("t.log");
        let _ = std::fs::remove_file(&f);
        crate::model::set_quiet(true);
        crate::model::log_to(&f, "[cache] own cache unreadable: starting empty");
        crate::model::set_quiet(false);
        let wrote = f.exists();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!wrote, "--cmdpal-json must not write the log");
    }
    #[test]
    fn r211_out_of_office_titles_stay_plain_in_the_contract() {
        // 2.0.11 draws a palm tree, sea and sun before out-of-office titles in the flyout only:
        // the frozen contract (Command Palette JSON) keeps the calendar's own title
        let now = at("2026-12-23 09:30");
        let mut e = tev("hol", "main", at("2026-12-23 11:00"), 60);
        e.show_as = Some("OOF".into());
        e.title = "Holidays".into();
        let v = status_at(&day(now, 1, true, vec![e]), &en(), now);
        let titles: Vec<&str> = v["events"].as_array().unwrap().iter().map(|x| x["title"].as_str().unwrap()).collect();
        assert_eq!(titles, vec!["Holidays"], "{v}");
        assert_eq!(v["nextMeeting"]["title"], "Holidays", "{v}");
        let s = v.to_string();
        for ch in ['\u{1F334}', '\u{1F30A}', '\u{2600}'] { assert!(!s.contains(ch), "no emoji anywhere in the JSON: {s}"); }
    }

    #[test]
    fn r210_next_meeting_skips_a_long_block_that_started_days_ago() {
        // an out-of-office block (not all-day) from Monday to January, a meeting this afternoon
        let now = at("2026-12-23 13:30");
        let c = day(now, 1, true, vec![
            tev("oof", "main", at("2026-12-21 00:00"), 16 * 24 * 60),
            tev("pm", "main", at("2026-12-23 15:00"), 30),
        ]);
        assert_eq!(status_at(&c, &en(), now)["nextMeeting"]["id"], "pm");
        // a meeting that started 5 minutes ago is still the one to join
        let c = day(now, 1, true, vec![tev("late", "main", at("2026-12-23 13:25"), 30), tev("pm", "main", at("2026-12-23 15:00"), 30)]);
        assert_eq!(status_at(&c, &en(), now)["nextMeeting"]["id"], "late");
    }
}
