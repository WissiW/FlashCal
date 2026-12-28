//! Port of wwwroot/js/layout.js: overlap lanes, next-meeting pill, free slots, agenda.

use crate::i18n::Tr;
use crate::model::{Event, Settings};
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, TimeZone, Timelike};

/// Local midnight as unix seconds, memoised (the Windows time-zone call is the hot path).
pub fn day_start(d: NaiveDate) -> i64 {
    thread_local! { static C: std::cell::RefCell<std::collections::HashMap<NaiveDate, i64>> = std::cell::RefCell::new(std::collections::HashMap::new()); }
    C.with(|c| *c.borrow_mut().entry(d).or_insert_with(|| Local.from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap()).earliest().map(|t| t.timestamp()).unwrap_or(0)))
}

/// v1.3 getVisibleEvents: no explicit choice = the default calendar only
pub fn enabled_ids(st: &Settings, cals: &[crate::model::Calendar]) -> Vec<String> {
    if !st.enabled_calendar_ids.is_empty() { return st.enabled_calendar_ids.clone(); }
    match cals.iter().find(|c| c.is_default) { Some(d) => vec![d.id.clone(), "default".into()], None => vec![] }
}
pub fn cal_enabled(st: &Settings, cals: &[crate::model::Calendar], id: &str) -> bool {
    let e = enabled_ids(st, cals);
    e.is_empty() || e.iter().any(|x| x == id)
}

pub fn visible_in<'a>(events: &'a [Event], st: &Settings, cals: &[crate::model::Calendar]) -> Vec<usize> {
    let ids = enabled_ids(st, cals);
    let enabled: Vec<&str> = ids.iter().map(|s| s.as_str()).collect();
    events
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.is_cancelled)
        .filter(|(_, e)| st.show_declined || !e.is_declined())
        .filter(|(_, e)| enabled.is_empty() || e.calendar_id.as_deref().map(|c| enabled.contains(&c)).unwrap_or(true))
        .map(|(i, _)| i)
        .collect()
}

pub fn on_date(e: &Event, d: NaiveDate) -> bool {
    if e.is_all_day {
        return match (e.d0, e.d1) {
            (Some(a), Some(b)) => d >= a && d < b,
            _ => false,
        };
    }
    let s0 = day_start(d);
    let s1 = day_start(d + Duration::days(1));
    e.e > s0 && e.s < s1
}

#[derive(Clone, Copy, Debug)]
pub struct Placed { pub idx: usize, pub top: f32, pub height: f32, pub lane: usize, pub lanes: usize, pub span: usize }

pub fn day_layout(events: &[Event], vis: &[usize], d: NaiveDate) -> (Vec<usize>, Vec<Placed>) {
    let s0 = day_start(d);
    let s1 = day_start(d + Duration::days(1));
    let mut all_day = vec![];
    struct T { idx: usize, top: f32, end: f32, dur: f32 }
    let mut timed: Vec<T> = vec![];
    for &i in vis {
        let e = &events[i];
        if !on_date(e, d) { continue; }
        if e.is_all_day { all_day.push(i); continue; }
        let cs = e.s.max(s0);
        let ce = e.e.min(s1);
        let top = (cs - s0) as f32 / 60.0;
        let dur = (((ce - cs) as f32) / 60.0).max(1.0);
        let vdur = (1440.0 - top).min(dur.max(24.0));
        timed.push(T { idx: i, top, end: top + vdur, dur });
    }
    all_day.sort_by(|a, b| locale_cmp(&events[*a].title, &events[*b].title));
    timed.sort_by(|a, b| a.top.partial_cmp(&b.top).unwrap().then(b.dur.partial_cmp(&a.dur).unwrap()).then(locale_cmp(&events[a.idx].title, &events[b.idx].title)));

    let mut out = vec![];
    let mut cluster: Vec<&T> = vec![];
    let mut cmax = -1.0f32;
    let flush = |cluster: &mut Vec<&T>, out: &mut Vec<Placed>| {
        if cluster.is_empty() { return; }
        let mut lane_ends: Vec<f32> = vec![];
        let mut assigned: Vec<(&T, usize)> = vec![];
        for it in cluster.iter() {
            let lane = match lane_ends.iter().position(|&end| end <= it.top + 0.01) {
                Some(l) => { lane_ends[l] = it.end; l }
                None => { lane_ends.push(it.end); lane_ends.len() - 1 }
            };
            assigned.push((it, lane));
        }
        let total = lane_ends.len();
        for (it, lane) in &assigned {
            let mut span = 1;
            for next in lane + 1..total {
                let blocked = assigned.iter().any(|(o, l)| *l == next && o.top < it.end - 0.01 && o.end > it.top + 0.01);
                if blocked { break; }
                span += 1;
            }
            out.push(Placed { idx: it.idx, top: it.top, height: (it.end - it.top).max(24.0), lane: *lane, lanes: total, span });
        }
        cluster.clear();
    };
    for it in &timed {
        if cluster.is_empty() || it.top < cmax - 0.01 {
            cluster.push(it);
            if it.end > cmax { cmax = it.end; }
        } else {
            flush(&mut cluster, &mut out);
            cluster.push(it);
            cmax = it.end;
        }
    }
    flush(&mut cluster, &mut out);
    (all_day, out)
}

pub struct Next { pub idx: usize, pub live: bool, pub mins: i64 }

pub fn next_meeting(events: &[Event], vis: &[usize], now: i64) -> Option<Next> {
    let elig: Vec<usize> = vis.iter().copied().filter(|&i| {
        let e = &events[i];
        !e.is_cancelled && !e.is_all_day && !e.is_declined() && e.e > now
    }).collect();
    let mut live: Vec<usize> = elig.iter().copied().filter(|&i| events[i].s <= now).collect();
    live.sort_by(|&a, &b| (events[b].join_url.is_some() as i32).cmp(&(events[a].join_url.is_some() as i32)).then(events[a].e.cmp(&events[b].e)));
    let mut up: Vec<usize> = elig.iter().copied().filter(|&i| {
        let diff = (events[i].s - now) as f64 / 60.0;
        diff > 0.0 && diff <= 15.0
    }).collect();
    up.sort_by(|&a, &b| events[a].s.cmp(&events[b].s).then((events[b].join_url.is_some() as i32).cmp(&(events[a].join_url.is_some() as i32))));
    if let Some(&u) = up.first() {
        let mins_f = (events[u].s - now) as f64 / 60.0;
        if live.is_empty() || mins_f <= 5.0 {
            return Some(Next { idx: u, live: false, mins: (mins_f.ceil() as i64).max(1) });
        }
    }
    live.first().map(|&l| Next { idx: l, live: true, mins: 0 })
}

pub fn hm(t: DateTime<Local>) -> String { format!("{:02}:{:02}", t.hour(), t.minute()) }

/// The dates free slots evaluate (one list for the slots and for the "synced?" check): the
/// selected day, or 3 workdays from it (weekends skipped, the rest of today skipped after work
/// hours); dates in the past and a today already over are left out.
pub fn slot_dates(st: &Settings, sel: NaiveDate, week: bool, now: DateTime<Local>) -> Vec<NaiveDate> {
    let day_count = if week { 3 } else { 1 };
    let sh = st.workday_start_hour.clamp(5, 14);
    let eh = st.workday_end_hour.clamp(sh + 1, 23);
    let today = now.date_naive();
    let rounded = round15(now);
    let mut dates = vec![];
    let mut cur = sel;
    if day_count > 1 && cur == today && rounded >= at_hour(cur, eh) { cur = cur + Duration::days(1); }
    while dates.len() < day_count {
        let wd = cur.weekday().num_days_from_monday();
        if day_count == 1 || wd < 5 { dates.push(cur); }
        cur = cur + Duration::days(1);
    }
    dates.into_iter().filter(|&d| {
        if d < today { return false; }
        let eff = if d == today && rounded > at_hour(d, sh) { rounded } else { at_hour(d, sh) };
        eff < at_hour(d, eh)
    }).collect()
}
fn round15(now: DateTime<Local>) -> DateTime<Local> {
    let mut r = now.with_second(0).unwrap().with_nanosecond(0).unwrap();
    let m = now.minute() % 15;
    if m != 0 || now.second() > 0 { r = r + Duration::minutes((15 - m) as i64); }
    r
}
fn at_hour(d: NaiveDate, h: u32) -> DateTime<Local> { Local.from_local_datetime(&d.and_hms_opt(h, 0, 0).unwrap()).earliest().unwrap() }

/// The calendars free slots rely on: the day view's choice (the "default" alias resolved), or,
/// with no choice and no default calendar (ICS only), every calendar listed. A chosen calendar
/// the list lacks is still waited for (unknown, never free); only a feed that is no longer on
/// is not
pub fn slot_calendars(st: &Settings, cals: &[crate::model::Calendar]) -> Vec<String> {
    let e = enabled_ids(st, cals);
    let ids: Vec<String> = if e.is_empty() { cals.iter().map(|c| c.id.clone()).collect() } else { e.into_iter().filter(|x| x != "default").collect() };
    ids.into_iter().filter(|id| !id.starts_with(crate::ics::ID_PREFIX) || st.ics_feeds.iter().any(|f| f.id == *id && f.enabled)).collect()
}

/// "GMT" or "UTC+01:00" for the offset of `t`
fn tz_label(t: DateTime<Local>) -> String {
    let off = t.offset().local_minus_utc() / 60;
    if off == 0 { "GMT".to_string() } else { format!("UTC{}{:02}:{:02}", if off >= 0 { "+" } else { "-" }, off.abs() / 60, off.abs() % 60) }
}

pub fn free_slots(events: &[Event], st: &Settings, sel: NaiveDate, week: bool, now: DateTime<Local>, tr: &Tr) -> (usize, String) {
    let sh = st.workday_start_hour.clamp(5, 14);
    let eh = st.workday_end_hour.clamp(sh + 1, 23);
    let min_m = st.min_free_slot_minutes.max(15) as i64;
    let enabled = &st.enabled_calendar_ids;
    let busy: Vec<&Event> = events.iter().filter(|e| {
        !e.is_cancelled && !e.is_declined() && !matches!(e.show().as_str(), "free" | "workingelsewhere")
            && (enabled.is_empty() || e.calendar_id.as_ref().map(|c| enabled.contains(c)).unwrap_or(true))
    }).collect();
    let today = now.date_naive();
    let rounded = round15(now);
    let at = at_hour;
    let dates = slot_dates(st, sel, week, now);
    let mut lines = vec![];
    let mut shown: Vec<NaiveDate> = vec![];
    let mut total = 0;
    for d in dates {
        if d < today { continue; }
        let ws = at(d, sh);
        let we = at(d, eh);
        let eff = if d == today && rounded > ws { rounded } else { ws };
        if eff >= we { continue; }
        let (e0, e1) = (eff.timestamp(), we.timestamp());
        let mut iv: Vec<(i64, i64)> = vec![];
        for ev in &busy {
            if ev.is_all_day { if on_date(ev, d) { iv.push((e0, e1)); } continue; }
            if ev.e <= e0 || ev.s >= e1 { continue; }
            iv.push((ev.s.max(e0), ev.e.min(e1)));
        }
        iv.sort();
        let mut merged: Vec<(i64, i64)> = vec![];
        for x in iv {
            match merged.last_mut() {
                Some(l) if x.0 <= l.1 => { if x.1 > l.1 { l.1 = x.1; } }
                _ => merged.push(x),
            }
        }
        let f = |t: i64| hm(Local.timestamp_opt(t, 0).unwrap());
        let mut slots = vec![];
        let mut free = e0;
        for (bs, be) in merged {
            if bs > free && (bs - free) / 60 >= min_m { slots.push(format!("{}-{}", f(free), f(bs))); }
            if be > free { free = be; }
        }
        if e1 > free && (e1 - free) / 60 >= min_m { slots.push(format!("{}-{}", f(free), f(e1))); }
        if !slots.is_empty() {
            shown.push(d);
            total += slots.len();
            let lbl = tr.date_short(d);
            lines.push(tr.availability_line(&lbl, &slots.join(", ")));
        }
    }
    if lines.is_empty() { return (0, tr.no_free_slots.to_string()); }
    // the offset of the dates advertised, not of today: across a clock change each date
    // that differs from the first says its own
    let tz = tz_label(at(shown[0], sh));
    let lines: Vec<String> = lines.into_iter().zip(shown.iter()).map(|(l, d)| { let z = tz_label(at(*d, sh)); if z == tz { l } else { format!("{l} ({z})") } }).collect();
    let head = tr.availability_head(&tz);
    (total, format!("{}\n{}", head, lines.join("\n")))
}

/// 14 days from `start`, grouped by day
pub fn agenda(events: &[Event], vis: &[usize], start: NaiveDate) -> Vec<(NaiveDate, Vec<usize>)> {
    let mut out = vec![];
    for i in 0..14 {
        let d = start + Duration::days(i);
        let mut v: Vec<usize> = vis.iter().copied().filter(|&k| on_date(&events[k], d)).collect();
        if v.is_empty() { continue; }
        v.sort_by(|&a, &b| (events[b].is_all_day as i32).cmp(&(events[a].is_all_day as i32)).then(events[a].s.cmp(&events[b].s)));
        out.push((d, v));
    }
    out
}

/// Full-width ASCII (U+FF01..U+FF5E, typed with a Chinese keyboard) as half-width, for matching
/// only (2.0.14): ＡＢＣ finds ABC and the reverse. The text drawn or kept never changes
pub fn fold_width(s: &str) -> String {
    s.chars().map(|c| match c { '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c), _ => c }).collect()
}

pub fn search(events: &[Event], vis: &[usize], q: &str) -> Vec<(NaiveDate, Vec<usize>)> {
    let key = |s: &str| fold_width(s).to_lowercase();
    let q = key(q.trim());
    let mut hits: Vec<usize> = vis.iter().copied().filter(|&i| {
        let e = &events[i];
        key(&e.title).contains(&q)
            || key(e.location.as_deref().unwrap_or("")).contains(&q)
            || key(e.organizer_name.as_deref().unwrap_or("")).contains(&q)
            || e.attendees.iter().any(|a| key(a.name.as_deref().unwrap_or("")).contains(&q) || key(a.email.as_deref().unwrap_or("")).contains(&q))
    }).collect();
    hits.sort_by_key(|&i| events[i].s);
    hits.truncate(60);
    let mut out: Vec<(NaiveDate, Vec<usize>)> = vec![];
    for i in hits {
        let d = events[i].start_local().date_naive();
        match out.last_mut() {
            Some((ld, v)) if *ld == d => v.push(i),
            _ => out.push((d, vec![i])),
        }
    }
    out
}

pub fn week_start(d: NaiveDate) -> NaiveDate { d - Duration::days(d.weekday().num_days_from_monday() as i64) }

/// String.prototype.localeCompare equivalent (ICU root collation, the parts that matter for
/// titles): spaces < punctuation < symbols and emoji < digits < letters; letters compared without
/// case and accents first, then accents, then lowercase before uppercase.
pub fn locale_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering::Equal;
    fn base(c: char) -> char {
        let l = c.to_lowercase().next().unwrap_or(c);
        match l {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
            'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' => 'i',
            'ñ' | 'ń' | 'ň' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => 'o',
            'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => 'u',
            'ý' | 'ÿ' => 'y',
            'ś' | 'š' => 's',
            'ź' | 'ż' | 'ž' => 'z',
            _ => l,
        }
    }
    fn class(c: char) -> u8 {
        if c.is_whitespace() { 0 }
        else if "_-,;:!?.'\"()[]{}@*/\\&#%`^".contains(c) || ('\u{2010}'..='\u{2027}').contains(&c) || ('\u{2030}'..='\u{205E}').contains(&c) { 1 }
        else if c.is_numeric() { 3 }
        else if c.is_alphabetic() { 4 }
        else { 2 }
    }
    // ICU root order inside the punctuation class
    const PUNCT: &str = "_-,;:!?.'\"()[]{}@*/\\&#%`^";
    let key = |c: char| -> (u8, char) {
        let k = class(c);
        if k == 1 { if let Some(i) = PUNCT.chars().position(|p| p == c) { return (1, char::from_u32(i as u32).unwrap()); } }
        (k, base(c))
    };
    let pa: Vec<(u8, char)> = a.chars().map(key).collect();
    let pb: Vec<(u8, char)> = b.chars().map(key).collect();
    let p = pa.cmp(&pb);
    if p != Equal { return p; }
    let accent = |s: &str| s.chars().map(|c| c.to_lowercase().next().unwrap_or(c) != base(c)).collect::<Vec<bool>>();
    let s2 = accent(a).cmp(&accent(b));
    if s2 != Equal { return s2; }
    let upper = |s: &str| s.chars().map(|c| c.is_uppercase()).collect::<Vec<bool>>();
    upper(a).cmp(&upper(b)).then(a.cmp(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(title: &str, s: i64) -> Event { Event { title: title.into(), s, e: s + 1800, ..Default::default() } }

    #[test]
    fn zh14_search_folds_full_width_letters_and_digits_for_matching_only() {
        let evs = vec![ev("ABC review 2027", 1_798_000_000), ev("ＱＢＲ 第１季度", 1_798_003_600), ev("Lunch", 1_798_007_200)];
        let vis = vec![0, 1, 2];
        let hit = |q: &str| search(&evs, &vis, q).into_iter().flat_map(|(_, v)| v).collect::<Vec<usize>>();
        assert_eq!(hit("ＡＢＣ"), vec![0], "full-width query, half-width title");
        assert_eq!(hit("ａｂｃ"), vec![0]);
        assert_eq!(hit("２０２７"), vec![0]);
        assert_eq!(hit("qbr"), vec![1], "half-width query, full-width title");
        assert_eq!(hit("第1季度"), vec![1]);
        assert_eq!(hit("lunch"), vec![2], "plain search unchanged");
        assert_eq!(evs[1].title, "ＱＢＲ 第１季度", "the title is drawn and kept as typed");
    }
}
