//! Tray icon tooltip, port of v1.3 TrayTooltipFormatter: next meeting today (with minutes
//! when within the hour), the live one, or "clear for today", clamped to 63 UTF-16 units.

use crate::model::Event;
use chrono::{TimeZone, Utc};

pub const MAX_LEN: usize = 63;

pub fn format<Tz: TimeZone>(events: &[Event], enabled: &[String], now_utc: i64, tz: &Tz, lang: &str) -> String {
    let lang = match lang.trim().to_ascii_lowercase().as_str() { "fr" => "fr", "es" => "es", "nl" => "nl", "pt" => "pt", "zh-hans" => crate::i18n::ZH, _ => "en" };
    let x = crate::i18n::extra(lang);
    let local = |ts: i64| tz.from_utc_datetime(&chrono::DateTime::<Utc>::from_timestamp(ts, 0).unwrap_or_default().naive_utc());
    let today = local(now_utc).date_naive();
    let eligible: Vec<&Event> = events.iter().filter(|e| {
        !e.is_cancelled && !e.is_all_day && !e.is_declined()
            // the flyout's rule (layout::visible_in): an event without a calendar id is shown
            && (enabled.is_empty() || e.calendar_id.is_none() || enabled.iter().any(|c| Some(c.as_str()) == e.calendar_id.as_deref()))
            && e.e > now_utc
    }).collect();
    // live: with a join link first, then the one ending first (stable like LINQ OrderBy)
    let mut live: Vec<&Event> = eligible.iter().copied().filter(|e| e.s <= now_utc).collect();
    live.sort_by_key(|e| (e.join_url.as_deref().map(|u| u.trim().is_empty()).unwrap_or(true), e.e));
    let mut next: Vec<&Event> = eligible.iter().copied().filter(|e| e.s > now_utc && local(e.s).date_naive() == today).collect();
    next.sort_by_key(|e| e.s);
    let (live, next) = (live.first(), next.first());
    if let Some(n) = next {
        if live.is_none() || (n.s - now_utc) as f64 / 60.0 <= 5.0 {
            let st = { use chrono::Timelike; let l = local(n.s); format!("{:02}:{:02}", l.hour(), l.minute()) };
            let mins = ((n.s - now_utc) as f64 / 60.0).ceil() as i64;
            let prefix = if mins > 0 && mins <= 60 { format!("FlashCal · {st} {} ", crate::i18n::Tr::fill(x.tip_next, mins)) } else { format!("FlashCal · {st} ") };
            return clamp(&(prefix + n.title.trim()), MAX_LEN);
        }
    }
    if let Some(l) = live {
        return clamp(&(x.tip_live.to_string() + l.title.trim()), MAX_LEN);
    }
    x.tip_clear.to_string()
}

/// "Clear for today" is a claim: when today's data is not known for every calendar (never
/// synced, a failed week, a failed sync), `unknown` is said instead (2.0.5)
pub fn with_trust(t: String, lang: &str, unknown: Option<&str>) -> String {
    match unknown {
        Some(u) if t == format(&[], &[], 0, &Utc, lang) => clamp(&format!("FlashCal · {u}"), MAX_LEN),
        _ => t,
    }
}

/// v1.3 ClampWithEllipsis, counted in UTF-16 units like .NET string.Length
pub fn clamp(text: &str, max: usize) -> String {
    if text.encode_utf16().count() <= max { return text.to_string(); }
    if max <= 1 { return text.chars().take(max).collect(); }
    let mut out = String::new();
    let mut n = 0;
    for c in text.chars() {
        if n + c.len_utf16() > max - 1 { break; }
        n += c.len_utf16();
        out.push(c);
    }
    out.trim_end().to_string() + "…"
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{DateTime, FixedOffset};

    fn ev(id: &str, s: &str, e: &str, title: &str) -> Event {
        let mut x = Event { id: id.into(), calendar_id: Some("cal-1".into()), title: title.into(), start_utc: s.into(), end_utc: e.into(), show_as: Some("busy".into()), response_status: Some("accepted".into()), ..Default::default() };
        x.finalize();
        x
    }
    fn t(s: &str) -> i64 { DateTime::parse_from_rfc3339(s).unwrap().timestamp() }

    /// same cases as v1.3 TrayTooltipFormatterTests
    #[test]
    fn bug7_tooltip_shows_next_live_or_clear_like_v13() {
        let now = t("2026-12-11T13:50:00Z");
        let tz = FixedOffset::east_opt(0).unwrap();
        let cal = vec!["cal-1".to_string()];
        let long = "Extremely Long Executive Architecture Review Meeting With Many Stakeholders Across UKI";
        let up = ev("u1", "2026-12-11T14:00:00Z", "2026-12-11T15:00:00Z", long);
        let tip = format(&[up], &cal, now, &tz, "fr");
        assert!(tip.encode_utf16().count() <= MAX_LEN, "{tip}");
        assert!(tip.starts_with("FlashCal · 14:00 (10m) "), "{tip}");
        assert!(tip.ends_with('…'), "{tip}");
        let live = ev("l1", "2026-12-11T13:30:00Z", "2026-12-11T14:30:00Z", "Weekly Sync");
        for (lang, want) in [("en", "FlashCal · Live: Weekly Sync"), ("es", "FlashCal · En curso: Weekly Sync"), ("nl", "FlashCal · Bezig: Weekly Sync"), ("pt", "FlashCal · Em curso: Weekly Sync"), ("fr", "FlashCal · En cours: Weekly Sync")] {
            assert_eq!(format(std::slice::from_ref(&live), &cal, now, &tz, lang), want);
        }
        for (lang, want) in [("fr", "FlashCal · Aucun autre RDV"), ("en", "FlashCal · Clear for today"), ("es", "FlashCal · Sin más reuniones"), ("nl", "FlashCal · Geen afspraken meer"), ("pt", "FlashCal · Sem mais reuniões")] {
            assert_eq!(format(&[], &cal, now, &tz, lang), want);
        }
    }

    #[test]
    fn bug7_imminent_next_beats_an_ending_live_meeting_and_filters_apply() {
        let now = t("2026-12-11T13:57:00Z");
        let tz = FixedOffset::east_opt(3600).unwrap();
        let cal = vec!["cal-1".to_string()];
        let live = ev("l1", "2026-12-11T13:00:00Z", "2026-12-11T14:00:00Z", "Ending");
        let next = ev("n1", "2026-12-11T14:00:00Z", "2026-12-11T14:30:00Z", "Next one");
        assert_eq!(format(&[live.clone(), next.clone()], &cal, now, &tz, "en"), "FlashCal · 15:00 (3m) Next one");
        let mut declined = next.clone(); declined.response_status = Some("declined".into());
        let mut cancelled = next.clone(); cancelled.is_cancelled = true;
        let mut other_cal = next.clone(); other_cal.calendar_id = Some("cal-2".into());
        assert_eq!(format(&[live.clone(), declined, cancelled, other_cal], &cal, now, &tz, "en"), "FlashCal · Live: Ending");
        // no enabled list = every calendar
        let mut later = ev("x", "2026-12-11T16:00:00Z", "2026-12-11T16:30:00Z", "Later"); later.calendar_id = Some("cal-9".into());
        assert_eq!(format(&[later], &[], now, &tz, "en"), "FlashCal · 17:00 Later");
        // tomorrow does not count as "next today"
        let tomorrow = ev("t", "2026-12-12T09:00:00Z", "2026-12-12T09:30:00Z", "Tomorrow");
        assert_eq!(format(&[tomorrow], &cal, now, &tz, "en"), "FlashCal · Clear for today");
    }

    #[test]
    fn tek2_the_tooltip_never_calls_an_unknown_day_clear() {
        let tz = chrono::FixedOffset::east_opt(0).unwrap();
        let clear = format(&[], &[], 0, &tz, "en");
        assert_eq!(with_trust(clear.clone(), "en", Some("Sync incomplete")), "FlashCal · Sync incomplete");
        assert_eq!(with_trust(clear.clone(), "en", None), clear);
        assert_eq!(with_trust("FlashCal · 15:00 Next".into(), "en", Some("Sync incomplete")), "FlashCal · 15:00 Next", "a meeting it knows is still said");
    }

    #[test]
    fn zh9_the_tooltip_in_simplified_chinese() {
        let now = t("2026-12-11T13:50:00Z");
        let tz = FixedOffset::east_opt(0).unwrap();
        let cal = vec!["cal-1".to_string()];
        let up = ev("u1", "2026-12-11T14:00:00Z", "2026-12-11T15:00:00Z", "周会");
        assert_eq!(format(std::slice::from_ref(&up), &cal, now, &tz, "zh-Hans"), "FlashCal · 14:00 (10 分钟后) 周会");
        let live = ev("l1", "2026-12-11T13:30:00Z", "2026-12-11T14:30:00Z", "周会");
        assert_eq!(format(std::slice::from_ref(&live), &cal, now, &tz, "zh-Hans"), "FlashCal · 正在进行：周会");
        assert_eq!(format(&[], &cal, now, &tz, "zh-Hans"), "FlashCal · 今天没有其他会议");
        assert_eq!(with_trust(format(&[], &cal, now, &tz, "zh-Hans"), "zh-Hans", Some("同步不完整")), "FlashCal · 同步不完整");
        // a long Chinese title is cut on a character, never inside one (63 UTF-16 units)
        let long: String = "季度规划会议".repeat(20);
        let tip = format(&[ev("u2", "2026-12-11T14:00:00Z", "2026-12-11T15:00:00Z", &long)], &cal, now, &tz, "zh-Hans");
        assert!(tip.encode_utf16().count() <= MAX_LEN && tip.ends_with('…'), "{tip}");
        // emoji (two UTF-16 units each) are never split
        let emoji: String = "🌴".repeat(40);
        let tip = format(&[ev("u3", "2026-12-11T14:00:00Z", "2026-12-11T15:00:00Z", &emoji)], &cal, now, &tz, "en");
        assert!(tip.encode_utf16().count() <= MAX_LEN && !tip.contains('\u{FFFD}'), "{tip}");
    }
}
