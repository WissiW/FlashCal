//! Time zones for ICS feeds: TZID (IANA "Europe/Paris" or Windows "Romance Standard Time")
//! to UTC through the ICU that ships with Windows 10 1903+ (icu.dll), so no tz database is
//! embedded. Unknown or missing TZID = local time, like Ical.Net/NodaTime in v1.3.

use chrono::{Datelike, Local, NaiveDateTime, TimeZone, Timelike};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

type UErr = i32;
type FOpen = unsafe extern "C" fn(*const u16, i32, *const u8, i32, *mut UErr) -> *mut core::ffi::c_void;
type FClose = unsafe extern "C" fn(*mut core::ffi::c_void);
type FClear = unsafe extern "C" fn(*mut core::ffi::c_void);
type FSetDT = unsafe extern "C" fn(*mut core::ffi::c_void, i32, i32, i32, i32, i32, i32, *mut UErr);
type FGetMillis = unsafe extern "C" fn(*const core::ffi::c_void, *mut UErr) -> f64;
type FSetAttr = unsafe extern "C" fn(*mut core::ffi::c_void, i32, i32);
type FCanon = unsafe extern "C" fn(*const u16, i32, *mut u16, i32, *mut i8, *mut UErr) -> i32;
type FWin = unsafe extern "C" fn(*const u16, i32, *const u8, *mut u16, i32, *mut UErr) -> i32;

struct Icu { open: FOpen, close: FClose, clear: FClear, set_dt: FSetDT, millis: FGetMillis, set_attr: FSetAttr, canon: FCanon, win: FWin }
unsafe impl Send for Icu {}
unsafe impl Sync for Icu {}

fn icu() -> Option<&'static Icu> {
    static I: OnceLock<Option<Icu>> = OnceLock::new();
    I.get_or_init(|| unsafe {
        use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
        use windows::core::{PCSTR, w};
        let h = LoadLibraryW(w!("icu.dll")).ok()?;
        macro_rules! f { ($n:literal) => { std::mem::transmute(GetProcAddress(h, PCSTR(concat!($n, "\0").as_ptr()))?) } }
        Some(Icu { open: f!("ucal_open"), close: f!("ucal_close"), clear: f!("ucal_clear"), set_dt: f!("ucal_setDateTime"), millis: f!("ucal_getMillis"),
            set_attr: f!("ucal_setAttribute"), canon: f!("ucal_getCanonicalTimeZoneID"), win: f!("ucal_getTimeZoneIDForWindowsID") })
    }).as_ref()
}

fn w(s: &str) -> Vec<u16> { s.encode_utf16().collect() }

/// TZID as written in the feed -> ICU zone id, None = use local time
pub fn resolve(tzid: &str) -> Option<String> {
    static C: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();
    let c = C.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(v) = c.lock().unwrap().get(tzid) { return v.clone(); }
    let v = resolve_uncached(tzid);
    // TZIDs come from the feeds: the cache is bounded (a hostile feed can carry thousands)
    let mut m = c.lock().unwrap();
    if m.len() >= 256 { m.clear(); }
    if tzid.len() <= 128 { m.insert(tzid.to_string(), v.clone()); }
    v
}

fn canonical(id: &str) -> Option<String> {
    let icu = icu()?;
    let src = w(id);
    let mut out = [0u16; 128];
    let mut sys: i8 = 0;
    let mut st: UErr = 0;
    let n = unsafe { (icu.canon)(src.as_ptr(), src.len() as i32, out.as_mut_ptr(), out.len() as i32, &mut sys, &mut st) };
    if st > 0 || n <= 0 || sys == 0 { return None; }
    Some(String::from_utf16_lossy(&out[..n as usize]))
}

fn from_windows(id: &str) -> Option<String> {
    let icu = icu()?;
    let src = w(id);
    let mut out = [0u16; 128];
    let mut st: UErr = 0;
    let n = unsafe { (icu.win)(src.as_ptr(), src.len() as i32, std::ptr::null(), out.as_mut_ptr(), out.len() as i32, &mut st) };
    if st > 0 || n <= 0 { return None; }
    Some(String::from_utf16_lossy(&out[..n as usize]))
}

fn resolve_uncached(raw: &str) -> Option<String> {
    let id = raw.trim().trim_matches('"');
    if id.is_empty() { return None; }
    if let Some(c) = canonical(id) { return Some(c); }
    if let Some(c) = from_windows(id) { return Some(c); }
    // "/mozilla.org/20050126_1/America/New_York", "/Europe/London": keep the tz-like tail
    let parts: Vec<&str> = id.split('/').filter(|p| !p.is_empty()).collect();
    for k in (1..=parts.len().min(3)).rev() {
        let tail = parts[parts.len() - k..].join("/");
        if let Some(c) = canonical(&tail) { return Some(c); }
    }
    None
}

pub fn is_utc(tzid: &str) -> bool {
    matches!(tzid.trim().trim_matches('"').to_ascii_uppercase().as_str(), "UTC" | "Z" | "GMT" | "ETC/UTC" | "ETC/GMT" | "UNIVERSAL" | "ZULU" | "COORDINATED UNIVERSAL TIME")
}

/// Wall time in zone `tz` (None = local) -> unix seconds. Gaps shift forward, repeated hours
/// take the first (summer) one, like NodaTime's lenient resolver.
pub fn to_utc(tz: Option<&str>, dt: NaiveDateTime) -> i64 {
    match tz {
        None => local_to_utc(dt),
        Some(z) if is_utc(z) => dt.and_utc().timestamp(),
        Some(z) => match resolve(z) {
            Some(id) => icu_to_utc(&id, dt).unwrap_or_else(|| local_to_utc(dt)),
            None => local_to_utc(dt),
        },
    }
}

/// 2.0.16: wall time in a zone Exchange named -> unix seconds; None for a name ICU does not
/// know (the caller refuses to act, never guesses local time like the ICS path above)
pub fn zone_to_utc(z: &str, dt: NaiveDateTime) -> Option<i64> {
    if is_utc(z) { return Some(dt.and_utc().timestamp()); }
    icu_to_utc(&resolve(z)?, dt)
}

pub fn local_to_utc(dt: NaiveDateTime) -> i64 {
    match Local.from_local_datetime(&dt) {
        chrono::LocalResult::Single(t) => t.timestamp(),
        chrono::LocalResult::Ambiguous(a, b) => a.timestamp().min(b.timestamp()),
        chrono::LocalResult::None => Local.from_local_datetime(&(dt + chrono::Duration::hours(1))).earliest().map(|t| t.timestamp()).unwrap_or_else(|| dt.and_utc().timestamp()),
    }
}

fn icu_to_utc(zone: &str, dt: NaiveDateTime) -> Option<i64> {
    let icu = icu()?;
    let z = w(zone);
    let mut st: UErr = 0;
    unsafe {
        let cal = (icu.open)(z.as_ptr(), z.len() as i32, c"en_US".as_ptr() as *const u8, 1, &mut st);
        if st > 0 || cal.is_null() { return None; }
        (icu.set_attr)(cal, 3, 1); // UCAL_REPEATED_WALL_TIME = UCAL_WALLTIME_FIRST
        (icu.set_attr)(cal, 4, 0); // UCAL_SKIPPED_WALL_TIME = UCAL_WALLTIME_LAST (shift forward)
        (icu.clear)(cal);
        (icu.set_dt)(cal, dt.year(), dt.month0() as i32, dt.day() as i32, dt.hour() as i32, dt.minute() as i32, dt.second() as i32, &mut st);
        let ms = (icu.millis)(cal, &mut st);
        (icu.close)(cal);
        if st > 0 { return None; }
        Some((ms / 1000.0).floor() as i64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn dt(s: &str) -> NaiveDateTime { NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap() }

    #[test]
    fn iana_and_windows_ids() {
        assert!(icu().is_some(), "icu.dll present on Windows 10 1903+");
        // Paris winter +1, summer +2
        assert_eq!(to_utc(Some("Europe/Paris"), dt("2026-12-16 10:00")), dt("2026-12-16 09:00").and_utc().timestamp());
        assert_eq!(to_utc(Some("Europe/Paris"), dt("2026-07-01 10:00")), dt("2026-07-01 08:00").and_utc().timestamp());
        assert_eq!(to_utc(Some("Romance Standard Time"), dt("2026-12-16 10:00")), dt("2026-12-16 09:00").and_utc().timestamp());
        assert_eq!(to_utc(Some("Pacific Standard Time"), dt("2026-12-16 10:00")), dt("2026-12-16 18:00").and_utc().timestamp());
        assert_eq!(to_utc(Some("America/New_York"), dt("2026-07-01 10:00")), dt("2026-07-01 14:00").and_utc().timestamp());
        assert_eq!(to_utc(Some("/mozilla.org/20050126_1/America/New_York"), dt("2026-07-01 10:00")), dt("2026-07-01 14:00").and_utc().timestamp());
        assert_eq!(to_utc(Some("UTC"), dt("2026-07-01 10:00")), dt("2026-07-01 10:00").and_utc().timestamp());
        // spring-forward gap in London (01:30 does not exist on 29 Mar 2026): shifted forward
        assert_eq!(to_utc(Some("Europe/London"), dt("2026-03-29 01:30")), dt("2026-03-29 01:30").and_utc().timestamp());
        // unknown: local time
        assert_eq!(to_utc(Some("Not/AZone"), dt("2026-12-16 10:00")), local_to_utc(dt("2026-12-16 10:00")));
    }
}
