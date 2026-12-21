//! Cache and settings model. Same JSON schema as FlashCal v1.3 (camelCase), so the
//! v1.3 cache can be read as is (read-only) and our own cache stays compatible.

use chrono::{DateTime, Local, NaiveDate, TimeZone};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Deserialize, Serialize, Clone, Default, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct Attendee {
    pub name: Option<String>,
    pub email: Option<String>,
    pub response: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
}

#[derive(Deserialize, Serialize, Clone, Default, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct Event {
    pub id: String,
    pub calendar_id: Option<String>,
    pub series_master_id: Option<String>,
    pub title: String,
    pub start_utc: String,
    pub end_utc: String,
    pub is_all_day: bool,
    pub is_cancelled: bool,
    pub is_recurring: bool,
    pub show_as: Option<String>,
    pub response_status: Option<String>,
    pub location: Option<String>,
    pub organizer_name: Option<String>,
    pub organizer_email: Option<String>,
    pub attendees: Vec<Attendee>,
    pub categories: Vec<String>,
    pub color_preset: Option<String>,
    pub join_url: Option<String>,
    pub teams_deep_link: Option<String>,
    pub is_online_meeting: bool,
    pub web_link: Option<String>,
    pub total_attendee_count: Option<u32>,
    /// Outlook's lastModifiedDateTime (a changed invitation is read again for its link)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_modified: Option<String>,
    /// join_url was found in the location or the invitation text, not given by Outlook
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub join_found: bool,
    /// unix seconds, computed after load
    #[serde(skip)]
    pub s: i64,
    #[serde(skip)]
    pub e: i64,
    /// all-day: local date range [d0, d1)
    #[serde(skip)]
    pub d0: Option<NaiveDate>,
    #[serde(skip)]
    pub d1: Option<NaiveDate>,
}

impl Event {
    pub fn resp(&self) -> String { self.response_status.as_deref().unwrap_or("").to_ascii_lowercase() }
    pub fn show(&self) -> String { self.show_as.as_deref().unwrap_or("").to_ascii_lowercase() }
    pub fn is_declined(&self) -> bool { self.resp() == "declined" }
    pub fn start_local(&self) -> DateTime<Local> { Local.timestamp_opt(self.s, 0).single().unwrap_or_else(Local::now) }
    pub fn end_local(&self) -> DateTime<Local> { Local.timestamp_opt(self.e, 0).single().unwrap_or_else(Local::now) }

    pub fn finalize(&mut self) {
        let ps = DateTime::parse_from_rfc3339(&self.start_utc);
        let pe = DateTime::parse_from_rfc3339(&self.end_utc);
        self.s = ps.map(|d| d.timestamp()).unwrap_or(0);
        self.e = pe.map(|d| d.timestamp()).unwrap_or(self.s);
        if self.is_all_day {
            let key = |raw: &str, ts: i64| -> Option<NaiveDate> {
                if raw.ends_with("T00:00:00Z") || raw.contains("T00:00:00+00:00") {
                    NaiveDate::parse_from_str(&raw[..10], "%Y-%m-%d").ok()
                } else {
                    Local.timestamp_opt(ts, 0).single().map(|d| d.date_naive())
                }
            };
            self.d0 = key(&self.start_utc, self.s);
            self.d1 = key(&self.end_utc, self.e);
        }
    }
}

/// attendees stored per event (v1.3 WorkIqCliProvider / IcsCalendarProvider); the real number
/// is kept in total_attendee_count
pub const MAX_ATTENDEES: usize = 25;
/// title and location kept per event, categories per event (a feed can send megabytes)
pub const MAX_TEXT: usize = 512;
pub const MAX_CATEGORIES: usize = 16;
pub fn cap_text(mut s: String) -> String { if s.chars().count() > MAX_TEXT { s = s.chars().take(MAX_TEXT).collect(); } s }

#[derive(Deserialize, Serialize, Clone, Default, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct Calendar {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub can_edit: bool,
    pub color_token: Option<String>,
    pub provider_id: Option<String>,
}

#[derive(Deserialize, Serialize, Clone, Default, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct Cache {
    pub synced_at_utc: Option<String>,
    /// last 42-day sync (fast syncs only refresh 8 days); v1.3 caches lack it
    pub full_synced_at_utc: Option<String>,
    pub calendars: Vec<Calendar>,
    pub categories: Vec<serde_json::Value>,
    pub events: Vec<Event>,
    pub last_error: Option<String>,
    /// ICS feed id -> error code of its last refresh (its previous events are kept)
    pub feed_errors: std::collections::BTreeMap<String, String>,
    /// local dates [from, to) the Microsoft 365 data covers (2.0.4): free slots outside it are
    /// unknown, never free
    #[serde(skip_serializing_if = "Option::is_none")]
    pub covered: Option<(String, String)>,
}

/// An ICS subscription, same JSON shape as v1.3 IcsFeedConfig. The URL is only stored
/// DPAPI-protected (current Windows user); `url` is v1.3's legacy plain field, read once.
#[derive(Deserialize, Serialize, Clone, Default, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct IcsFeed {
    pub id: String,
    pub name: String,
    pub protected_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub color_preset: String,
    pub enabled: bool,
}

impl Cache {
    pub fn finalize(&mut self) {
        for e in &mut self.events {
            // caches written before 2.0.0 stored every attendee (up to 807): keep v1.3's 25
            if e.attendees.len() > MAX_ATTENDEES {
                let real = e.total_attendee_count.unwrap_or(0).max(e.attendees.len() as u32);
                e.attendees.truncate(MAX_ATTENDEES);
                e.attendees.shrink_to_fit();
                e.total_attendee_count = Some(real);
            }
            e.finalize();
        }
        // keep the cache order: v1.3 sorts are stable on it, so ties resolve the same way
    }
    /// when the last full (42-day) sync ran, as unix seconds. Never the fast sync's time: that
    /// fallback made a new install (and every v1.3 cache) look full-synced forever.
    pub fn last_full_ts(&self) -> Option<i64> {
        self.full_synced_at_utc.as_deref().and_then(|s| DateTime::parse_from_rfc3339(s).ok()).map(|d| d.timestamp())
    }
    /// Dates the data covers: the recorded window, else (caches before 2.0.4) the window of the
    /// last full sync (-7 .. +35 days) or of the last fast one (-1 .. +7)
    pub fn coverage(&self) -> Option<(NaiveDate, NaiveDate)> {
        let p = |x: &str| NaiveDate::parse_from_str(x, "%Y-%m-%d").ok();
        if let Some((a, b)) = self.covered.as_ref().and_then(|(a, b)| Some((p(a)?, p(b)?))) { return Some((a, b)); }
        let day = |s: &Option<String>| s.as_deref().and_then(|s| DateTime::parse_from_rfc3339(s).ok()).map(|d| d.with_timezone(&Local).date_naive());
        if let Some(d) = day(&self.full_synced_at_utc) { return Some((d - chrono::Duration::days(7), d + chrono::Duration::days(35))); }
        day(&self.synced_at_utc).map(|d| (d - chrono::Duration::days(1), d + chrono::Duration::days(7)))
    }
    pub fn synced_local(&self) -> Option<DateTime<Local>> {
        self.synced_at_utc.as_deref().and_then(|s| DateTime::parse_from_rfc3339(s).ok()).map(|d| d.with_timezone(&Local))
    }
}

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub theme: String,
    pub language: String,
    pub enabled_calendar_ids: Vec<String>,
    pub show_declined: bool,
    pub sync_interval_minutes: u32,
    /// v1.3 FullSyncIntervalMinutes: a 42-day sync when the last one is older (10..120)
    pub full_sync_interval_minutes: u32,
    pub is_pinned: bool,
    /// v1.3 DetachedLeft / DetachedTop: where the pinned window was dragged (physical px)
    /// where the flyout was last opened from an icon (screen px): Ctrl+Alt+C opens there too
    pub last_anchor: Option<(i32, i32)>,
    pub detached_left: Option<i32>,
    pub detached_top: Option<i32>,
    pub work_iq_path: Option<String>,
    pub window_width: Option<i32>,
    pub window_height: Option<i32>,
    pub workday_start_hour: u32,
    pub workday_end_hour: u32,
    pub min_free_slot_minutes: u32,
    /// Windows 11 backdrop (Acrylic) through the panel
    pub mica: bool,
    /// hardware Direct3D device instead of WARP ("gpu": true in settings.json)
    pub gpu: bool,
    /// global shortcut ("Ctrl+Alt+C"; imported from v1.3 hotkeyModifiers + hotkeyKey)
    pub rust_hotkey: String,
    pub reminder_lead_minutes: u32,
    pub auto_start: bool,
    /// ICS subscriptions (Google, iCloud, Outlook personal, Proton...)
    pub ics_feeds: Vec<IcsFeed>,
    /// atmospheric background image (%LocalAppData%\FlashCal-Rust\backdrop.png), toggled by the tiny cross
    pub backdrop: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: "system".into(),
            language: "en".into(),
            enabled_calendar_ids: vec![],
            show_declined: true,
            sync_interval_minutes: 3,
            full_sync_interval_minutes: 20,
            is_pinned: false,
            last_anchor: None,
            detached_left: None,
            detached_top: None,
            work_iq_path: None,
            window_width: Some(460),
            window_height: Some(760),
            workday_start_hour: 9,
            workday_end_hour: 18,
            min_free_slot_minutes: 30,
            mica: true,
            gpu: false,
            rust_hotkey: "Ctrl+Alt+C".into(),
            reminder_lead_minutes: 10,
            auto_start: true,
            backdrop: false,
            ics_feeds: vec![],
        }
    }
}

pub fn local_app_data() -> PathBuf {
    // unit tests never touch the real data folders
    if cfg!(test) { return std::env::temp_dir().join("flashcal-unit-tests"); }
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}
/// Our own data folder (never the v1.3 one)
pub fn own_dir() -> PathBuf { local_app_data().join("FlashCal-Rust") }
/// v1.3 data folder: read-only use
pub fn legacy_dir() -> PathBuf { local_app_data().join("FlashCal") }

fn read_json<T: for<'de> Deserialize<'de>>(p: &PathBuf) -> Option<T> {
    let bytes = std::fs::read(p).ok()?;
    let b = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) { &bytes[3..] } else { &bytes[..] };
    serde_json::from_slice(b).ok()
}

/// Events and calendars of ICS feeds that are no longer in the settings go (a feed deleted
/// while a sync was running must not come back with that sync's result); the colour of each
/// remaining feed follows its settings.
/// Window [from, to) recorded after a sync: a full sync's own window, a fast one joined to the
/// recorded window when they touch (else the fast window alone)
pub fn merge_coverage(prev: Option<(NaiveDate, NaiveDate)>, from: NaiveDate, to: NaiveDate, full: bool) -> (String, String) {
    let (a, b) = match prev { Some((pa, pb)) if !full && pa <= to && from <= pb => (pa.min(from), pb.max(to)), _ => (from, to) };
    (a.format("%Y-%m-%d").to_string(), b.format("%Y-%m-%d").to_string())
}

pub fn reconcile_feeds(c: &mut Cache, feeds: &[IcsFeed]) {
    let known = |id: &str| feeds.iter().any(|f| f.id == id);
    let is_ics = |id: &str| id.starts_with(crate::ics::ID_PREFIX);
    c.calendars.retain(|x| !is_ics(&x.id) || known(&x.id));
    c.events.retain(|e| { let id = e.calendar_id.as_deref().unwrap_or(""); !is_ics(id) || known(id) });
    c.feed_errors.retain(|id, _| known(id));
    for f in feeds.iter().filter(|f| !f.color_preset.is_empty()) {
        for x in c.calendars.iter_mut().filter(|x| x.id == f.id) { x.color_token = Some(f.color_preset.clone()); }
        for e in c.events.iter_mut().filter(|e| e.calendar_id.as_deref() == Some(f.id.as_str())) { e.color_preset = Some(f.color_preset.clone()); }
    }
}

/// Own cache first, then the v1.3 cache opened read-only.
pub fn load_cache() -> (Cache, &'static str) {
    let own = own_dir().join("cache.json");
    if let Some(c) = read_json::<Cache>(&own) {
        return (c, "FlashCal-Rust");
    }
    // an unreadable own cache is rebuilt by the next sync: the old 1.3 copy would show stale
    // data as current
    if own.exists() { log("[cache] own cache unreadable: starting empty"); return (Cache::default(), "FlashCal-Rust"); }
    if let Some(c) = read_json::<Cache>(&legacy_dir().join("cache.json")) {
        return (c, "FlashCal (lecture seule)");
    }
    (Cache::default(), "vide")
}

/// Own settings; on first run an import of the v1.3 settings (read-only): 2.0 is the upgrade
/// of 1.3, so everything carries over (theme, language, shortcut, reminders, calendars,
/// start with Windows, Work IQ path, ICS feeds re-protected for this app, window size).
pub fn load_settings() -> Settings { load_settings_from(&own_dir(), &legacy_dir()) }

pub fn load_settings_from(own: &std::path::Path, legacy: &std::path::Path) -> Settings {
    let path = own.join("settings.json");
    if let Ok(bytes) = std::fs::read(&path) {
        let b = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
        let (s, bad) = match serde_json::from_slice::<serde_json::Value>(b) {
            Ok(v) if v.is_object() => lenient_settings(&v),
            _ => (None, vec!["<file>".to_string()]),
        };
        if !bad.is_empty() {
            // never lost: the file is kept aside before anything overwrites it (field names
            // only in the log, never values: feed URLs and paths live there)
            let aside = own.join(format!("settings.json.bad-{}", chrono::Utc::now().format("%Y%m%dT%H%M%S%3f")));
            let kept = std::fs::copy(&path, &aside).is_ok();
            log(&format!("[settings] unreadable field(s) {} set to default; original kept: {kept}", bad.join(", ")));
        }
        if let Some(s) = s { return s; }
    }
    let s = match read_json::<serde_json::Value>(&legacy.join("settings.json")) {
        Some(v) => { let s = import_v13(&v); log(&format!("[import] settings from v1.3: {} calendar(s), {} ICS feed(s), shortcut {}", s.enabled_calendar_ids.len(), s.ics_feeds.len(), s.rust_hotkey)); s }
        None => Settings::default(),
    };
    let _ = save_settings_to(own, &s);
    s
}

/// One wrong-typed field keeps its default, the rest survive; in `icsFeeds` a bad entry is
/// dropped alone (the other feeds and their protected URLs stay). Returns the settings and the
/// names of the fields that could not be read.
fn lenient_settings(v: &serde_json::Value) -> (Option<Settings>, Vec<String>) {
    let (mut s, mut bad) = lenient::<Settings>(v, &["icsFeeds"]);
    let mut feeds = vec![];
    for (k, f) in v.get("icsFeeds").and_then(|a| a.as_array()).into_iter().flatten().enumerate() {
        match serde_json::from_value::<IcsFeed>(f.clone()) { Ok(x) => feeds.push(x), Err(_) => bad.push(format!("icsFeeds[{k}]")) }
    }
    if v.get("icsFeeds").map(|a| !a.is_array() && !a.is_null()).unwrap_or(false) { bad.push("icsFeeds".into()); }
    s.ics_feeds = feeds;
    (Some(s), bad)
}

/// Deserialise field by field over the defaults (`skip` fields are left to the caller)
fn lenient<T: Default + Serialize + for<'de> Deserialize<'de>>(v: &serde_json::Value, skip: &[&str]) -> (T, Vec<String>) {
    let mut base = serde_json::to_value(T::default()).unwrap_or_default();
    let mut bad = vec![];
    if let (Some(obj), Some(b)) = (v.as_object(), base.as_object_mut()) {
        for (k, val) in obj {
            if skip.contains(&k.as_str()) { continue; }
            let mut trial = serde_json::Value::Object(b.clone());
            trial[k] = val.clone();
            if serde_json::from_value::<T>(trial).is_ok() { b.insert(k.clone(), val.clone()); } else { bad.push(k.clone()); }
        }
    }
    (serde_json::from_value(base).unwrap_or_default(), bad)
}

/// v1.3 HotkeyModifiers (MOD_ALT 1, MOD_CONTROL 2, MOD_SHIFT 4, MOD_WIN 8) + WinForms Keys
/// name ("C", "D5", "F9") -> "Ctrl+Alt+C"
pub fn hotkey_from_v13(mods: u64, key: &str) -> Option<String> {
    let k = key.trim();
    let k = if k.len() == 2 && (k.starts_with('D') || k.starts_with('d')) && k.as_bytes()[1].is_ascii_digit() { &k[1..] } else { k };
    let ok = (k.len() == 1 && k.as_bytes()[0].is_ascii_alphanumeric()) || (k.len() >= 2 && (k.starts_with('F') || k.starts_with('f')) && k[1..].parse::<u32>().map(|n| (1..=24).contains(&n)).unwrap_or(false));
    if !ok || mods & 0xF == 0 { return None; }
    let mut parts: Vec<&str> = vec![];
    if mods & 2 != 0 { parts.push("Ctrl"); }
    if mods & 1 != 0 { parts.push("Alt"); }
    if mods & 4 != 0 { parts.push("Shift"); }
    if mods & 8 != 0 { parts.push("Win"); }
    Some(format!("{}+{}", parts.join("+"), k.to_ascii_uppercase()))
}

/// v1.3 settings.json -> 2.0 settings. Same camelCase names for most fields; the shortcut is
/// rebuilt from hotkeyModifiers + hotkeyKey and every ICS URL is decrypted with v1.3's DPAPI
/// entropy (or read from its legacy plain field) and protected again with ours.
pub fn import_v13(v: &serde_json::Value) -> Settings {
    let mut s: Settings = serde_json::from_value(v.clone()).unwrap_or_default();
    let mods = v.get("hotkeyModifiers").and_then(|x| x.as_u64()).unwrap_or(3);
    let key = v.get("hotkeyKey").and_then(|x| x.as_str()).unwrap_or("C");
    s.rust_hotkey = hotkey_from_v13(mods, key).unwrap_or_else(|| "Ctrl+Alt+C".into());
    // v1.3 defaults where its file leaves a field out
    if v.get("autoStart").is_none() { s.auto_start = true; }
    s.full_sync_interval_minutes = s.full_sync_interval_minutes.clamp(10, 120);
    s.ics_feeds = s.ics_feeds.into_iter().filter(|f| !f.id.trim().is_empty()).map(|mut f| {
        let plain = f.protected_url.as_deref().and_then(|p| crate::util::unprotect(p, crate::util::V13_ENTROPY)).or_else(|| f.url.clone().filter(|u| !u.trim().is_empty()));
        f.protected_url = plain.as_deref().and_then(crate::util::protect);
        f.url = None;
        if f.color_preset.is_empty() { f.color_preset = "preset4".into(); }
        f
    }).collect();
    s
}

/// self-tests flip every setting: they must never write the real settings file (the tray app
/// may be running and a restore at the end would undo its changes)
pub static NO_SAVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn save_settings(s: &Settings) -> std::io::Result<()> { save_settings_to(&own_dir(), s) }

pub fn save_settings_to(dir: &std::path::Path, s: &Settings) -> std::io::Result<()> {
    if NO_SAVE.load(std::sync::atomic::Ordering::SeqCst) { return Ok(()); }
    std::fs::create_dir_all(dir)?;
    write_atomic(&dir.join("settings.json"), &serde_json::to_vec_pretty(s).unwrap_or_default())
}

/// Write to a temp file of this writer only (process, thread, counter), then rename over the
/// target: two writers never share a temp file, and a reader never sees half a file
pub fn write_atomic(target: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let tid = format!("{:?}", std::thread::current().id()).chars().filter(|c| c.is_ascii_digit()).collect::<String>();
    let tmp = target.with_extension(format!("tmp-{}-{tid}-{n}", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    // MoveFileEx(REPLACE_EXISTING) can fail for a moment while another writer's rename lands
    let mut tries = 0;
    loop {
        match std::fs::rename(&tmp, target) {
            Ok(()) => return Ok(()),
            Err(e) if tries < 20 => { let _ = e; tries += 1; std::thread::sleep(std::time::Duration::from_millis(5)); }
            Err(e) => { let _ = std::fs::remove_file(&tmp); return Err(e); }
        }
    }
}

pub fn save_cache(c: &Cache) -> std::io::Result<()> { save_cache_to(&own_dir(), c) }

pub fn save_cache_to(dir: &std::path::Path, c: &Cache) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    write_atomic(&dir.join("cache.json"), &serde_json::to_vec(c).unwrap_or_default())
}

/// Diagnostic log, same rules as v1.3 DiagnosticLog: a 128 KB ring (the older half is dropped
/// when full), one line per entry, URLs reduced to scheme + host, 400 characters max. Callers
/// never pass titles, attendees or secrets.
pub fn log(line: &str) {
    let dir = own_dir();
    let _ = std::fs::create_dir_all(&dir);
    log_to(&dir.join("flashcal-rs.log"), line);
}

pub const LOG_MAX_BYTES: u64 = 128 * 1024;
static LOG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn log_to(path: &std::path::Path, line: &str) {
    use std::io::Write;
    let _g = LOG_LOCK.lock();
    let mut msg = scrub_urls(line).replace(['\r', '\n'], " ");
    if msg.chars().count() > 400 { msg = msg.chars().take(400).collect::<String>() + "..."; }
    if std::fs::metadata(path).map(|m| m.len() > LOG_MAX_BYTES).unwrap_or(false) {
        if let Ok(old) = std::fs::read(path) {
            let half = old.len() / 2;
            let cut = old[half..].iter().position(|&b| b == b'\n').map(|p| half + p + 1).unwrap_or(half);
            let _ = std::fs::write(path, &old[cut..]);
        }
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{}] {}", chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ"), msg);
    }
}

/// v1.3 ScrubSensitiveUrls: every http(s)/webcal(s) URL becomes "scheme://host/<redacted>"
pub fn scrub_urls(s: &str) -> String {
    let lower = s.to_ascii_lowercase();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let b = s.as_bytes();
    while i < s.len() {
        let rest = &lower[i..];
        let scheme = ["https://", "http://", "webcals://", "webcal://"].iter().find(|p| rest.starts_with(**p)).copied();
        let at_boundary = s.is_char_boundary(i);
        if let (Some(p), true) = (scheme, at_boundary) {
            let mut j = i + p.len();
            while j < s.len() && !matches!(b[j], b' ' | b'\t' | b'"' | b'\'' | b'<' | b'>' | b'\r' | b'\n') { j += 1; }
            let host_end = s[i + p.len()..j].find(['/', '?', '#']).map(|k| i + p.len() + k).unwrap_or(j);
            let host = &s[i + p.len()..host_end];
            let host = host.rsplit('@').next().unwrap_or("");
            let host = host.split(':').next().unwrap_or("");
            let sch = match p { "webcals://" | "webcal://" => "https", x => &x[..x.len() - 3] };
            if host.is_empty() { out.push_str("<redacted-url>"); } else { out.push_str(&format!("{sch}://{}/<redacted>", host.to_ascii_lowercase())); }
            i = j;
            continue;
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bug6_log_is_a_128k_ring_without_urls() {
        let dir = std::env::temp_dir().join(format!("fc-log-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("t.log");
        let _ = std::fs::remove_file(&p);
        for i in 0..4000 { log_to(&p, &format!("[sync] line {i} {}", "x".repeat(60))); }
        let n = std::fs::metadata(&p).unwrap().len();
        assert!(n <= LOG_MAX_BYTES + 600, "ring bounded, got {n} bytes");
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains("line 3999") && !text.contains("line 10 "), "keeps the newest lines");
        assert!(text.lines().all(|l| l.starts_with('[')), "cut on a line boundary");
        log_to(&p, "[ics] failed https://calendar.google.com/calendar/ical/secret%40x/private-abc123/basic.ics?token=zz and webcal://p01-caldav.icloud.com/published/2/SECRET more");
        let last = std::fs::read_to_string(&p).unwrap().lines().last().unwrap().to_string();
        assert!(last.contains("https://calendar.google.com/<redacted>") && last.contains("https://p01-caldav.icloud.com/<redacted>"), "{last}");
        assert!(!last.contains("secret") && !last.contains("SECRET") && !last.contains("token"), "{last}");
        log_to(&p, &"y".repeat(2000));
        let last = std::fs::read_to_string(&p).unwrap().lines().last().unwrap().len();
        assert!(last < 450, "a line is capped at 400 chars, got {last}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_v13_settings_carries_everything_over() {
        let feed_url = "https://calendar.example/private-abc/basic.ics";
        let v13_protected = crate::util::protect_with(feed_url, crate::util::V13_ENTROPY).unwrap();
        let v: serde_json::Value = serde_json::json!({
            "theme": "light", "language": "nl", "enabledCalendarIds": ["cal-a", "ics:111122223333"], "showDeclined": false,
            "hotkeyModifiers": 6, "hotkeyKey": "D5", "autoStart": true, "reminderLeadMinutes": 5, "syncIntervalMinutes": 7,
            "fullSyncIntervalMinutes": 500, "workdayStartHour": 8, "workdayEndHour": 17, "minFreeSlotMinutes": 45,
            "isPinned": true, "detachedLeft": 1200, "detachedTop": -40, "workIqPath": "C:\\tools\\workiq.exe", "windowWidth": 520, "windowHeight": 800,
            "icsFeeds": [
                { "id": "ics:111122223333", "name": "Home", "protectedUrl": v13_protected, "colorPreset": "preset8", "enabled": true },
                { "id": "ics:444455556666", "name": "Old", "url": "https://old.example/x.ics", "colorPreset": "", "enabled": false }
            ]
        });
        let s = import_v13(&v);
        assert_eq!((s.theme.as_str(), s.language.as_str(), s.show_declined, s.is_pinned), ("light", "nl", false, true));
        assert_eq!((s.detached_left, s.detached_top), (Some(1200), Some(-40)));
        assert_eq!(s.enabled_calendar_ids, vec!["cal-a".to_string(), "ics:111122223333".to_string()]);
        assert_eq!(s.rust_hotkey, "Ctrl+Shift+5");
        assert_eq!((s.auto_start, s.reminder_lead_minutes, s.sync_interval_minutes, s.full_sync_interval_minutes), (true, 5, 7, 120));
        assert_eq!((s.workday_start_hour, s.workday_end_hour, s.min_free_slot_minutes), (8, 17, 45));
        assert_eq!(s.work_iq_path.as_deref(), Some("C:\\tools\\workiq.exe"));
        assert_eq!((s.window_width, s.window_height), (Some(520), Some(800)));
        assert_eq!(s.ics_feeds.len(), 2);
        // re-protected with our entropy: v1.3's key can no longer read it, ours can
        let p = s.ics_feeds[0].protected_url.clone().unwrap();
        assert_ne!(p, v13_protected);
        assert_eq!(crate::util::unprotect(&p, crate::util::OWN_ENTROPY).as_deref(), Some(feed_url));
        assert_eq!(crate::util::unprotect(&p, crate::util::V13_ENTROPY), None);
        assert_eq!(s.ics_feeds[0].color_preset, "preset8");
        // legacy plain URL: protected, the plain field is gone from what we save
        assert!(s.ics_feeds[1].url.is_none() && !serde_json::to_string(&s).unwrap().contains("old.example"));
        assert_eq!(crate::util::unprotect(s.ics_feeds[1].protected_url.as_deref().unwrap(), crate::util::OWN_ENTROPY).as_deref(), Some("https://old.example/x.ics"));
        assert_eq!(s.ics_feeds[1].color_preset, "preset4");
        assert!(!s.ics_feeds[1].enabled);
        // a v1.3 file with only a few fields: v1.3 defaults (start with Windows on, Ctrl+Alt+C)
        let s = import_v13(&serde_json::json!({ "theme": "dark" }));
        assert!(s.auto_start && s.rust_hotkey == "Ctrl+Alt+C" && s.reminder_lead_minutes == 10);
    }

    #[test]
    fn hotkeys_from_v13() {
        assert_eq!(hotkey_from_v13(3, "C").as_deref(), Some("Ctrl+Alt+C"));
        assert_eq!(hotkey_from_v13(10, "F9").as_deref(), Some("Ctrl+Win+F9"));
        assert_eq!(hotkey_from_v13(7, "k").as_deref(), Some("Ctrl+Alt+Shift+K"));
        assert_eq!(hotkey_from_v13(0, "C"), None);
        assert_eq!(hotkey_from_v13(3, "OemPeriod"), None);
    }

    #[test]
    fn bug1_old_caches_are_capped_on_load() {
        let mut c = Cache::default();
        let mut e = Event { id: "a".into(), start_utc: "2026-12-16T10:00:00Z".into(), end_utc: "2026-12-16T11:00:00Z".into(), ..Default::default() };
        e.attendees = (0..300).map(|k| Attendee { name: Some(format!("p{k}")), ..Default::default() }).collect();
        c.events.push(e);
        c.finalize();
        assert_eq!(c.events[0].attendees.len(), 25);
        assert_eq!(c.events[0].total_attendee_count, Some(300));
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("fc-{name}-{}-{:?}", std::process::id(), std::thread::current().id()).replace(['(', ')'], ""));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn bug15_one_wrong_typed_field_keeps_the_other_settings() {
        let own = scratch("settings-own");
        let legacy = scratch("settings-legacy");
        let p = crate::util::protect("https://calendar.example/private/basic.ics").unwrap();
        let file = serde_json::json!({
            "theme": "dark", "gpu": "true", "rustHotkey": "Ctrl+Alt+K",
            "icsFeeds": [ { "id": "ics:111122223333", "name": "Home", "protectedUrl": p, "colorPreset": "preset8", "enabled": true }, { "id": 5 } ]
        });
        std::fs::write(own.join("settings.json"), serde_json::to_vec(&file).unwrap()).unwrap();
        let s = load_settings_from(&own, &legacy);
        assert_eq!(s.theme, "dark", "good fields survive");
        assert_eq!(s.rust_hotkey, "Ctrl+Alt+K");
        assert!(!s.gpu, "the bad field takes its default");
        assert_eq!(s.ics_feeds.len(), 1, "the good feed and its protected URL survive");
        assert_eq!(s.ics_feeds[0].protected_url.as_deref(), Some(p.as_str()));
        let kept = std::fs::read_dir(&own).unwrap().filter_map(|e| e.ok()).any(|e| e.file_name().to_string_lossy().starts_with("settings.json.bad-"));
        assert!(kept, "the original file is kept aside");
        // not JSON at all: kept aside too, never overwritten in place
        std::fs::write(own.join("settings.json"), b"{ not json").unwrap();
        let _ = load_settings_from(&own, &legacy);
        let n = std::fs::read_dir(&own).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().starts_with("settings.json.bad-")).count();
        assert!(n >= 2, "{n}");
        let _ = std::fs::remove_dir_all(&own);
        let _ = std::fs::remove_dir_all(&legacy);
    }

    #[test]
    fn bug16_concurrent_cache_saves_never_collide() {
        let dir = scratch("cache-save");
        let mut c = Cache::default();
        c.events = (0..200).map(|k| Event { id: format!("e{k}"), title: "x".repeat(200), ..Default::default() }).collect();
        let errs = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let hs: Vec<_> = (0..4).map(|_| { let (d, c, errs) = (dir.clone(), c.clone(), errs.clone()); std::thread::spawn(move || { for _ in 0..60 { if save_cache_to(&d, &c).is_err() { errs.fetch_add(1, std::sync::atomic::Ordering::SeqCst); } } }) }).collect();
        for h in hs { h.join().unwrap(); }
        assert_eq!(errs.load(std::sync::atomic::Ordering::SeqCst), 0, "each writer has its own temp file");
        let back: Cache = serde_json::from_slice(&std::fs::read(dir.join("cache.json")).unwrap()).unwrap();
        assert_eq!(back.events.len(), 200);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bug12_last_full_sync_is_never_the_fast_sync_time() {
        let c = Cache { synced_at_utc: Some("2026-12-16T10:00:00Z".into()), ..Default::default() };
        assert_eq!(c.last_full_ts(), None);
    }
}
