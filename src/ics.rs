//! ICS feeds (RFC 5545), port of v1.3 IcsCalendarProvider (Ical.Net 5.2.4) without a library:
//! parser, RRULE / RDATE / EXDATE / RECURRENCE-ID expansion, TZID via tz.rs, event mapping
//! (same ids, fields and rules as v1.3), feed URL checks (https only, no private host).
//! Traps of the ics-calendar plugin avoided on purpose: a never-ending RRULE that starts in
//! 1970 jumps straight to the window instead of stepping from DTSTART.

use crate::model::{Attendee, Event, MAX_ATTENDEES};
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike, Utc, Weekday};
use std::collections::{HashMap, HashSet};

pub const ID_PREFIX: &str = "ics:";
pub const MAX_FEED_BYTES: usize = 10 * 1024 * 1024;
pub const MAX_OCCURRENCES: usize = 1000;
pub const COLORS: [&str; 7] = ["preset4", "preset8", "preset1", "preset5", "preset9", "preset3", "preset7"];

// ---------------------------------------------------------------------------------------------
// lines and properties

#[derive(Clone, Debug, Default)]
pub struct Prop { pub name: &'static str, pub params: Vec<(std::borrow::Cow<'static, str>, String)>, pub value: String }
impl Prop {
    pub fn param(&self, k: &str) -> Option<&str> { self.params.iter().find(|(a, _)| a.eq_ignore_ascii_case(k)).map(|(_, v)| v.as_str()) }
}

/// Only the properties the mapper reads are kept (2.0.5): 150,000 junk X- lines cost nothing
/// per occurrence, and a VEVENT keeps at most MAX_PROPS of them (attendees past 1000 are
/// only counted)
#[derive(Clone, Debug, Default)]
pub struct VEvent { pub props: Vec<Prop>, pub extra_attendees: u32 }
const KEPT: [&str; 20] = ["ATTENDEE", "CATEGORIES", "DESCRIPTION", "DTEND", "DTSTART", "DURATION", "EXDATE", "LOCATION", "ORGANIZER", "RDATE", "RECURRENCE-ID", "RRULE", "STATUS", "SUMMARY", "TRANSP", "UID", "URL", "X-GOOGLE-CONFERENCE", "X-MICROSOFT-CDO-BUSYSTATUS", "X-MICROSOFT-SKYPETEAMSMEETINGURL"];
const MAX_PROPS: usize = 2000;
const MAX_ATTENDEE_PROPS: usize = 1000;
impl VEvent {
    fn get(&self, n: &str) -> Option<&Prop> { #[cfg(test)] work::add(|w| w.props += self.props.len()); self.props.iter().find(|p| p.name == n) }
    fn all<'a>(&'a self, n: &'a str) -> impl Iterator<Item = &'a Prop> + 'a { #[cfg(test)] work::add(|w| w.props += self.props.len()); self.props.iter().filter(move |p| p.name == n) }
    fn text(&self, n: &str) -> Option<String> { self.get(n).map(|p| unescape(&p.value)) }
}

#[derive(Debug, Default)]
pub struct Feed { pub name: Option<String>, pub events: Vec<VEvent>, /** a VEVENT had more properties than kept */ pub truncated: bool }

#[inline]
fn kept_prop(n: &[u8]) -> Option<&'static str> {
    match n.len() {
        3 if n.eq_ignore_ascii_case(b"UID") => Some("UID"),
        3 if n.eq_ignore_ascii_case(b"URL") => Some("URL"),
        5 if n.eq_ignore_ascii_case(b"DTEND") => Some("DTEND"),
        5 if n.eq_ignore_ascii_case(b"RDATE") => Some("RDATE"),
        5 if n.eq_ignore_ascii_case(b"RRULE") => Some("RRULE"),
        6 if n.eq_ignore_ascii_case(b"EXDATE") => Some("EXDATE"),
        6 if n.eq_ignore_ascii_case(b"STATUS") => Some("STATUS"),
        6 if n.eq_ignore_ascii_case(b"TRANSP") => Some("TRANSP"),
        7 if n.eq_ignore_ascii_case(b"DTSTART") => Some("DTSTART"),
        7 if n.eq_ignore_ascii_case(b"SUMMARY") => Some("SUMMARY"),
        8 if n.eq_ignore_ascii_case(b"ATTENDEE") => Some("ATTENDEE"),
        8 if n.eq_ignore_ascii_case(b"DURATION") => Some("DURATION"),
        8 if n.eq_ignore_ascii_case(b"LOCATION") => Some("LOCATION"),
        9 if n.eq_ignore_ascii_case(b"ORGANIZER") => Some("ORGANIZER"),
        10 if n.eq_ignore_ascii_case(b"CATEGORIES") => Some("CATEGORIES"),
        11 if n.eq_ignore_ascii_case(b"DESCRIPTION") => Some("DESCRIPTION"),
        13 if n.eq_ignore_ascii_case(b"RECURRENCE-ID") => Some("RECURRENCE-ID"),
        19 if n.eq_ignore_ascii_case(b"X-GOOGLE-CONFERENCE") => Some("X-GOOGLE-CONFERENCE"),
        26 if n.eq_ignore_ascii_case(b"X-MICROSOFT-CDO-BUSYSTATUS") => Some("X-MICROSOFT-CDO-BUSYSTATUS"),
        32 if n.eq_ignore_ascii_case(b"X-MICROSOFT-SKYPETEAMSMEETINGURL") => Some("X-MICROSOFT-SKYPETEAMSMEETINGURL"),
        _ => None,
    }
}

#[inline]
fn param_key(raw: &str) -> std::borrow::Cow<'static, str> {
    use std::borrow::Cow;
    let b = raw.trim().as_bytes();
    match b.len() {
        2 if b.eq_ignore_ascii_case(b"CN") => Cow::Borrowed("CN"),
        4 if b.eq_ignore_ascii_case(b"TZID") => Cow::Borrowed("TZID"),
        4 if b.eq_ignore_ascii_case(b"ROLE") => Cow::Borrowed("ROLE"),
        4 if b.eq_ignore_ascii_case(b"RSVP") => Cow::Borrowed("RSVP"),
        5 if b.eq_ignore_ascii_case(b"VALUE") => Cow::Borrowed("VALUE"),
        6 if b.eq_ignore_ascii_case(b"CUTYPE") => Cow::Borrowed("CUTYPE"),
        8 if b.eq_ignore_ascii_case(b"PARTSTAT") => Cow::Borrowed("PARTSTAT"),
        8 if b.eq_ignore_ascii_case(b"LANGUAGE") => Cow::Borrowed("LANGUAGE"),
        _ => Cow::Owned(raw.trim().to_ascii_uppercase()),
    }
}

fn contains_begin_vcalendar(b: &[u8]) -> bool {
    const PAT: &[u8; 15] = b"BEGIN:VCALENDAR";
    if b.len() < PAT.len() { return false; }
    let end = b.len() - PAT.len();
    let mut i = 0;
    while i <= end {
        if (b[i] | 32) == b'b' && b[i..i + 15].eq_ignore_ascii_case(PAT) { return true; }
        i += 1;
    }
    false
}

#[inline]
fn find_nl(b: &[u8]) -> Option<usize> {
    const NL: u64 = 0x0A0A_0A0A_0A0A_0A0A;
    const LO: u64 = 0x0101_0101_0101_0101;
    const HI: u64 = 0x8080_8080_8080_8080;
    let mut i = 0;
    while i + 16 <= b.len() {
        let w0 = u64::from_le_bytes(b[i..i + 8].try_into().unwrap()) ^ NL;
        let m0 = w0.wrapping_sub(LO) & !w0 & HI;
        if m0 != 0 { return Some(i + (m0.trailing_zeros() as usize >> 3)); }
        let w1 = u64::from_le_bytes(b[i + 8..i + 16].try_into().unwrap()) ^ NL;
        let m1 = w1.wrapping_sub(LO) & !w1 & HI;
        if m1 != 0 { return Some(i + 8 + (m1.trailing_zeros() as usize >> 3)); }
        i += 16;
    }
    while i < b.len() {
        if b[i] == b'\n' { return Some(i); }
        i += 1;
    }
    None
}

struct RawLines<'a> {
    text: &'a str,
    pos: usize,
    done: bool,
    peek: Option<&'a str>,
}
impl<'a> RawLines<'a> {
    fn new(text: &'a str) -> Self { Self { text, pos: 0, done: false, peek: None } }
    #[inline]
    fn pull(&mut self) -> Option<&'a str> {
        const CR: u8 = 13;
        if self.done { return None; }
        let b = &self.text.as_bytes()[self.pos..];
        match find_nl(b) {
            Some(k) => {
                let end = if k > 0 && b[k - 1] == CR { self.pos + k - 1 } else { self.pos + k };
                let line = &self.text[self.pos..end];
                self.pos += k + 1;
                Some(line)
            }
            None => {
                self.done = true;
                let end = if !b.is_empty() && b[b.len() - 1] == CR { self.text.len() - 1 } else { self.text.len() };
                let rem = &self.text[self.pos..end];
                self.pos = self.text.len();
                Some(rem)
            }
        }
    }
    #[inline]
    fn next_raw(&mut self) -> Option<&'a str> { self.peek.take().or_else(|| self.pull()) }
    #[inline]
    fn skip_continuations(&mut self) {
        while let Some(nl) = self.pull() {
            if !matches!(nl.as_bytes().first(), Some(b' ' | b'\t')) { self.peek = Some(nl); break; }
        }
    }
    #[inline]
    fn unfold_rest<'b>(&mut self, first: &'a str, scratch: &'b mut String) -> &'b str where 'a: 'b {
        let Some(nl) = self.pull() else { return first; };
        if !matches!(nl.as_bytes().first(), Some(b' ' | b'\t')) {
            self.peek = Some(nl);
            return first;
        }
        scratch.clear();
        scratch.push_str(first);
        scratch.push_str(&nl[1..]);
        while let Some(cont) = self.pull() {
            if matches!(cont.as_bytes().first(), Some(b' ' | b'\t')) { scratch.push_str(&cont[1..]); }
            else { self.peek = Some(cont); break; }
        }
        scratch.as_str()
    }
}

#[inline]
fn skip_params_to_colon(l: &str, mut i: usize) -> Option<usize> {
    let b = l.as_bytes();
    while i < b.len() && b[i] == b';' {
        i += 1;
        while i < b.len() && b[i] != b'=' && b[i] != b';' && b[i] != b':' { i += 1; }
        if i < b.len() && b[i] == b'=' {
            i += 1;
            loop {
                if i < b.len() && b[i] == b'"' {
                    let s = i + 1;
                    let e = b[s..].iter().position(|&c| c == b'"').map(|k| s + k).unwrap_or(b.len());
                    i = (e + 1).min(b.len());
                } else {
                    while i < b.len() && b[i] != b';' && b[i] != b':' && b[i] != b',' { i += 1; }
                }
                if i < b.len() && b[i] == b',' { i += 1; continue; }
                break;
            }
        }
    }
    (i < b.len() && b[i] == b':').then_some(i)
}

fn parse_kept_prop(name: &'static str, l: &str, mut i: usize) -> Option<Prop> {
    let b = l.as_bytes();
    if b[i] == b':' {
        return Some(Prop { name, params: Vec::new(), value: l[i + 1..].to_string() });
    }
    let mut params = Vec::with_capacity(2);
    while i < b.len() && b[i] == b';' {
        i += 1;
        let ks = i;
        while i < b.len() && b[i] != b'=' && b[i] != b';' && b[i] != b':' { i += 1; }
        let key = param_key(&l[ks..i]);
        let mut val = String::new();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            let mut first = true;
            loop {
                if i < b.len() && b[i] == b'"' {
                    let s = i + 1;
                    let e = b[s..].iter().position(|&c| c == b'"').map(|k| s + k).unwrap_or(b.len());
                    if !first { val.push(','); }
                    val.push_str(&l[s..e]);
                    i = (e + 1).min(b.len());
                } else {
                    let s = i;
                    while i < b.len() && b[i] != b';' && b[i] != b':' && b[i] != b',' { i += 1; }
                    if !first { val.push(','); }
                    val.push_str(&l[s..i]);
                }
                first = false;
                if i < b.len() && b[i] == b',' { i += 1; continue; }
                break;
            }
        }
        params.push((key, val));
    }
    if i >= b.len() || b[i] != b':' { return None; }
    Some(Prop { name, params, value: l[i + 1..].to_string() })
}

pub fn unescape(s: &str) -> String {
    if !s.as_bytes().contains(&b'\\') { return s.to_string(); }
    let mut o = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() { Some('n') | Some('N') => o.push('\n'), Some(x) => o.push(x), None => o.push('\\') }
        } else { o.push(c); }
    }
    o
}

/// split a TEXT list on unescaped commas
fn split_list(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut esc = false;
    for c in s.chars() {
        if esc { cur.push('\\'); cur.push(c); esc = false; continue; }
        if c == '\\' { esc = true; continue; }
        if c == ',' { out.push(unescape(&cur)); cur.clear(); continue; }
        cur.push(c);
    }
    if esc { cur.push('\\'); }
    out.push(unescape(&cur));
    out
}

#[derive(PartialEq, Eq)]
enum Comp { VCalendar, VEvent, VAlarm, VTimezone, Standard, Daylight, Other(String) }
impl Comp {
    #[inline]
    fn parse(raw: &str) -> Self {
        let b = raw.trim().as_bytes();
        match b.len() {
            6 if b.eq_ignore_ascii_case(b"VEVENT") => Self::VEvent,
            6 if b.eq_ignore_ascii_case(b"VALARM") => Self::VAlarm,
            8 if b.eq_ignore_ascii_case(b"STANDARD") => Self::Standard,
            8 if b.eq_ignore_ascii_case(b"DAYLIGHT") => Self::Daylight,
            9 if b.eq_ignore_ascii_case(b"VCALENDAR") => Self::VCalendar,
            9 if b.eq_ignore_ascii_case(b"VTIMEZONE") => Self::VTimezone,
            _ => Self::Other(raw.trim().to_ascii_uppercase()),
        }
    }
}

#[derive(Clone, Copy)]
enum LineKind { Skip, Begin, End, CalName(bool), Kept(&'static str) }

#[inline]
fn classify_name(raw_name: &str, stack: &[Comp], has_cal_name: bool) -> LineKind {
    let n = raw_name.trim().as_bytes();
    if n.len() == 5 && n.eq_ignore_ascii_case(b"BEGIN") { return LineKind::Begin; }
    if n.len() == 3 && n.eq_ignore_ascii_case(b"END") { return LineKind::End; }
    match stack.last() {
        Some(Comp::VEvent) => kept_prop(n).map_or(LineKind::Skip, LineKind::Kept),
        Some(Comp::VCalendar) if stack.len() == 1 => {
            if n.len() == 12 && n.eq_ignore_ascii_case(b"X-WR-CALNAME") { LineKind::CalName(true) }
            else if !has_cal_name && n.len() == 4 && n.eq_ignore_ascii_case(b"NAME") { LineKind::CalName(false) }
            else { LineKind::Skip }
        }
        _ => LineKind::Skip,
    }
}

pub fn parse(text: &str) -> Result<Feed, String> {
    let _ = KEPT;
    if !contains_begin_vcalendar(text.as_bytes()) { return Err("not-calendar".into()); }
    let mut feed = Feed::default();
    let mut stack: Vec<Comp> = Vec::with_capacity(4);
    let mut cur: Option<(VEvent, usize)> = None;
    let mut lines = RawLines::new(text);
    let mut scratch = String::new();
    while let Some(first) = lines.next_raw() {
        let (l, k, kind) = match first.as_bytes().iter().position(|&c| c == b';' || c == b':') {
            Some(0) => { lines.skip_continuations(); continue; }
            Some(k) => {
                let kind = classify_name(&first[..k], &stack, feed.name.is_some());
                if matches!(kind, LineKind::Skip) { lines.skip_continuations(); continue; }
                (lines.unfold_rest(first, &mut scratch), k, kind)
            }
            None => {
                let full = lines.unfold_rest(first, &mut scratch);
                let Some(k) = full.as_bytes().iter().position(|&c| c == b';' || c == b':') else { continue };
                if k == 0 { continue; }
                let kind = classify_name(&full[..k], &stack, feed.name.is_some());
                if matches!(kind, LineKind::Skip) { continue; }
                (full, k, kind)
            }
        };
        match kind {
            LineKind::Skip => {}
            LineKind::Begin => {
                let Some(colon) = skip_params_to_colon(l, k) else { continue };
                let c = Comp::parse(&l[colon + 1..]);
                if c == Comp::VEvent && stack.last() == Some(&Comp::VCalendar) { cur = Some((VEvent { props: Vec::with_capacity(10), extra_attendees: 0 }, 0)); }
                stack.push(c);
            }
            LineKind::End => {
                let Some(colon) = skip_params_to_colon(l, k) else { continue };
                let c = Comp::parse(&l[colon + 1..]);
                if let Some(pos) = stack.iter().rposition(|s| *s == c) {
                    stack.truncate(pos);
                    if c == Comp::VEvent { if let Some((e, _)) = cur.take() { feed.events.push(e); } }
                }
            }
            LineKind::CalName(primary) => {
                let Some(colon) = skip_params_to_colon(l, k) else { continue };
                if primary || feed.name.is_none() { feed.name = Some(unescape(&l[colon + 1..])); }
            }
            LineKind::Kept(name) => {
                if let Some((e, att_n)) = cur.as_mut() {
                    if name == "ATTENDEE" && *att_n >= MAX_ATTENDEE_PROPS {
                        if skip_params_to_colon(l, k).is_some() { e.extra_attendees = e.extra_attendees.saturating_add(1); }
                        continue;
                    }
                    if e.props.len() >= MAX_PROPS {
                        if skip_params_to_colon(l, k).is_some() { feed.truncated = true; }
                        continue;
                    }
                    let Some(p) = parse_kept_prop(name, l, k) else { continue };
                    if name == "ATTENDEE" { *att_n += 1; }
                    e.props.push(p);
                }
            }
        }
    }
    if !stack.is_empty() && stack.first() == Some(&Comp::VCalendar) && feed.events.is_empty() && cur.is_some() {
        return Err("truncated".into());
    }
    Ok(feed)
}

/// v1.3 ExtractCalendarName: X-WR-CALNAME or NAME, trimmed, 60 chars max
pub fn calendar_name(f: &Feed) -> Option<String> {
    let n = f.name.as_deref()?.trim();
    if n.is_empty() { return None; }
    Some(if n.chars().count() > 60 { n.chars().take(60).collect::<String>().trim().to_string() } else { n.to_string() })
}

// ---------------------------------------------------------------------------------------------
// date-times

#[derive(Clone, Debug, PartialEq)]
pub enum Dt { Date(NaiveDate), Utc(NaiveDateTime), Wall(NaiveDateTime, Option<String>) }

fn parse_date(s: &str) -> Option<NaiveDate> { NaiveDate::parse_from_str(s.get(..8)?, "%Y%m%d").ok() }
/// A TZID longer than this names no zone (IANA and Windows names are far shorter): it reads as
/// local time, like any unknown TZID, and is not copied into every date of a series
const MAX_TZID: usize = 128;
fn parse_dt_str(v: &str, tz: Option<&str>, date_only: bool) -> Option<Dt> { #[cfg(test)] work::add(|w| w.dates += 1);
    let v = v.trim();
    let tz = tz.filter(|t| t.len() <= MAX_TZID);
    if date_only || (v.len() == 8 && !v.contains('T')) { return parse_date(v).map(Dt::Date); }
    let (body, z) = match v.strip_suffix('Z').or_else(|| v.strip_suffix('z')) { Some(b) => (b, true), None => (v, false) };
    let n = NaiveDateTime::parse_from_str(body.get(..15)?, "%Y%m%dT%H%M%S").ok()?;
    Some(if z { Dt::Utc(n) } else if let Some(t) = tz.filter(|t| crate::tz::is_utc(t)) { let _ = t; Dt::Utc(n) } else { Dt::Wall(n, tz.map(String::from)) })
}
fn prop_dt(p: &Prop) -> Option<Dt> {
    parse_dt_str(&p.value, p.param("TZID"), p.param("VALUE").map(|v| v.eq_ignore_ascii_case("DATE")).unwrap_or(false))
}
/// EXDATE / RDATE: comma lists, possibly several lines; read lazily, so the per-event cap
/// stops a 10 MB list after its first values
fn prop_dts(p: &Prop) -> impl Iterator<Item = Dt> + '_ {
    let date_only = p.param("VALUE").map(|v| v.eq_ignore_ascii_case("DATE")).unwrap_or(false);
    let period = p.param("VALUE").map(|v| v.eq_ignore_ascii_case("PERIOD")).unwrap_or(false);
    p.value.split(',').filter_map(move |x| { let x = if period { x.split('/').next().unwrap_or(x) } else { x }; parse_dt_str(x, p.param("TZID"), date_only) })
}

impl Dt {
    pub fn is_date(&self) -> bool { matches!(self, Dt::Date(_)) }
    /// wall clock in the event's zone (dates at midnight)
    fn wall(&self) -> NaiveDateTime { match self { Dt::Date(d) => d.and_time(NaiveTime::MIN), Dt::Utc(n) | Dt::Wall(n, _) => *n } }
    fn zone(&self) -> Zone { match self { Dt::Date(_) => Zone::Local, Dt::Utc(_) => Zone::Utc, Dt::Wall(_, None) => Zone::Local, Dt::Wall(_, Some(t)) => Zone::Tz(t.clone()) } }
    pub fn ts(&self) -> i64 { self.zone().ts(self.wall()) }
}

#[derive(Clone, Debug, PartialEq)]
enum Zone { Utc, Local, Tz(String) }
impl Zone {
    fn ts(&self, w: NaiveDateTime) -> i64 { #[cfg(test)] work::add(|k| k.conversions += 1);
        match self { Zone::Utc => w.and_utc().timestamp(), Zone::Local => crate::tz::local_to_utc(w), Zone::Tz(t) => crate::tz::to_utc(Some(t), w) }
    }
}

/// Longest event read (2.0.12 review): a longer DURATION is cut to a hundred years, never dropped
/// (a dropped or shrunk event would leave the rest of the window reading as free time)
const MAX_DURATION_S: i64 = 36_500 * 86_400;

/// ISO 8601 duration (P1D, PT1H30M, -P2W) in seconds, at most a hundred years either way
fn parse_duration(s: &str) -> Option<i64> {
    let s = s.trim();
    let (neg, s) = match s.strip_prefix('-') { Some(r) => (true, r), None => (false, s.strip_prefix('+').unwrap_or(s)) };
    let s = s.strip_prefix('P')?;
    let mut total = 0i64;
    // saturating: a number past i64 (P99999999999999999999W) is a very long event, not an error
    let mut num: Option<i64> = None;
    let mut in_time = false;
    for c in s.chars() {
        match c {
            'T' => in_time = true,
            '0'..='9' => num = Some(num.unwrap_or(0).saturating_mul(10).saturating_add(i64::from(c as u8 - b'0'))),
            _ => {
                let n = num.take()?;
                total = total.saturating_add(n.saturating_mul(match (c, in_time) { ('W', _) => 7 * 86400, ('D', _) => 86400, ('H', true) => 3600, ('M', true) => 60, ('S', true) => 1, _ => return None }));
            }
        }
    }
    let total = total.min(MAX_DURATION_S);
    Some(if neg { -total } else { total })
}

// ---------------------------------------------------------------------------------------------
// RRULE

#[derive(Clone, Copy, PartialEq, Debug, PartialOrd)]
enum Freq { Secondly, Minutely, Hourly, Daily, Weekly, Monthly, Yearly }

#[derive(Clone, Debug)]
struct Rule {
    freq: Freq, interval: i64, count: Option<usize>, until: Option<Dt>,
    bysecond: Vec<u32>, byminute: Vec<u32>, byhour: Vec<u32>, byday: Vec<(i32, Weekday)>, bymonthday: Vec<i32>,
    byyearday: Vec<i32>, byweekno: Vec<i32>, bymonth: Vec<u32>, bysetpos: Vec<i32>, wkst: Weekday,
}

/// Longest RRULE step read, in days (2.0.12 review): a larger INTERVAL has the same meetings
/// (DTSTART only) and overflowed the date of the next period
const MAX_STEP_DAYS: i64 = 36_500;

fn weekday(s: &str) -> Option<Weekday> {
    Some(match s.to_ascii_uppercase().as_str() { "MO" => Weekday::Mon, "TU" => Weekday::Tue, "WE" => Weekday::Wed, "TH" => Weekday::Thu, "FR" => Weekday::Fri, "SA" => Weekday::Sat, "SU" => Weekday::Sun, _ => return None })
}

fn parse_rule(v: &str, dtstart: &Dt) -> Option<Rule> {
    let mut r = Rule { freq: Freq::Daily, interval: 1, count: None, until: None, bysecond: vec![], byminute: vec![], byhour: vec![], byday: vec![], bymonthday: vec![],
        byyearday: vec![], byweekno: vec![], bymonth: vec![], bysetpos: vec![], wkst: Weekday::Mon };
    let mut has_freq = false;
    let ints = |x: &str| -> Vec<i32> { x.split(',').filter_map(|n| n.trim().parse().ok()).collect() };
    for part in v.split(';') {
        let (k, val) = part.split_once('=')?;
        match k.trim().to_ascii_uppercase().as_str() {
            "FREQ" => { has_freq = true; r.freq = match val.trim().to_ascii_uppercase().as_str() { "SECONDLY" => Freq::Secondly, "MINUTELY" => Freq::Minutely, "HOURLY" => Freq::Hourly, "DAILY" => Freq::Daily, "WEEKLY" => Freq::Weekly, "MONTHLY" => Freq::Monthly, "YEARLY" => Freq::Yearly, _ => return None }; }
            // 2.0.12 review: at most a hundred years of days between two periods; a larger step
            // has the same meetings (DTSTART only) and overflowed the date of the next period
            "INTERVAL" => r.interval = val.trim().parse::<i64>().ok().filter(|n| *n > 0).unwrap_or(1),
            "COUNT" => r.count = val.trim().parse().ok(),
            "UNTIL" => {
                let tz = match dtstart { Dt::Wall(_, t) => t.clone(), _ => None };
                r.until = parse_dt_str(val, tz.as_deref(), false);
            }
            "BYSECOND" => r.bysecond = ints(val).into_iter().filter(|x| (0..=60).contains(x)).map(|x| x as u32).collect(),
            "BYMINUTE" => r.byminute = ints(val).into_iter().filter(|x| (0..60).contains(x)).map(|x| x as u32).collect(),
            "BYHOUR" => r.byhour = ints(val).into_iter().filter(|x| (0..24).contains(x)).map(|x| x as u32).collect(),
            "BYMONTHDAY" => r.bymonthday = ints(val).into_iter().filter(|x| *x != 0 && x.abs() <= 31).collect(),
            "BYYEARDAY" => r.byyearday = ints(val).into_iter().filter(|x| *x != 0 && x.abs() <= 366).collect(),
            "BYWEEKNO" => r.byweekno = ints(val).into_iter().filter(|x| *x != 0 && x.abs() <= 53).collect(),
            "BYMONTH" => r.bymonth = ints(val).into_iter().filter(|x| (1..=12).contains(x)).map(|x| x as u32).collect(),
            "BYSETPOS" => r.bysetpos = ints(val).into_iter().filter(|x| *x != 0).collect(),
            "WKST" => r.wkst = weekday(val.trim()).unwrap_or(Weekday::Mon),
            "BYDAY" => {
                for d in val.split(',') {
                    let d = d.trim();
                    // the weekday is the last two bytes: a non-ASCII value has no weekday (and no
                    // byte cut inside a character, 2.0.12)
                    let Some((n, wd)) = d.len().checked_sub(2).filter(|k| d.is_char_boundary(*k)).map(|k| d.split_at(k)) else { continue };
                    if let Some(w) = weekday(wd) { r.byday.push((n.parse().unwrap_or(0), w)); }
                }
            }
            _ => {}
        }
    }
    if !has_freq { return None; }
    r.interval = r.interval.min(MAX_STEP_DAYS * match r.freq { Freq::Secondly => 86_400, Freq::Minutely => 1_440, Freq::Hourly => 24, _ => 1 });
    Some(r)
}

fn days_in_month(y: i32, m: u32) -> u32 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    (NaiveDate::from_ymd_opt(ny, nm, 1).unwrap() - NaiveDate::from_ymd_opt(y, m, 1).unwrap()).num_days() as u32
}
fn days_in_year(y: i32) -> i64 { if NaiveDate::from_ymd_opt(y, 2, 29).is_some() { 366 } else { 365 } }

fn week_start(d: NaiveDate, wkst: Weekday) -> NaiveDate {
    let off = (d.weekday().num_days_from_monday() as i64 - wkst.num_days_from_monday() as i64).rem_euclid(7);
    d - Duration::days(off)
}

/// week number of `d` in its RFC 5545 year (week 1 holds at least 4 days of the year, weeks start on wkst)
fn week_no(d: NaiveDate, wkst: Weekday) -> (i32, i32) {
    let first_week = |y: i32| { let j4 = NaiveDate::from_ymd_opt(y, 1, 4).unwrap(); week_start(j4, wkst) };
    let mut y = d.year();
    if d < first_week(y) { y -= 1; } else if d >= first_week(y + 1) { y += 1; }
    let n = ((d - first_week(y)).num_days() / 7 + 1) as i32;
    let total = ((first_week(y + 1) - first_week(y)).num_days() / 7) as i32;
    (n, total)
}

/// start of period `p` of an hourly, minutely or secondly rule (None past the calendar's end)
fn timed_at(r: &Rule, start: &NaiveDateTime, p: i64) -> Option<NaiveDateTime> {
    let step = match r.freq { Freq::Hourly => 3600, Freq::Minutely => 60, _ => 1 } * r.interval;
    Duration::try_seconds(step.saturating_mul(p)).and_then(|d| start.checked_add_signed(d))
}

/// candidate wall times of one period, sorted (RFC 5545 BYxxx expand/limit table)
fn period_set(r: &Rule, start: &NaiveDateTime, p: i64, cut: &mut bool) -> Vec<NaiveDateTime> {
    let d0 = start.date();
    let (days, timed_freq): (Vec<NaiveDate>, bool) = match r.freq {
        Freq::Yearly => {
            let y = d0.year() as i64 + p * r.interval;
            if !(1..=9999).contains(&y) { return vec![]; }
            let y = y as i32;
            let all: Vec<NaiveDate> = (0..days_in_year(y)).map(|k| NaiveDate::from_ymd_opt(y, 1, 1).unwrap() + Duration::days(k)).collect();
            (all, false)
        }
        Freq::Monthly => {
            let m0 = d0.year() as i64 * 12 + d0.month0() as i64 + p * r.interval;
            let (y, m) = (m0.div_euclid(12) as i32, m0.rem_euclid(12) as u32 + 1);
            if !(1..=9999).contains(&y) { return vec![]; }
            ((1..=days_in_month(y, m)).map(|d| NaiveDate::from_ymd_opt(y, m, d).unwrap()).collect(), false)
        }
        Freq::Weekly => { let ws = week_start(d0, r.wkst) + Duration::days(7 * p * r.interval); ((0..7).map(|k| ws + Duration::days(k)).collect(), false) }
        Freq::Daily => (vec![d0 + Duration::days(p * r.interval)], false),
        _ => (vec![], true),
    };
    if timed_freq {
        let Some(t) = timed_at(r, start, p) else { return vec![] };
        let ok = (r.bymonth.is_empty() || r.bymonth.contains(&t.month()))
            && (r.bymonthday.is_empty() || month_day_match(&r.bymonthday, t.date()))
            && (r.byday.is_empty() || r.byday.iter().any(|(_, w)| *w == t.weekday()))
            && (r.byhour.is_empty() || r.byhour.contains(&t.hour()))
            && (r.byminute.is_empty() || r.byminute.contains(&t.minute()));
        return if ok { vec![t] } else { vec![] };
    }
    // defaults (RFC 5545 / dateutil): the missing parts come from DTSTART
    let mut bymonthday = r.bymonthday.clone();
    let mut byday = r.byday.clone();
    let mut bymonth = r.bymonth.clone();
    let no_day_rule = r.byweekno.is_empty() && r.byyearday.is_empty() && r.bymonthday.is_empty() && r.byday.is_empty();
    if no_day_rule {
        match r.freq {
            Freq::Yearly => { if bymonth.is_empty() { bymonth = vec![d0.month()]; } bymonthday = vec![d0.day() as i32]; }
            Freq::Monthly => bymonthday = vec![d0.day() as i32],
            Freq::Weekly => byday = vec![(0, d0.weekday())],
            _ => {}
        }
    }
    let mut out_days: Vec<NaiveDate> = vec![];
    for d in days {
        if !bymonth.is_empty() && !bymonth.contains(&d.month()) { continue; }
        if !r.byweekno.is_empty() && r.freq == Freq::Yearly {
            let (n, total) = week_no(d, r.wkst);
            if !r.byweekno.iter().any(|&w| w == n || (w < 0 && total + 1 + w == n)) { continue; }
        }
        if !r.byyearday.is_empty() {
            let yd = d.ordinal() as i32;
            let len = days_in_year(d.year()) as i32;
            if !r.byyearday.iter().any(|&k| k == yd || (k < 0 && len + 1 + k == yd)) { continue; }
        }
        if !bymonthday.is_empty() && !month_day_match(&bymonthday, d) { continue; }
        if !byday.is_empty() {
            let ok = byday.iter().any(|&(n, w)| {
                if d.weekday() != w { return false; }
                if n == 0 || matches!(r.freq, Freq::Weekly | Freq::Daily) { return true; }
                // ordinal within the month (MONTHLY, or YEARLY with BYMONTH) or within the year
                let in_month = r.freq == Freq::Monthly || !bymonth.is_empty();
                let (idx, total) = if in_month {
                    let first = (d.day() as i32 - 1) / 7 + 1;
                    let dim = days_in_month(d.year(), d.month()) as i32;
                    (first, (dim - (d.day() as i32)) / 7 + first)
                } else {
                    let yd = d.ordinal() as i32;
                    let first = (yd - 1) / 7 + 1;
                    let len = days_in_year(d.year()) as i32;
                    (first, (len - yd) / 7 + first)
                };
                if n > 0 { idx == n } else { total - idx + 1 == -n }
            });
            if !ok { continue; }
        }
        out_days.push(d);
    }
    let hours = if r.byhour.is_empty() { vec![start.hour()] } else { let mut v = r.byhour.clone(); v.sort(); v };
    let mins = if r.byminute.is_empty() { vec![start.minute()] } else { let mut v = r.byminute.clone(); v.sort(); v };
    let secs = if r.bysecond.is_empty() { vec![start.second()] } else { let mut v = r.bysecond.clone(); v.sort(); v };
    // a period never holds more than MAX_PERIOD_SET candidates (BYHOUR x BYMINUTE x BYSECOND over
    // a year is 31 million): a small hostile rule cannot stall the sync worker
    let mut set = vec![];
    'fill: for d in out_days { for &h in &hours { for &m in &mins { for &s in &secs {
        if set.len() >= MAX_PERIOD_SET { *cut = true; break 'fill; }
        if let Some(t) = NaiveTime::from_hms_opt(h, m, s.min(59)) { set.push(d.and_time(t)); }
    } } } }
    set.sort();
    if !r.bysetpos.is_empty() && !set.is_empty() {
        let n = set.len() as i32;
        let mut keep: Vec<NaiveDateTime> = r.bysetpos.iter().filter_map(|&k| { let i = if k > 0 { k - 1 } else { n + k }; if (0..n).contains(&i) { Some(set[i as usize]) } else { None } }).collect();
        keep.sort(); keep.dedup();
        set = keep;
    }
    set
}

fn month_day_match(md: &[i32], d: NaiveDate) -> bool {
    let dim = days_in_month(d.year(), d.month()) as i32;
    md.iter().any(|&k| k == d.day() as i32 || (k < 0 && dim + 1 + k == d.day() as i32))
}

/// first period index worth evaluating when there is no COUNT (trap a: never step from 1970)
fn skip_periods(r: &Rule, start: &NaiveDateTime, lo: &NaiveDateTime) -> i64 {
    if r.count.is_some() || lo <= start { return 0; }
    let days = (lo.date() - start.date()).num_days();
    let periods = match r.freq {
        Freq::Yearly => (lo.year() - start.year()) as i64,
        Freq::Monthly => (lo.year() as i64 * 12 + lo.month0() as i64) - (start.year() as i64 * 12 + start.month0() as i64),
        Freq::Weekly => days / 7,
        Freq::Daily => days,
        Freq::Hourly => (*lo - *start).num_hours(),
        Freq::Minutely => (*lo - *start).num_minutes(),
        Freq::Secondly => (*lo - *start).num_seconds(),
    };
    (periods / r.interval - 1).max(0)
}

/// Occurrence starts of a recurring VEVENT (wall times in its zone, DTSTART included like
/// Ical.Net), from `lo_wall` (approximate, a day of margin is enough) until `hi_ts`.
/// Work limits of a feed's expansion: candidates per period, periods per event, and candidate
/// times (not periods: a period can hold 4,096) per event and per feed (2.0.5). Real calendars
/// stay far below them (120 daily series of 4,200 occurrences each are 504,000 candidates); a
/// hostile feed of a few KB stops there instead of running for minutes. A cut is reported
/// (`cut`), so the feed shows as incomplete instead of as free time.
const MAX_PERIOD_SET: usize = 4096;
const MAX_PERIODS_PER_EVENT: i64 = 50_000;
const MAX_CANDIDATES_PER_EVENT: usize = 400_000;
pub const MAX_CANDIDATES_PER_FEED: usize = 2_000_000;
/// Occurrences of recurring events (RRULE and RDATE) in the days read that a feed may turn into
/// times, each a time zone conversion: 2,000 busy series of a 300 KB feed stop there (well under
/// 0.1 s) instead of 2 million conversions (10 s, 400 MB). About 430 daily series over the 46
/// days read. Past it, later series are skipped (a busy feed, like the 1,000 cap: known up to
/// the first start skipped) and plain meetings are still read.
const MAX_RECURRING_OCCS_PER_FEED: usize = 20_000;
/// RDATE and EXDATE values kept per event
const MAX_DATES_PER_EVENT: usize = 5000;
/// Time zone conversions a feed may spend on the starts of its series before EXDATE, overrides
/// and repeated dates remove some, and on the starts next to an UNTIL (about 3 us each): 440
/// daily series thinned to one meeting each use 21,000; a hostile feed of 300 KB stops there
/// instead of 1 million (5 s). Past it the feed is cut (reported, never free time)
const MAX_CONVERSIONS_PER_FEED: usize = 50_000;
/// Starts read of a series skipped past the budget, from the days read ahead: a daily series
/// reaches the window in 4. A busier one whose 4 starts all end before the window is known only
/// up to its first start
const SKIPPED_SERIES_STARTS: usize = 4;

/// `capped`: the last start kept when the series had more than `keep` starts from `lo_wall`
/// (a busy series, not a work limit: it is known up to there)
fn expand_rule(r: &Rule, start: &Dt, lo_wall: NaiveDateTime, hi_ts: i64, keep: usize, budget: &mut usize, conv: &mut usize, cut: &mut bool, capped: &mut Option<NaiveDateTime>) -> Vec<NaiveDateTime> {
    let zone = start.zone();
    let s0 = start.wall();
    let until_ts = r.until.as_ref().map(|u| match u { Dt::Date(d) => zone.ts(d.and_time(NaiveTime::MIN)), x => x.ts() }); // a date UNTIL ends at its midnight (Ical.Net)
    let until_wall = until_ts.and_then(|u| Utc.timestamp_opt(u, 0).single()).map(|t| t.naive_utc());
    let hi_wall = Utc.timestamp_opt(hi_ts, 0).single().map(|t| t.naive_utc()).unwrap_or(s0) + Duration::days(2);
    let mut out = vec![];
    let mut count = 0usize;
    let p0 = skip_periods(r, &s0, &lo_wall);
    let mut p = p0;
    let mut empty_run = 0;
    let mut spent = 0usize;
    'outer: loop {
        if p - p0 > MAX_PERIODS_PER_EVENT || *budget == 0 || spent >= MAX_CANDIDATES_PER_EVENT { *cut = true; break; }
        let set = period_set(r, &s0, p, cut);
        let n = set.len().max(1);
        *budget = budget.saturating_sub(n);
        spent += n; #[cfg(test)] work::add(|w| w.candidates += n);
        if set.is_empty() { empty_run += 1; if empty_run > 5000 { break; } } else { empty_run = 0; }
        for t in set {
            if t < s0 { continue; }
            if t > hi_wall { break 'outer; }
            // UNTIL is inclusive; wall vs UTC differ by < 2 days, so ICU is asked only near it,
            // each time from the feed's conversion budget
            if let (Some(uw), Some(u)) = (until_wall, until_ts) {
                if t > uw + Duration::days(2) { break 'outer; }
                if t >= uw - Duration::days(2) {
                    if *conv == 0 { *cut = true; break 'outer; }
                    *conv -= 1;
                    if zone.ts(t) > u { break 'outer; }
                }
            }
            count += 1;
            if let Some(c) = r.count { if count > c { break 'outer; } }
            // only the window (and its 2-day margin) is kept: a COUNT rule from long ago still
            // counts its early occurrences without storing them
            if t >= lo_wall {
                if out.len() >= keep { *capped = out.last().copied(); break 'outer; }
                out.push(t);
            }
        }
        // period beyond the horizon: stop
        let past = match r.freq {
            Freq::Daily => s0.date() + Duration::days(p * r.interval) > hi_wall.date() + Duration::days(1),
            Freq::Weekly => s0.date() + Duration::days(7 * p * r.interval) > hi_wall.date() + Duration::days(8),
            Freq::Monthly => s0.year() as i64 * 12 + s0.month0() as i64 + p * r.interval > hi_wall.year() as i64 * 12 + hi_wall.month0() as i64 + 1,
            Freq::Yearly => s0.year() as i64 + p * r.interval > hi_wall.year() as i64 + 1,
            // the next start is later still: an empty period (BYMONTH) never steps past the calendar
            _ => timed_at(r, &s0, p).is_none_or(|t| t > hi_wall),
        };
        if past { break; }
        p += 1;
    }
    // like Ical.Net 5 (v1.3): a DTSTART that the rule does not produce is not an occurrence
    out
}

// ---------------------------------------------------------------------------------------------
// expansion and mapping (v1.3 ExpandCalendarEvents / MapEvent)

struct Occ<'a> { src: &'a VEvent, start: Dt, dur_s: i64, all_day: bool }

fn event_duration(e: &VEvent, start: &Dt) -> i64 {
    if let Some(end) = e.get("DTEND").and_then(prop_dt) {
        return match (start, &end) {
            (Dt::Date(a), Dt::Date(b)) => (*b - *a).num_days() * 86400,
            (Dt::Date(a), x) => x.ts() - Dt::Date(*a).ts(),
            _ => end.ts() - start.ts(),
        };
    }
    if let Some(d) = e.get("DURATION").and_then(|p| parse_duration(&p.value)) { return d; }
    if start.is_date() { 86400 } else { 0 }
}

fn shift(start: &Dt, wall: NaiveDateTime) -> Dt {
    match start { Dt::Date(_) => Dt::Date(wall.date()), Dt::Utc(_) => Dt::Utc(wall), Dt::Wall(_, z) => Dt::Wall(wall, z.clone()) }
}

/// unix seconds of an occurrence start: dates at UTC midnight (v1.3 stores all-day that way)
fn occ_bounds(o: &Occ) -> (i64, i64) {
    if o.all_day {
        let d = match &o.start { Dt::Date(d) => *d, x => utc_at(x.ts()).date_naive() };
        let days = ((o.dur_s as f64 / 86400.0).round() as i64).clamp(1, MAX_DURATION_S / 86400);
        let e = d.checked_add_signed(Duration::days(days)).unwrap_or(NaiveDate::MAX);
        (d.and_time(NaiveTime::MIN).and_utc().timestamp(), e.and_time(NaiveTime::MIN).and_utc().timestamp())
    } else {
        // a DTEND a century away is read like a DURATION as long: busy to the window's end
        let s = o.start.ts();
        let mut e = s.saturating_add(o.dur_s.min(MAX_DURATION_S));
        if e <= s { e = s.saturating_add(30 * 60); }
        (s, e)
    }
}

/// v1.3 ExpandCalendarEvents: occurrences overlapping [start, end), 1000 max, mapped to events
#[cfg(any(feature = "proof", test))]
pub fn expand(feed: &Feed, cal_id: &str, preset: &str, start: i64, end: i64) -> Vec<Event> { expand_checked(feed, cal_id, preset, start, end).0 }

/// `expand`, whether a work limit cut the feed (its events are then incomplete: the caller
/// reports the feed, a cut must never read as free time) and, when the 1,000 cap was reached
/// (a busy calendar, not an error), the start of the first occurrence it dropped: the feed is
/// complete before that time only
pub fn expand_checked(feed: &Feed, cal_id: &str, preset: &str, start: i64, end: i64) -> (Vec<Event>, bool, Option<i64>) {
    expand_in(feed, cal_id, preset, start, end, &|d| crate::tz::local_to_utc(d.and_time(NaiveTime::MIN)))
}

/// `expand_checked` with the start of a local date given (tests run it in other zones)
fn expand_in(feed: &Feed, cal_id: &str, preset: &str, start: i64, end: i64, day_start: &dyn Fn(NaiveDate) -> i64) -> (Vec<Event>, bool, Option<i64>) {
    let mut cut = feed.truncated;
    // order of the 1,000 cap: an all-day event (stored at UTC midnight) counts from the start of
    // its local date, so where the cap stops is a local date west of UTC too
    let key = |a: i64, all_day: bool| if all_day { day_start(utc_at(a).date_naive()) } else { a };
    let lo_wall = utc_at(start).naive_utc() - Duration::days(2);
    let eval_end = end + 86400;
    // the days read (wall times, the margins of expand_rule): only starts there, or that last
    // into them, count in the budget
    let hi_wall = utc_at(eval_end).naive_utc() + Duration::days(2);
    let in_read = |d: &Dt, dur: i64| {
        let w = d.wall();
        w <= hi_wall && Duration::try_seconds(dur.max(0)).and_then(|x| w.checked_add_signed(x)).is_none_or(|e| e >= lo_wall)
    };
    // overrides (RECURRENCE-ID) replace the matching occurrence of their series
    let mut overridden: HashMap<String, HashSet<i64>> = HashMap::new();
    for e in &feed.events {
        if let (Some(uid), Some(rid)) = (e.text("UID"), e.get("RECURRENCE-ID").and_then(prop_dt)) {
            overridden.entry(uid.trim().to_string()).or_default().insert(rid_key(&rid));
        }
    }
    // occurrences in the window, kept with their bounds
    let mut bounded: Vec<(i64, i64, i64, Occ)> = vec![];
    let mut budget = MAX_CANDIDATES_PER_FEED;
    let mut conversions = MAX_CONVERSIONS_PER_FEED;
    let mut recurring_occs = 0usize;
    // the recurring budget was reached: later series only give their first start
    let mut over = false;
    let mut known_until: Option<i64> = None;
    for e in &feed.events {
        let Some(st) = e.get("DTSTART").and_then(prop_dt) else { continue };
        let dur = event_duration(e, &st);
        let all_day = st.is_date();
        let is_override = e.get("RECURRENCE-ID").is_some();
        let rrule = if is_override { None } else { e.get("RRULE").and_then(|p| parse_rule(&p.value, &st)) };
        let recurring = rrule.is_some() || (!is_override && e.get("RDATE").is_some());
        let mut series_cap = None;
        // a series skipped past the budget has more starts than those read
        let mut skipped_more = None;
        let mut starts: Vec<Dt> = match &rrule {
            Some(r) if over => expand_rule(r, &st, lo_wall, eval_end, SKIPPED_SERIES_STARTS, &mut budget, &mut conversions, &mut cut, &mut skipped_more).into_iter().map(|w| shift(&st, w)).collect(),
            Some(r) => expand_rule(r, &st, lo_wall, eval_end, MAX_OCCURRENCES, &mut budget, &mut conversions, &mut cut, &mut series_cap).into_iter().map(|w| shift(&st, w)).collect(),
            None if recurring && !in_read(&st, dur) => vec![],
            None => vec![st.clone()],
        };
        // a series cut by the occurrence cap: the feed is known up to its last start kept
        if let Some(w) = series_cap {
            let (t, _) = occ_bounds(&Occ { src: e, start: shift(&st, w), dur_s: dur, all_day });
            let t = key(t, all_day);
            known_until = Some(known_until.map_or(t, |k: i64| k.min(t)));
        }
        if !is_override {
            // a series skipped past the budget with dates of its own: they are not read (a list
            // can hold thousands), so the feed vouches for none of the window
            if over && e.get("RDATE").is_some() {
                known_until = Some(known_until.map_or(start, |k: i64| k.min(start)));
                continue;
            }
            let mut rdates = 0usize;
            'rd: for p in e.all("RDATE") { for d in prop_dts(p) {
                if rdates >= MAX_DATES_PER_EVENT || budget == 0 { cut = true; break 'rd; }
                rdates += 1; budget -= 1;
                if in_read(&d, dur) { starts.push(d); }
            } }
            if recurring && over {
                // skipped whole: the feed is known up to its first start in the window; when the
                // starts read all end before it and the series goes on, up to its first start
                let t = first_start_key(&starts, e, dur, all_day, &key, start).or_else(|| skipped_more.and_then(|_| first_start_key(&starts, e, dur, all_day, &key, i64::MIN)));
                if let Some(t) = t { known_until = Some(known_until.map_or(t, |k: i64| k.min(t))); }
                continue;
            }
            // EXDATE, overrides and duplicates convert each start: charged to the feed budget first
            if recurring {
                if starts.len() > budget { budget = 0; cut = true; continue; }
                budget -= starts.len();
            }
            let mut ex: Vec<Dt> = e.all("EXDATE").flat_map(prop_dts).take(MAX_DATES_PER_EVENT + 1).collect();
            if ex.len() > MAX_DATES_PER_EVENT { ex.truncate(MAX_DATES_PER_EVENT); cut = true; }
            let ex_ts: HashSet<i64> = ex.iter().filter(|d| !d.is_date()).map(|d| d.ts()).collect();
            if !ex.is_empty() {
                let ex_dates: HashSet<NaiveDate> = ex.iter().filter_map(|d| if let Dt::Date(x) = d { Some(*x) } else { None }).collect();
                // an all-day start is excluded by a timed EXDATE on its UTC date (one set, not a scan per start);
                // a date EXDATE excludes a timed start without converting it (a series emptied that way is not
                // counted as meetings); a series matches its timed EXDATE values below
                let ex_ts_dates: HashSet<NaiveDate> = ex_ts.iter().filter_map(|t| Utc.timestamp_opt(*t, 0).single()).map(|t| t.date_naive()).collect();
                starts.retain(|s| match s { Dt::Date(d) => !ex_dates.contains(d) && !ex_ts_dates.contains(d), x => !ex_dates.contains(&x.wall().date()) && (recurring || ex_ts.is_empty() || !ex_ts.contains(&x.ts())) });
            }
            if recurring {
                // timed EXDATE, overrides and repeated dates: one time zone conversion per timed start,
                // from a feed budget of its own (the starts removed here are never counted as meetings)
                let conv = starts.iter().filter(|s| !s.is_date()).count();
                if conv > conversions { conversions = 0; cut = true; continue; }
                conversions -= conv;
                let ov = e.text("UID").and_then(|u| overridden.get(u.trim()));
                let mut seen = HashSet::new();
                starts.retain(|s| { let k = rid_key(s); !(!s.is_date() && ex_ts.contains(&k)) && ov.is_none_or(|o| !o.contains(&k)) && seen.insert(k) });
                // counted once excluded and repeated dates are gone: the meetings it shows
                if recurring_occs + starts.len() > MAX_RECURRING_OCCS_PER_FEED {
                    over = true;
                    // skipped whole: the feed is known up to its first start in the window
                    if let Some(t) = first_start_key(&starts, e, dur, all_day, &key, start) { known_until = Some(known_until.map_or(t, |k: i64| k.min(t))); }
                    continue;
                }
                recurring_occs += starts.len();
            }
        }
        let mut seen_start = HashSet::new();
        for s in starts {
            if !seen_start.insert(rid_key(&s)) { continue; }
            let o = Occ { src: e, start: s, dur_s: dur, all_day };
            let (a, b) = occ_bounds(&o);
            if b <= start || a >= end { continue; }
            bounded.push((key(a, all_day), a, b, o));
        }
    }
    bounded.sort_by_key(|x| (x.0, x.1, x.2));
    let mut out = vec![];
    let mut ids = HashSet::new();
    // each source VEVENT is mapped once (about 20 property scans and a DESCRIPTION search),
    // then copied per occurrence with its own id and times
    let mut mapped: HashMap<usize, Event> = HashMap::new();
    let mut capped_at = None;
    for (k, s, e, o) in bounded {
        if e <= start || s >= end { continue; }
        let summary_raw = o.src.text("SUMMARY");
        let uid = match o.src.text("UID").map(|u| u.trim().to_string()).filter(|u| !u.is_empty()) {
            // a UID can be 100 KB: the id and series id keep a hash of it instead
            Some(u) if u.len() > MAX_UID => crate::util::hash16(&u),
            Some(u) => u,
            None => crate::util::hash16(&format!("{}|{}", summary_raw.clone().unwrap_or_default(), utc_at(s).format("%Y-%m-%dT%H:%M:%S.0000000+00:00"))),
        };
        let id = format!("{cal_id}::{uid}::{}", utc_at(s).format("%Y%m%dT%H%M%SZ"));
        if !ids.insert(id.clone()) { continue; }
        // counted after duplicates: a meeting sent twice is not a dropped one
        if out.len() >= MAX_OCCURRENCES { capped_at = Some(k); break; }
        let tpl = mapped.entry(o.src as *const VEvent as usize).or_insert_with(|| map_event(o.src, String::new(), cal_id, "", preset, 0, 0, o.all_day));
        let mut ev = tpl.clone();
        ev.id = id;
        if ev.series_master_id.is_some() { ev.series_master_id = Some(uid); }
        ev.start_utc = iso(s);
        ev.end_utc = iso(e);
        ev.is_all_day = o.all_day;
        ev.finalize();
        out.push(ev);
    }
    let capped_at = match (capped_at, known_until) { (Some(a), Some(b)) => Some(a.min(b)), (a, b) => a.or(b) };
    (out, cut, capped_at)
}

/// Where a skipped series starts (the key of the 1,000 cap) among its occurrences that end after
/// `from` (the window start: one in the days read ahead that ends before it leaves no meeting
/// out), None when there is none. Exact when every start shares a zone (a real series), converted
/// in wall order from the first one that ends after `from` to 3 hours later (a clock change can
/// put a later wall time first); else the earliest wall time read 14 hours east (no zone is
/// further ahead), which is never later than the real start
fn first_start_key(starts: &[Dt], e: &VEvent, dur: i64, all_day: bool, key: &dyn Fn(i64, bool) -> i64, from: i64) -> Option<i64> {
    // no zone is more than 12 hours behind UTC: a start this early ends before `from` in any zone
    // (lengths as occ_bounds reads them: an all-day event lasts a day at least, rounded)
    let len = if all_day { dur.max(86400) + 43200 } else { dur.max(1800) };
    let from_wall = Utc.timestamp_opt(from, 0).single().map(|t| t.naive_utc() - Duration::hours(14));
    let mut c: Vec<&Dt> = starts.iter().filter(|s| from_wall.is_none_or(|f| Duration::try_seconds(len).and_then(|d| s.wall().checked_add_signed(d)).is_none_or(|end| end > f))).collect();
    c.sort_by_key(|s| s.wall());
    // a DATE and a floating time are both local, but only the time moves to its UTC date
    let (zone, date) = c.first().map(|s| (s.zone(), s.is_date()))?;
    if c.iter().all(|s| s.zone() == zone && s.is_date() == date) {
        let mut first: Option<(NaiveDateTime, i64)> = None;
        for s in c {
            if first.is_some_and(|(w, _)| s.wall() > w + Duration::hours(3)) { break; }
            let (t, b) = occ_bounds(&Occ { src: e, start: s.clone(), dur_s: dur, all_day });
            if b > from { first = Some(first.map_or((s.wall(), t), |(w, k)| (w, k.min(t)))); }
        }
        first.map(|(_, t)| key(t, all_day))
    } else if all_day {
        // shown on the UTC date of its start: the start of that date, as a local date
        let t = c[0].wall().and_utc().timestamp() - 14 * 3600;
        Some(key(t.div_euclid(86400) * 86400, true))
    } else {
        Some(c[0].wall().and_utc().timestamp() - 14 * 3600)
    }
}

/// UIDs longer than this are kept as a hash (id and series id)
const MAX_UID: usize = 255;

fn rid_key(d: &Dt) -> i64 { match d { Dt::Date(x) => x.and_time(NaiveTime::MIN).and_utc().timestamp(), x => x.ts() } }

fn strip_mailto(v: &str) -> String {
    let t = v.trim();
    match t.get(..7) { Some(p) if p.eq_ignore_ascii_case("mailto:") => t[7..].trim().to_string(), _ => t.to_string() }
}

fn iso(ts: i64) -> String { utc_at(ts).format("%Y-%m-%dT%H:%M:%SZ").to_string() }

/// First and last second of the years 1 to 9999 (the cache's ISO strings, and what chrono formats)
const MIN_TS: i64 = -62_135_596_800;
const MAX_TS: i64 = 253_402_300_799;
/// A unix time as a UTC date and time, held to the years 1 to 9999 (2.0.12 review: a time past
/// them, from a century-long event or a date at the edge of the calendar, panicked every sync)
fn utc_at(ts: i64) -> chrono::DateTime<Utc> { Utc.timestamp_opt(ts.clamp(MIN_TS, MAX_TS), 0).single().unwrap_or_default() }

#[allow(clippy::too_many_arguments)]
fn map_event(src: &VEvent, id: String, cal_id: &str, uid: &str, preset: &str, s: i64, e: i64, all_day: bool) -> Event {
    let status = src.text("STATUS").unwrap_or_default();
    let recurring = src.get("RRULE").is_some() || src.get("RDATE").is_some() || src.get("RECURRENCE-ID").is_some();
    let show_as = match src.text("X-MICROSOFT-CDO-BUSYSTATUS").map(|x| x.trim().to_ascii_uppercase()).filter(|x| !x.is_empty()) {
        Some(b) => match b.as_str() { "FREE" => "free", "TENTATIVE" => "tentative", "OOF" => "oof", "WORKINGELSEWHERE" => "workingElsewhere", _ => "busy" },
        None if status.eq_ignore_ascii_case("TENTATIVE") => "tentative",
        None if src.text("TRANSP").map(|t| t.trim().eq_ignore_ascii_case("TRANSPARENT")).unwrap_or(false) => "free",
        None => "busy",
    };
    let org = src.get("ORGANIZER");
    let cap = crate::model::cap_person;
    let org_email = cap(org.map(|p| strip_mailto(&p.value)).unwrap_or_default());
    let mut org_name = cap(org.and_then(|p| p.param("CN")).map(|c| c.trim().to_string()).unwrap_or_default());
    if org_name.is_empty() && !org_email.is_empty() { org_name = org_email.clone(); }
    let mut attendees = vec![];
    let mut total = 0u32;
    for a in src.all("ATTENDEE") {
        let email = cap(strip_mailto(&a.value));
        let name = cap(a.param("CN").map(|c| c.trim().to_string()).unwrap_or_default());
        if name.is_empty() && email.is_empty() { continue; }
        total += 1;
        if attendees.len() >= MAX_ATTENDEES { continue; }
        let resp = match a.param("PARTSTAT").unwrap_or("").trim().to_ascii_uppercase().as_str() { "ACCEPTED" => "accepted", "TENTATIVE" => "tentativelyAccepted", "DECLINED" => "declined", "NEEDS-ACTION" => "notResponded", _ => "none" };
        let kind = if a.param("ROLE").map(|r| r.eq_ignore_ascii_case("OPT-PARTICIPANT")).unwrap_or(false) { "optional" } else { "required" };
        attendees.push(Attendee { name: Some(name), email: Some(email), response: Some(resp.into()), kind: Some(kind.into()) });
    }
    let mut cats: Vec<String> = vec![];
    for p in src.all("CATEGORIES") {
        for c in split_list(&p.value) {
            let c = c.trim().to_string();
            if !c.is_empty() && !cats.iter().any(|x| x.eq_ignore_ascii_case(&c)) { cats.push(c); }
        }
    }
    cats.truncate(crate::model::MAX_CATEGORIES);
    let location = crate::model::cap_text(src.text("LOCATION").map(|l| l.trim().to_string()).unwrap_or_default());
    let raw_url = src.get("URL").map(|p| p.value.trim().to_string()).filter(|u| u.len() <= crate::model::MAX_LINK);
    let join = extract_meeting_url(&[src.text("X-GOOGLE-CONFERENCE").as_deref(), src.text("X-MICROSOFT-SKYPETEAMSMEETINGURL").as_deref(), raw_url.as_deref(), Some(location.as_str()), src.text("DESCRIPTION").as_deref()]).filter(|u| u.len() <= crate::model::MAX_LINK);
    let title = crate::model::cap_text(src.text("SUMMARY").map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).unwrap_or_else(|| "(No title)".into()));
    let mut ev = Event {
        id, calendar_id: Some(cal_id.into()), series_master_id: if recurring { Some(uid.into()) } else { None }, title,
        start_utc: iso(s), end_utc: iso(e), is_all_day: all_day, is_cancelled: status.trim().eq_ignore_ascii_case("CANCELLED"), is_recurring: recurring,
        show_as: Some(show_as.into()), response_status: Some("none".into()), location: Some(location), organizer_name: Some(org_name), organizer_email: Some(org_email),
        attendees, categories: cats, color_preset: Some(preset.into()), teams_deep_link: join.as_deref().and_then(teams_deep_link), is_online_meeting: join.is_some(),
        join_url: join, web_link: raw_url.as_deref().and_then(sanitize_https_url), total_attendee_count: Some(total.saturating_add(src.extra_attendees)), ..Default::default()
    };
    ev.finalize();
    ev
}

// ---------------------------------------------------------------------------------------------
// URLs: meeting links (v1.3 MeetingLinkResolver) and feed URLs (v1.3 NormalizeFeedUrl)

const ALLOWED_HOSTS: [&str; 10] = ["teams.microsoft.com", "teams.live.com", "outlook.office.com", "outlook.office365.com", "outlook.live.com", "outlook.cloud.microsoft", "m365.cloud.microsoft", "meet.google.com", "zoom.us", "webex.com"];
const HOST_SUFFIXES: [&str; 6] = [".zoom.us", ".webex.com", ".teams.microsoft.com", ".teams.microsoft.us", ".dod.teams.microsoft.us", ".gov.teams.microsoft.us"];

/// Minimal absolute-URI parse + .NET AbsoluteUri normalisation (lower-case scheme and host,
/// default port dropped, "/" path, non-ASCII and unsafe characters percent-encoded)
#[derive(Debug, Clone)]
pub struct Url { pub scheme: String, pub host: String, pub port: Option<u16>, pub path_query: String, pub userinfo: bool }
pub fn parse_url(raw: &str) -> Option<Url> {
    let raw = raw.trim();
    let (scheme, rest) = raw.split_once("://")?;
    if scheme.is_empty() || !scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) { return None; }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (auth, tail) = rest.split_at(end);
    let (userinfo, hostport) = match auth.rsplit_once('@') { Some((_, h)) => (true, h), None => (false, auth) };
    let (host, port) = if let Some(h) = hostport.strip_prefix('[') {
        let (h6, after) = h.split_once(']')?;
        (format!("[{}]", h6.to_ascii_lowercase()), after.strip_prefix(':').and_then(|p| p.parse().ok()))
    } else {
        match hostport.rsplit_once(':') { Some((h, p)) if !p.is_empty() => (h.to_ascii_lowercase(), Some(p.parse::<u16>().ok()?)), Some((h, _)) => (h.to_ascii_lowercase(), None), None => (hostport.to_ascii_lowercase(), None) }
    };
    if host.is_empty() || host.contains(char::is_whitespace) { return None; }
    let tail = tail.split('#').next().unwrap_or("");
    let mut pq = String::new();
    for c in tail.chars() {
        if c.is_ascii() && !matches!(c, ' ' | '"' | '<' | '>' | '\\' | '^' | '`' | '{' | '|' | '}') && !c.is_ascii_control() { pq.push(c); }
        else { let mut b = [0u8; 4]; for x in c.encode_utf8(&mut b).bytes() { pq.push_str(&format!("%{x:02X}")); } }
    }
    if !pq.starts_with('/') { pq = format!("/{pq}"); }
    Some(Url { scheme: scheme.to_ascii_lowercase(), host, port, path_query: pq, userinfo })
}
impl Url {
    pub fn absolute(&self) -> String {
        let port = match (self.scheme.as_str(), self.port) { ("https", Some(443)) | ("http", Some(80)) | (_, None) => String::new(), (_, Some(p)) => format!(":{p}") };
        format!("{}://{}{}{}", self.scheme, self.host, port, self.path_query)
    }
}

fn host_allowed(h: &str) -> bool { ALLOWED_HOSTS.iter().any(|x| h.eq_ignore_ascii_case(x)) || HOST_SUFFIXES.iter().any(|s| h.to_ascii_lowercase().ends_with(s)) }

pub fn sanitize_https_url(raw: &str) -> Option<String> {
    let u = parse_url(raw)?;
    if u.scheme != "https" || !host_allowed(&u.host) { return None; }
    Some(u.absolute())
}

/// The meeting link of an ICS event: the same rules as invitations (links.rs): meeting hosts
/// and paths only, SafeLinks unwrapped, the link after a "Join" label first; fields in order
/// (conference properties, URL, location, description). No non-meeting fallback (2.0.4).
pub fn extract_meeting_url(cands: &[Option<&str>]) -> Option<String> {
    cands.iter().flatten().find_map(|text| crate::links::find_join_link(text))
}

pub fn teams_deep_link(url: &str) -> Option<String> {
    let u = parse_url(&sanitize_https_url(url)?)?;
    if (u.host == "teams.microsoft.com" || u.host == "teams.live.com") && u.path_query.to_ascii_lowercase().starts_with("/l/meetup-join/") { Some(format!("msteams:{}", u.path_query)) } else { None }
}

/// The meeting's group chat in Teams, from its join link: /l/meetup-join/<thread id>/... ->
/// msteams:/l/chat/<thread id>/conversations (the Chat button next to Join, as in Outlook).
pub fn teams_chat_link(join: &str) -> Option<String> {
    let u = parse_url(&sanitize_https_url(join)?)?;
    if u.host != "teams.microsoft.com" && u.host != "teams.live.com" { return None; }
    let pre = "/l/meetup-join/".len();
    if !u.path_query.to_ascii_lowercase().starts_with("/l/meetup-join/") { return None; }
    let rest = &u.path_query[pre..];
    let id = rest.split(['/', '?']).next()?;
    // strict shape: 19:<id>@thread.<kind>, ':' and '@' raw or percent-encoded, nothing after
    let low = id.to_ascii_lowercase();
    let body = low.strip_prefix("19%3a").or_else(|| low.strip_prefix("19:"))?;
    let (name, kind) = body.split_once("%40thread.").or_else(|| body.split_once("@thread."))?;
    let ok_name = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c));
    if !ok_name || !matches!(kind, "v2" | "tacv2" | "skype") { return None; }
    // Learn "Deep link to Teams chat": /l/chat/<chatId>/conversations, chatId as 19:xxx@thread.v2
    let raw_name = &id[id.len() - body.len()..][..name.len()];
    Some(format!("msteams:/l/chat/19:{raw_name}@thread.{kind}/conversations"))
}

/// v1.3 NormalizeFeedUrl: webcal(s) -> https, https only, no credentials, no loopback /
/// private / link-local / unique-local host, 4096 chars max. None = refused.
pub fn normalize_feed_url(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() || t.len() > 4096 { return None; }
    let lower = t.to_ascii_lowercase();
    let t = if lower.starts_with("webcals://") { format!("https://{}", &t[10..]) } else if lower.starts_with("webcal://") { format!("https://{}", &t[9..]) } else { t.to_string() };
    let u = parse_url(&t)?;
    if u.scheme != "https" || u.userinfo || !host_ok(&u.host) || is_private_host(&u.host) { return None; }
    Some(u.absolute())
}

/// A host in one plain form only (2.0.5): ASCII letters, digits, '-', '_' and '.', or a bracketed
/// IPv6 literal without a zone. WinHTTP maps full-width letters and ideographic dots ("127。0。0。1")
/// to names the private-host checks never saw; an international name is pasted as xn--.
pub fn host_ok(h: &str) -> bool {
    if let Some(x) = h.strip_prefix('[') { return x.strip_suffix(']').map(|v| v.parse::<std::net::Ipv6Addr>().is_ok()).unwrap_or(false); }
    !h.is_empty() && h.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

pub fn is_private_host(h: &str) -> bool {
    // "localhost." and "127.0.0.1." are the same hosts as without the trailing dot
    let h = h.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    let h = h.strip_suffix('.').unwrap_or(&h).to_string();
    if h == "localhost" || h.ends_with(".localhost") || h.ends_with(".local") { return true; }
    if let Ok(ip6) = h.parse::<std::net::Ipv6Addr>() { return ip_is_private(std::net::IpAddr::V6(ip6)); }
    // every IPv4 form Windows accepts ("127.1", "0x7f000001", "0177.0.0.1", "2130706433")
    if let Some(v4) = lenient_ipv4(&h) { return v4_private(v4); }
    false
}

/// IPv4 address in the lenient inet_aton forms that WinHTTP and ping resolve: 1 to 4 parts,
/// each decimal, octal (leading 0) or hex (0x), the last part filling the remaining bytes
fn lenient_ipv4(h: &str) -> Option<std::net::Ipv4Addr> {
    let parts: Vec<&str> = h.split('.').collect();
    if parts.is_empty() || parts.len() > 4 { return None; }
    let mut nums = vec![];
    for p in &parts {
        let v = if let Some(x) = p.strip_prefix("0x") { if x.is_empty() { Some(0) } else { u64::from_str_radix(x, 16).ok() } }
            else if p.len() > 1 && p.starts_with('0') { u64::from_str_radix(&p[1..], 8).ok() }
            else if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) { p.parse::<u64>().ok() } else { None };
        nums.push(v?);
    }
    let n = nums.len();
    let (head, last) = nums.split_at(n - 1);
    if head.iter().any(|&x| x > 255) || last[0] >= 1u64 << (8 * (5 - n as u64)) { return None; }
    let mut v: u64 = 0;
    for (i, &x) in head.iter().enumerate() { v |= x << (8 * (3 - i)); }
    Some(std::net::Ipv4Addr::from((v | last[0]) as u32))
}

/// Loopback, private, link-local, unique-local, CGNAT, unspecified or multicast; IPv4 inside
/// IPv6 (mapped ::ffff:a.b.c.d, compatible ::a.b.c.d, NAT64 64:ff9b::/96) judged as IPv4
pub fn ip_is_private(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => v4_private(v4),
        std::net::IpAddr::V6(ip6) => {
            if ip6.is_loopback() || ip6.is_unspecified() { return true; }
            let s = ip6.segments();
            let embedded = std::net::Ipv4Addr::new((s[6] >> 8) as u8, s[6] as u8, (s[7] >> 8) as u8, s[7] as u8);
            if ip6.to_ipv4_mapped().is_some() || s[..6] == [0; 6] || (s[0] == 0x64 && s[1] == 0xff9b && s[2..6] == [0; 4]) { return v4_private(embedded); }
            (s[0] & 0xffc0) == 0xfe80 || (s[0] & 0xffc0) == 0xfec0 || (s[0] & 0xff00) == 0xff00 || (s[0] & 0xfe00) == 0xfc00
        }
    }
}
fn v4_private(ip: std::net::Ipv4Addr) -> bool {
    let b = ip.octets();
    b[0] == 10 || b[0] == 127 || b[0] == 0 || (b[0] == 169 && b[1] == 254) || (b[0] == 172 && (16..=31).contains(&b[1])) || (b[0] == 192 && b[1] == 168) || (b[0] == 100 && (64..=127).contains(&b[1])) || b[0] >= 224
}

/// v1.3 LocalCacheStore.GetHostHint: host only, for the feed list and errors
pub fn host_hint(url: &str) -> String { parse_url(url).map(|u| u.host).unwrap_or_default() }

/// v1.3 BuildFallbackName
pub fn fallback_name(host: &str) -> String {
    let h = host.to_ascii_lowercase();
    if h.contains("google") { "Google Calendar".into() } else if h.contains("icloud") { "iCloud Calendar".into() }
    else if h.contains("outlook") || h.contains("office365") { "Outlook ICS".into() } else if h.contains("proton") { "Proton Calendar".into() }
    else if h.is_empty() { "ICS Calendar".into() } else { host.to_string() }
}

#[cfg(test)]
mod tests;

/// What a feed costs, counted by `cargo test` only (no other build has it): dates read, time zone
/// conversions, rule candidates and properties scanned. The hostile-feed tests bound this work
/// instead of milliseconds, so a busy PC or x64 emulation never turns them red, while a change that
/// makes a feed read twice as much is red on every PC. FCR_WALL_CLOCK=1 (prove_all.sh --full, on
/// the shipped codegen) also checks the user-facing promise: no feed stalls the worker 10 s.
/// The counting calls sit at the end of existing lines, so no line of the shipped code moves
/// (panic locations, and with them the exe bytes, stay the same).
#[cfg(test)]
pub(crate) mod work {
    use std::cell::Cell;
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Work { pub dates: usize, pub conversions: usize, pub candidates: usize, pub props: usize }
    thread_local! { static W: Cell<Work> = Cell::new(Work::default()) }
    pub fn add(f: impl FnOnce(&mut Work)) { W.with(|c| { let mut w = c.get(); f(&mut w); c.set(w); }) }
    /// runs `f` and returns what it did with the work it cost on this thread (tests run one per thread)
    pub fn of<R>(f: impl FnOnce() -> R) -> (R, Work) {
        W.with(|c| c.set(Work::default()));
        let t0 = std::time::Instant::now();
        let r = f();
        let s = t0.elapsed().as_secs_f64();
        if std::env::var_os("FCR_WALL_CLOCK").is_some() { assert!(s < 10.0, "{s:.1} s: a feed must never stall the worker 10 s"); }
        (r, W.with(|c| c.get()))
    }
}
