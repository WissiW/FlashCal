//! Command Palette v1 read-only contract.
//!
//! Two entry points, both built only from cache fields this module owns:
//!   `FlashCal.exe --cmdpal-json`       -> one JSON object on stdout. No window, no single-instance
//!                                         lock, no writes. Handled before the GUI starts.
//!   `FlashCal.exe --cmdpal-join <id>`  -> validates the id against FlashCal's own cache, then asks
//!                                         the running flyout to open it. Never accepts a raw URL.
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
pub const STALE_AFTER_MINUTES: i64 = 30;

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
pub fn classify(event_count: usize, sync_failed: bool, last_sync_age_min: Option<i64>) -> (SyncStatus, String) {
    if sync_failed {
        return (SyncStatus::Failed, "The last sync failed. Free slots are hidden until a sync succeeds.".into());
    }
    match last_sync_age_min {
        None if event_count == 0 => (SyncStatus::Empty, "No calendar data has been synced yet. Free slots are hidden.".into()),
        None => (SyncStatus::Unknown, "The last sync time is unknown. Free slots are hidden.".into()),
        Some(age) if age > STALE_AFTER_MINUTES => (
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

/// Whole minutes since `synced_at_utc`, or None when it is missing or unparseable.
pub fn sync_age_minutes(synced_at_utc: Option<&str>) -> Option<i64> {
    let s = synced_at_utc?;
    let t = chrono::DateTime::parse_from_rfc3339(s).ok()?;
    let age = Utc::now().signed_duration_since(t.with_timezone(&Utc));
    Some(age.num_minutes().max(0))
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
    /// A cached event carries this id and a join link FlashCal itself validated.
    Allowed { id: String, has_link: bool },
    /// No cached event carries this id.
    UnknownId,
    /// The id belongs to an event with no validated join link.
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
        Some(ev) => {
            let has_link = ev.join_url.as_deref().map(|u| !u.trim().is_empty()).unwrap_or(false);
            if has_link { JoinDecision::Allowed { id: ev.id.clone(), has_link } } else { JoinDecision::NoLink }
        }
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

/// Calculates today's fresh free time from the same validated event cache.
/// It intentionally returns plain local-time text and never reads another file.
fn free_slots_text(cache: &Cache) -> String {
    let today = chrono::Local::now().date_naive();
    let work_start = today.and_hms_opt(9, 0, 0).unwrap();
    let work_end = today.and_hms_opt(18, 0, 0).unwrap();
    let mut busy: Vec<(chrono::NaiveDateTime, chrono::NaiveDateTime)> = cache.events.iter()
        .filter(|e| !e.is_cancelled)
        .filter_map(|e| {
            let s = chrono::DateTime::parse_from_rfc3339(&e.start_utc).ok()?.with_timezone(&chrono::Local).naive_local();
            let end = chrono::DateTime::parse_from_rfc3339(&e.end_utc).ok()?.with_timezone(&chrono::Local).naive_local();
            if end <= work_start || s >= work_end || s.date() != today { return None; }
            Some((s.max(work_start), end.min(work_end)))
        }).collect();
    busy.sort_by_key(|x| x.0);
    let mut cursor = work_start;
    let mut slots = Vec::new();
    for (start, end) in busy {
        if start.signed_duration_since(cursor).num_minutes() >= 30 {
            slots.push(format!("{}-{}", cursor.format("%H:%M"), start.format("%H:%M")));
        }
        if end > cursor { cursor = end; }
    }
    if work_end.signed_duration_since(cursor).num_minutes() >= 30 {
        slots.push(format!("{}-{}", cursor.format("%H:%M"), work_end.format("%H:%M")));
    }
    if slots.is_empty() { String::new() } else { format!("Free slots today: {}", slots.join(", ")) }
}

/// Builds the full `status` response. Pure: every input is explicit, so it is unit-testable.
pub fn status_response(cache: &Cache, now_min: i64) -> Value {
    let _ = now_min;
    let failed = sync_failed(cache);
    let age = sync_age_minutes(cache.synced_at_utc.as_deref());
    let live: Vec<_> = cache.events.iter().filter(|e| !e.is_cancelled).collect();
    let (status, reason) = classify(live.len(), failed, age);

    let now = Utc::now();
    let upcoming: Vec<Value> = live
        .iter()
        .filter(|e| {
            chrono::DateTime::parse_from_rfc3339(&e.end_utc)
                .map(|end| end.with_timezone(&Utc) + chrono::Duration::minutes(-UPCOMING_MINUTES) >= now - chrono::Duration::minutes(UPCOMING_MINUTES * 2))
                .unwrap_or(true)
        })
        .take(50)
        .map(|e| event_json(e))
        .collect();

    let (slots_text, refusal) = free_slots_field(status, &free_slots_text(cache), &reason);

    json!({
        "schemaVersion": SCHEMA_VERSION,
        "syncStatus": status.as_str(),
        "lastSyncIso": cache.synced_at_utc,
        "staleReason": reason,
        "nextMeeting": upcoming.first().cloned().unwrap_or(Value::Null),
        "events": upcoming,
        "freeSlotsText": slots_text,
        "freeSlotsRefusalReason": refusal,
    })
}

/// Serialises the contract response. Never panics: a serialisation error yields a minimal,
/// honest object rather than invalid output.
pub fn run_json(cache: &Cache) -> String {
    let v = status_response(cache, 0);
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
        let c = cache_with(vec![ev("known", Some("https://teams.example/x"))], false, Some("2026-12-22T10:00:00Z"));
        assert_eq!(validate_join(&c, "known"), JoinDecision::Allowed { id: "known".into(), has_link: true });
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
}
