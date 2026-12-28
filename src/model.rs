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
    /// Outlook's "Out of office" (showAs oof, any case): holidays, sick days. Never the title
    pub fn is_oof(&self) -> bool { self.show_as.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("oof")) }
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
                    NaiveDate::parse_from_str(raw.get(..10)?, "%Y-%m-%d").ok()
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
/// organizer and attendee names and e-mail addresses, and meeting / web links (2.0.5): a feed
/// can send a 100 KB name, and every occurrence of a series would copy it
pub const MAX_PERSON: usize = 256;
pub const MAX_LINK: usize = 2048;
pub fn cap_person(mut s: String) -> String { if s.chars().count() > MAX_PERSON { s = s.chars().take(MAX_PERSON).collect(); } s }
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
    /// 2.0.10: the last sync failed as a whole (`last_error` holds its code); events, coverage
    /// and `synced_at_utc` are those of the last good sync. A partial sync leaves it false.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sync_failed: bool,
    /// ICS feed id -> error code of its last refresh (its previous events are kept)
    pub feed_errors: std::collections::BTreeMap<String, String>,
    /// calendar id (Work IQ id or ICS feed id) -> local dates [from, to) fetched completely
    /// (2.0.5). Caches before 2.0.5 have none (their single `covered` pair is ignored): free
    /// slots say "Not synced yet" until the first sync.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub coverage: std::collections::BTreeMap<String, Vec<(String, String)>>,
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
    /// Was `d` fetched completely for calendar `cal` by some sync (2.0.5)? Only complete windows
    /// count (every page of a Work IQ week, a feed that was read); nothing is inferred from sync
    /// times, so a calendar never synced and a week that failed are never free time.
    pub fn is_covered(&self, cal: &str, d: NaiveDate) -> bool {
        let ds = d.format("%Y-%m-%d").to_string();
        self.coverage.get(cal).map(|v| v.iter().any(|(a, b)| a.as_str() <= ds.as_str() && ds.as_str() < b.as_str())).unwrap_or(false)
    }
    /// Adds the local dates [from, to) to `cal`'s known dates (ranges merged when they touch)
    pub fn add_coverage(&mut self, cal: &str, from: NaiveDate, to: NaiveDate) {
        if cal.is_empty() || from >= to { return; }
        let p = |x: &str| NaiveDate::parse_from_str(x, "%Y-%m-%d").ok();
        let mut r: Vec<(NaiveDate, NaiveDate)> = self.coverage.get(cal).into_iter().flatten().filter_map(|(a, b)| Some((p(a)?, p(b)?))).collect();
        r.push((from, to));
        r.sort();
        let mut out: Vec<(NaiveDate, NaiveDate)> = vec![];
        for (a, b) in r { match out.last_mut() { Some(l) if a <= l.1 => { if b > l.1 { l.1 = b; } } _ => out.push((a, b)) } }
        self.coverage.insert(cal.to_string(), out.into_iter().map(|(a, b)| (a.to_string(), b.to_string())).collect());
    }
    /// Known dates before `keep_from` are dropped (the cache keeps 14 days of past events)
    pub fn prune_coverage(&mut self, keep_from: NaiveDate) {
        let k = keep_from.to_string();
        for v in self.coverage.values_mut() {
            v.retain(|(_, b)| b.as_str() > k.as_str());
            for r in v.iter_mut() { if r.0 < k { r.0 = k.clone(); } }
        }
        self.coverage.retain(|_, v| !v.is_empty());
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
    /// 2.0.13: the "still running, open it again from..." notification was shown (once)
    pub reopen_hint_shown: bool,
    /// 2.0.13: the shortcut whose conflict was last said in a notification ("" = none)
    pub hotkey_warned: String,
    /// feed ids repaired at this load (old, new), for the cache (startup_cache); never saved
    #[serde(skip)]
    pub renamed: Vec<(String, String)>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: "system".into(),
            // English as before, Simplified Chinese on a Windows displayed in it (2.0.12)
            language: crate::i18n::default_language(),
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
            reopen_hint_shown: false,
            hotkey_warned: String::new(),
            renamed: vec![],
        }
    }
}

pub fn local_app_data() -> PathBuf {
    // unit tests never touch the real data folders
    #[cfg(test)] { if let Some(d) = TEST_DIR.with(|t| t.borrow().clone()) { return d; } }
    if cfg!(test) { return std::env::temp_dir().join("flashcal-unit-tests"); }
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}
// a unit test that saves and reads cache.json gets a data folder of its own (tests run in
// parallel); the sync worker it spawns inherits it (mcp::spawn_worker)
#[cfg(test)]
thread_local! { static TEST_DIR: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) }; }
#[cfg(test)]
pub fn test_dir() -> Option<PathBuf> { TEST_DIR.with(|t| t.borrow().clone()) }
#[cfg(test)]
pub fn set_test_dir(d: Option<PathBuf>) { TEST_DIR.with(|t| *t.borrow_mut() = d); }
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
/// At start, before anything shows the cache or syncs it: brought in line with the settings
/// (saved at once by the UI), so a feed deleted just before the last exit, while its sync was
/// still running, never comes back. Settings that could not be read prove nothing: then
/// nothing is dropped. Returns the cache and whether it changed (the worker saves it).
pub fn startup_cache(mut c: Cache, st: &Settings, settings_ok: bool) -> (Cache, bool) {
    if !settings_ok { return (c, false); }
    let mut moved = false;
    for (old, new) in &st.renamed { moved |= move_feed(&mut c, old, new); }
    let before = (c.events.len(), c.calendars.len(), c.feed_errors.len(), c.coverage.len());
    reconcile_feeds(&mut c, &st.ics_feeds);
    let changed = moved || before != (c.events.len(), c.calendars.len(), c.feed_errors.len(), c.coverage.len());
    (c, changed)
}

/// The feeds' calendars of `prev` that `c` lost (a Work IQ calendar list replaced the list)
/// come back: used when settings.json was unreadable, so no feed list says what to keep
pub fn keep_feed_calendars(c: &mut Cache, prev: &Cache) {
    let lost: Vec<Calendar> = prev.calendars.iter().filter(|x| x.id.starts_with(crate::ics::ID_PREFIX) && !c.calendars.iter().any(|y| y.id == x.id)).cloned().collect();
    c.calendars.extend(lost);
}

pub fn reconcile_feeds(c: &mut Cache, feeds: &[IcsFeed]) {
    let known = |id: &str| feeds.iter().any(|f| f.id == id);
    let is_ics = |id: &str| id.starts_with(crate::ics::ID_PREFIX);
    c.calendars.retain(|x| !is_ics(&x.id) || known(&x.id));
    c.events.retain(|e| { let id = e.calendar_id.as_deref().unwrap_or(""); !is_ics(id) || known(id) });
    c.feed_errors.retain(|id, _| known(id));
    c.coverage.retain(|id, _| !is_ics(id) || known(id));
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
    match std::fs::read(&path) {
        Ok(bytes) => {
            let b = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
            let (s, bad) = match serde_json::from_slice::<serde_json::Value>(b) {
                Ok(v) if v.is_object() => lenient_settings(&v),
                _ => (None, vec!["<file>".to_string()]),
            };
            let saving = !NO_SAVE.load(std::sync::atomic::Ordering::SeqCst);
            if !bad.is_empty() && saving {
                // never lost: the file is kept aside before anything overwrites it (field names
                // only in the log, never values: feed URLs and paths live there); the repaired
                // settings are then saved once, so the next start makes no second copy
                let aside = own.join(format!("settings.json.bad-{}", chrono::Utc::now().format("%Y%m%dT%H%M%S%3f")));
                let kept = std::fs::copy(&path, &aside).is_ok();
                log(&format!("[settings] unreadable field(s) {} set to default; original kept: {kept}", bad.join(", ")));
                if let (true, Some(s)) = (kept, s.as_ref()) { let _ = save_settings_to(own, &sane(s.clone())); }
            }
            if let Some(s) = s { return sane(s); }
        }
        // a file that exists but cannot be read now (locked, no access) is not a first run:
        // defaults in memory, and nothing is saved over it in this session
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            log(&format!("[settings] settings.json unreadable ({:?}): defaults, not saved", e.kind()));
            SETTINGS_READ_ONLY.store(true, std::sync::atomic::Ordering::SeqCst);
            return Settings::default();
        }
        Err(_) => {}
    }
    let s = match read_json::<serde_json::Value>(&legacy.join("settings.json")) {
        Some(v) => { let s = import_v13(&v); log(&format!("[import] settings from v1.3: {} calendar(s), {} ICS feed(s), shortcut {}", s.enabled_calendar_ids.len(), s.ics_feeds.len(), s.rust_hotkey)); s }
        None => Settings::default(),
    };
    let s = sane(s);
    let _ = save_settings_to(own, &s);
    s
}

/// Settings that are readable but unusable go back to their default: a shortcut that is not a
/// valid chord (a bare letter would be a system-wide grab)
fn sane(mut s: Settings) -> Settings {
    // a calendar is chosen once: a hand-edited list that repeats one keeps its first place
    let mut seen = std::collections::HashSet::new();
    s.enabled_calendar_ids.retain(|x| seen.insert(x.clone()));
    match parse_chord(&s.rust_hotkey) {
        Some((_, _, canon)) => s.rust_hotkey = canon,
        None => { log("[settings] shortcut not usable: default Ctrl+Alt+C"); s.rust_hotkey = Settings::default().rust_hotkey; }
    }
    // a feed id names its row's buttons and its stored copy (ics\<key>.ics on a case-blind
    // disk): an id that repeats one of these, or names no file, gets its own, the same at
    // every load
    for k in 0..s.ics_feeds.len() {
        let id = s.ics_feeds[k].id.clone();
        if !needs_new_feed_id(&s.ics_feeds[..k], &id) { continue; }
        let new = (0u32..).map(|n| format!("{}{}", crate::ics::ID_PREFIX, crate::util::hash16(&format!("{id}#{k}#{n}"))[..12].to_ascii_lowercase()))
            .find(|c| !s.ics_feeds.iter().any(|f| same_feed_file(&f.id, c))).unwrap_or_default();
        log(&format!("[settings] feed {k} had a repeated id: given its own"));
        // its old id stays in the calendar choice only while another feed still has it
        if let Some(i) = s.enabled_calendar_ids.iter().position(|x| *x == id) {
            if s.ics_feeds.iter().enumerate().any(|(j, f)| j != k && f.id == id) { s.enabled_calendar_ids.push(new.clone()); } else { s.enabled_calendar_ids[i] = new.clone(); }
        }
        s.ics_feeds[k].id = new.clone();
        // its cached meetings move with it (startup_cache), unless the old id is still another
        // feed's: then they cannot be told apart and wait for the next sync
        // an empty id names nothing in the cache (an empty calendar id is another calendar's)
        if !id.is_empty() && !s.ics_feeds.iter().any(|f| f.id == id) { s.renamed.push((id, new)); }
    }
    s
}

/// A feed's cache under its repaired id: calendar, meetings (their ids start with the feed id),
/// known dates and error. True when anything moved.
fn move_feed(c: &mut Cache, old: &str, new: &str) -> bool {
    if old.is_empty() { return false; }
    let mut moved = false;
    for x in c.calendars.iter_mut().filter(|x| x.id == old) { x.id = new.to_string(); moved = true; }
    let pre = format!("{old}::");
    for e in c.events.iter_mut().filter(|e| e.calendar_id.as_deref() == Some(old)) {
        e.calendar_id = Some(new.to_string());
        if let Some(rest) = e.id.strip_prefix(&pre) { e.id = format!("{new}::{rest}"); }
        moved = true;
    }
    if let Some(r) = c.coverage.remove(old) { c.coverage.insert(new.to_string(), r); moved = true; }
    if let Some(r) = c.feed_errors.remove(old) { c.feed_errors.insert(new.to_string(), r); moved = true; }
    moved
}

/// Two feed ids name the same stored copy (letters and digits, case ignored, like the disk)
fn same_feed_file(a: &str, b: &str) -> bool { crate::feeds::key(a).eq_ignore_ascii_case(&crate::feeds::key(b)) }
/// A feed id that names no stored copy, or the copy of a feed before it, is replaced at load
/// (or lacks the ics: prefix the feed rules go by)
fn needs_new_feed_id(before: &[IcsFeed], id: &str) -> bool { !id.starts_with(crate::ics::ID_PREFIX) || crate::feeds::key(id).is_empty() || before.iter().any(|f| same_feed_file(&f.id, id)) }

/// settings.json existed but could not be read at start: never overwritten in this session
pub static SETTINGS_READ_ONLY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
// unit tests run in parallel: an unreadable settings file is simulated per thread
#[cfg(test)]
thread_local! { pub static TEST_READ_ONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
/// settings.json could not be read at start: its defaults prove nothing and are never saved
pub fn settings_read_only() -> bool {
    #[cfg(test)]
    if TEST_READ_ONLY.with(|c| c.get()) { return true; }
    SETTINGS_READ_ONLY.load(std::sync::atomic::Ordering::SeqCst)
}

/// One wrong-typed field keeps its default, the rest survive; in `icsFeeds` a bad entry is
/// dropped alone (the other feeds and their protected URLs stay). Returns the settings and the
/// names of the fields that could not be read.
fn lenient_settings(v: &serde_json::Value) -> (Option<Settings>, Vec<String>) {
    let (mut s, mut bad) = lenient::<Settings>(v, &["icsFeeds"]);
    let mut feeds = vec![];
    for (k, f) in v.get("icsFeeds").and_then(|a| a.as_array()).into_iter().flatten().enumerate() {
        // field by field too: one wrong-typed field keeps the feed and its protected URL
        let (x, b) = lenient::<IcsFeed>(f, &[]);
        if !b.is_empty() { bad.push(format!("icsFeeds[{k}]")); }
        if x.protected_url.is_some() || x.url.is_some() {
            // a repeated or empty id is repaired by `sane` (a feed with a URL is never left
            // out): the original file is kept aside first
            if needs_new_feed_id(&feeds, &x.id) { bad.push(format!("icsFeeds[{k}].id")); }
            feeds.push(x);
        }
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
/// A global shortcut such as "Ctrl+Alt+C" (2.0.5): Ctrl or Alt required, each modifier once,
/// exactly one key A-Z, 0-9 or F1-F24. Returns the RegisterHotKey modifier bits (Alt 1, Ctrl 2,
/// Shift 4, Win 8), the virtual key and the canonical text. The one parser of the settings,
/// the v1.3 import and the shortcut field: a bare letter must never become a global grab.
pub fn parse_chord(s: &str) -> Option<(u32, u32, String)> {
    let mut mods = 0u32;
    let mut key: Option<(u32, String)> = None;
    for part in s.split('+').map(|p| p.trim().to_ascii_lowercase()) {
        let bit = match part.as_str() { "ctrl" | "control" => 2, "alt" => 1, "shift" | "maj" => 4, "win" => 8, _ => 0 };
        if bit != 0 { if mods & bit != 0 { return None; } mods |= bit; continue; }
        if key.is_some() { return None; }
        let b = part.as_bytes();
        key = Some(if b.len() == 1 && b[0].is_ascii_alphanumeric() {
            (b[0].to_ascii_uppercase() as u32, part.to_ascii_uppercase())
        } else if b.len() >= 2 && b[0] == b'f' && part[1..].chars().all(|c| c.is_ascii_digit()) {
            let n: u32 = part[1..].parse().ok().filter(|n| (1..=24).contains(n))?;
            (0x6F + n, format!("F{n}"))
        } else { return None });
    }
    let (vk, name) = key?;
    if mods & 3 == 0 { return None; }
    let text = [(2, "Ctrl"), (1, "Alt"), (4, "Shift"), (8, "Win")].iter().filter(|(b, _)| mods & b != 0).map(|(_, n)| *n).chain(std::iter::once(name.as_str())).collect::<Vec<_>>().join("+");
    Some((mods, vk, text))
}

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
    parse_chord(&format!("{}+{}", parts.join("+"), k.to_ascii_uppercase())).map(|c| c.2)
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
    if settings_read_only() { return Err(std::io::Error::other("settings.json was unreadable at start")); }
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
    if quiet() { return; }
    let dir = own_dir();
    let _ = std::fs::create_dir_all(&dir);
    log_to(&dir.join("flashcal-rs.log"), line);
}

thread_local! { static QUIET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
/// A read-only query (`--cmdpal-json`) writes nothing, not even a log line, on this thread
pub fn set_quiet(on: bool) { QUIET.with(|q| q.set(on)); }
fn quiet() -> bool { QUIET.with(|q| q.get()) }

pub const LOG_MAX_BYTES: u64 = 128 * 1024;
static LOG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn log_to(path: &std::path::Path, line: &str) {
    use std::io::Write;
    if quiet() { return; }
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
    fn r211_out_of_office_is_read_from_show_as_case_blind() {
        let mk = |s: Option<&str>| Event { show_as: s.map(String::from), title: "Holidays".into(), ..Default::default() };
        for s in ["oof", "OOF", "Oof"] { assert!(mk(Some(s)).is_oof(), "{s}"); }
        for s in [Some("busy"), Some("free"), Some("tentative"), Some("workingElsewhere"), Some("oof2"), Some(""), None] { assert!(!mk(s).is_oof(), "{s:?}"); }
        // the title never decides: a block called Holidays shown as busy is not out of office
        assert!(!mk(Some("busy")).is_oof());
    }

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
    fn final_a_renamed_feed_leaves_no_stale_choice_and_an_empty_key_is_renamed() {
        let f = |id: &str| IcsFeed { id: id.into(), name: id.into(), enabled: true, ..Default::default() };
        let mut s = Settings::default();
        s.ics_feeds = vec![f("ics:Dup111112222"), f("ics:dup-111112222"), f("ics:"), f("ics:---")];
        s.enabled_calendar_ids = vec!["cal1".into(), "ics:dup-111112222".into(), "ics:".into()];
        let s = sane(s);
        let keys: Vec<String> = s.ics_feeds.iter().map(|x| crate::feeds::key(&x.id).to_ascii_lowercase()).collect();
        assert!(keys.iter().all(|k| !k.is_empty()), "a feed with no stored-copy name gets one: {keys:?}");
        assert_eq!(keys.iter().collect::<std::collections::HashSet<_>>().len(), 4, "{keys:?}");
        for old in ["ics:dup-111112222", "ics:"] { assert!(!s.enabled_calendar_ids.iter().any(|x| x == old), "{old} is no feed any more: {:?}", s.enabled_calendar_ids); }
        assert!(s.enabled_calendar_ids.contains(&s.ics_feeds[1].id) && s.enabled_calendar_ids.contains(&s.ics_feeds[2].id), "still shown");
        assert!(!s.enabled_calendar_ids.contains(&s.ics_feeds[3].id), "still hidden");
        assert!(s.enabled_calendar_ids.contains(&"cal1".to_string()));
    }

    #[test]
    fn l205_a_repaired_feed_keeps_its_cached_meetings() {
        let f = |id: &str| IcsFeed { id: id.into(), name: "F".into(), enabled: true, ..Default::default() };
        let mut s = Settings::default();
        s.ics_feeds = vec![f("ics:")];
        let s = sane(s);
        let new = s.ics_feeds[0].id.clone();
        assert_eq!(s.renamed, vec![("ics:".to_string(), new.clone())]);
        let mut c = Cache::default();
        c.calendars.push(Calendar { id: "ics:".into(), provider_id: Some("ics".into()), ..Default::default() });
        c.events.push(Event { id: "ics:::u1::20261216T090000Z".into(), calendar_id: Some("ics:".into()), ..Default::default() });
        let d = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
        c.add_coverage("ics:", d, d + chrono::Duration::days(30));
        let (c, changed) = startup_cache(c, &s, true);
        assert!(changed);
        assert!(c.calendars.iter().any(|x| x.id == new) && !c.calendars.iter().any(|x| x.id == "ics:"));
        let e = c.events.iter().find(|e| e.calendar_id.as_deref() == Some(new.as_str())).expect("the meeting moves with its feed");
        assert!(e.id.starts_with(&format!("{new}::")), "{}", e.id);
        assert!(c.is_covered(&new, d), "and its known dates");
        // two feeds that shared an id: the meetings cannot be told apart, they stay with the first
        let mut s = Settings::default();
        s.ics_feeds = vec![f("ics:dup111112222"), f("ics:dup111112222")];
        let s = sane(s);
        assert!(s.renamed.is_empty(), "the old id is still a feed's: nothing to move");
    }

    #[test]
    fn l205_a_feed_id_without_the_ics_prefix_is_repaired_with_its_meetings() {
        let mut s = Settings::default();
        s.ics_feeds = vec![IcsFeed { id: "home11112222".into(), name: "Home".into(), enabled: true, ..Default::default() }];
        s.enabled_calendar_ids = vec!["home11112222".into()];
        let s = sane(s);
        let new = s.ics_feeds[0].id.clone();
        assert!(new.starts_with(crate::ics::ID_PREFIX), "{new}");
        assert_eq!(s.enabled_calendar_ids, vec![new.clone()]);
        // its old meetings (not removed by the feed rules, which go by the prefix) move with it
        let mut c = Cache::default();
        c.events.push(Event { id: "home11112222::u1::20261216T090000Z".into(), calendar_id: Some("home11112222".into()), ..Default::default() });
        let (c, _) = startup_cache(c, &s, true);
        assert!(!c.events.iter().any(|e| e.calendar_id.as_deref() == Some("home11112222")), "no stale copy under the old id");
        assert_eq!(c.events.iter().filter(|e| e.calendar_id.as_deref() == Some(new.as_str())).count(), 1);
    }

    #[test]
    fn l205_a_feed_with_an_empty_id_is_kept_and_given_one() {
        let own = scratch("settings-emptyid");
        let legacy = scratch("settings-emptyid-legacy");
        let p = |u: &str| crate::util::protect(u).unwrap();
        let file = serde_json::json!({ "icsFeeds": [
            { "id": "", "name": "No id", "protectedUrl": p("https://a.example/1.ics"), "enabled": true },
            { "id": "ics:keep11112222", "name": "Kept", "protectedUrl": p("https://b.example/2.ics"), "enabled": true } ] });
        std::fs::write(own.join("settings.json"), serde_json::to_vec(&file).unwrap()).unwrap();
        let s = load_settings_from(&own, &legacy);
        assert_eq!(s.ics_feeds.len(), 2, "the feed with no id is not dropped");
        assert!(s.ics_feeds[0].name == "No id" && s.ics_feeds[0].id.starts_with(crate::ics::ID_PREFIX) && !crate::feeds::key(&s.ics_feeds[0].id).is_empty());
        let on_disk: serde_json::Value = serde_json::from_slice(&std::fs::read(own.join("settings.json")).unwrap()).unwrap();
        assert_eq!(on_disk["icsFeeds"].as_array().map(|a| a.len()), Some(2), "the repaired file keeps it too");
        let _ = std::fs::remove_dir_all(&own);
        let _ = std::fs::remove_dir_all(&legacy);
    }

    #[test]
    fn l205_a_calendar_listed_twice_keeps_no_stale_entry_after_a_repair() {
        let f = |id: &str| IcsFeed { id: id.into(), name: "F".into(), enabled: true, ..Default::default() };
        let mut s = Settings::default();
        s.ics_feeds = vec![f("ics:")];
        s.enabled_calendar_ids = vec!["ics:".into(), "cal1".into(), "ics:".into(), "cal1".into()];
        let s = sane(s);
        let new = s.ics_feeds[0].id.clone();
        assert!(!s.enabled_calendar_ids.iter().any(|x| x == "ics:"), "{:?}", s.enabled_calendar_ids);
        assert_eq!(s.enabled_calendar_ids.iter().filter(|x| **x == new).count(), 1, "the repaired feed, once: {:?}", s.enabled_calendar_ids);
        assert_eq!(s.enabled_calendar_ids.iter().filter(|x| *x == "cal1").count(), 1, "each calendar once");
    }

    #[test]
    fn final_a_key_collision_is_repaired_on_disk_with_the_original_kept() {
        let own = scratch("settings-keydup");
        let legacy = scratch("settings-keydup-legacy");
        let p = |u: &str| crate::util::protect(u).unwrap();
        let file = serde_json::json!({ "icsFeeds": [
            { "id": "ics:Dup111112222", "name": "First", "protectedUrl": p("https://a.example/1.ics"), "enabled": true },
            { "id": "ics:dup-111112222", "name": "Second", "protectedUrl": p("https://b.example/2.ics"), "enabled": true } ] });
        std::fs::write(own.join("settings.json"), serde_json::to_vec(&file).unwrap()).unwrap();
        let s = load_settings_from(&own, &legacy);
        let kept = std::fs::read_dir(&own).unwrap().filter_map(|e| e.ok()).any(|e| e.file_name().to_string_lossy().starts_with("settings.json.bad-"));
        assert!(kept, "the original file is kept aside");
        let on_disk: serde_json::Value = serde_json::from_slice(&std::fs::read(own.join("settings.json")).unwrap()).unwrap();
        assert_eq!(on_disk["icsFeeds"][1]["id"].as_str(), Some(s.ics_feeds[1].id.as_str()), "the repaired id is saved");
        let _ = std::fs::remove_dir_all(&own);
        let _ = std::fs::remove_dir_all(&legacy);
    }

    #[test]
    fn final_feed_ids_naming_one_stored_copy_are_made_unique() {
        // ics\<key>.ics is named from the id's letters and digits, on a case-blind disk
        let f = |id: &str| IcsFeed { id: id.into(), name: id.into(), enabled: true, ..Default::default() };
        let mut s = Settings::default();
        s.ics_feeds = vec![f("ics:Dup111112222"), f("ics:dup-111112222"), f("ics:other1112222")];
        s.enabled_calendar_ids = vec!["ics:dup-111112222".into()];
        let s = sane(s);
        let keys: Vec<String> = s.ics_feeds.iter().map(|x| crate::feeds::key(&x.id).to_ascii_lowercase()).collect();
        assert_eq!(s.ics_feeds[0].id, "ics:Dup111112222", "the first keeps its id");
        assert_eq!(s.ics_feeds[2].id, "ics:other1112222");
        assert!(keys[0] != keys[1] && keys[1] != keys[2], "{keys:?}");
        assert!(s.enabled_calendar_ids.contains(&s.ics_feeds[1].id), "shown like before");
        assert_eq!(sane(s.clone()).ics_feeds[1].id, s.ics_feeds[1].id, "the same id at every load");
    }

    #[test]
    fn r3_duplicate_feed_ids_are_made_unique_at_load() {
        // two feeds with one id: a click on the second row must never act on the first
        let own = scratch("settings-dup");
        let legacy = scratch("settings-dup-legacy");
        let p = |u: &str| crate::util::protect(u).unwrap();
        let file = serde_json::json!({
            "enabledCalendarIds": ["cal1", "ics:dup111112222"],
            "icsFeeds": [ { "id": "ics:dup111112222", "name": "First", "protectedUrl": p("https://a.example/1.ics"), "enabled": true },
                          { "id": "ics:dup111112222", "name": "Second", "protectedUrl": p("https://b.example/2.ics"), "enabled": true } ]
        });
        std::fs::write(own.join("settings.json"), serde_json::to_vec(&file).unwrap()).unwrap();
        let s = load_settings_from(&own, &legacy);
        assert_eq!(s.ics_feeds.len(), 2);
        assert_eq!(s.ics_feeds[0].id, "ics:dup111112222", "the first keeps its id (its cache and stored copy)");
        let second = &s.ics_feeds[1];
        assert!(second.name == "Second" && second.id != s.ics_feeds[0].id && second.id.starts_with(crate::ics::ID_PREFIX), "{}", second.id);
        assert!(s.enabled_calendar_ids.contains(&second.id), "shown like before");
        let kept = std::fs::read_dir(&own).unwrap().filter_map(|e| e.ok()).any(|e| e.file_name().to_string_lossy().starts_with("settings.json.bad-"));
        assert!(kept, "the original file is kept aside");
        assert_eq!(load_settings_from(&own, &legacy).ics_feeds[1].id, second.id, "saved: the same id at the next start");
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

    // ---- 2.0.5 ----

    #[test]
    fn tek2_one_strict_chord_parser() {
        // Ctrl or Alt, exactly one key A-Z, 0-9 or F1-F24, each modifier once
        assert_eq!(parse_chord("Ctrl+Alt+C"), Some((3, 0x43, "Ctrl+Alt+C".into())));
        assert_eq!(parse_chord(" shift + ctrl + 5 "), Some((6, 0x35, "Ctrl+Shift+5".into())));
        assert_eq!(parse_chord("Alt+F12"), Some((1, 0x7B, "Alt+F12".into())));
        assert_eq!(parse_chord("Ctrl+Win+K"), Some((10, 0x4B, "Ctrl+Win+K".into())));
        for bad in ["A", "Shift+A", "Win+A", "Ctrl+A+B", "Ctrl+/", "Ctrl+", "Ctrl+Alt", "Ctrl+Ctrl+A", "Ctrl+F25", "Ctrl+F0", "Ctrl+é", "", "Ctrl+Space"] {
            assert_eq!(parse_chord(bad), None, "{bad}");
        }
    }

    #[test]
    fn tek2_saved_or_imported_bare_keys_never_become_a_global_shortcut() {
        assert_eq!(hotkey_from_v13(4, "A"), None, "Shift alone is not enough");
        assert_eq!(hotkey_from_v13(8, "A"), None, "Win alone is not enough");
        assert_eq!(hotkey_from_v13(6, "D5").as_deref(), Some("Ctrl+Shift+5"));
        let dir = std::env::temp_dir().join(format!("fc-chord-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("settings.json"), r#"{"rustHotkey":"A","theme":"dark"}"#).unwrap();
        let st = load_settings_from(&dir, &dir.join("none"));
        assert_eq!(st.rust_hotkey, "Ctrl+Alt+C", "a bare key in settings.json falls back to the default, and the UI shows it");
        assert_eq!(st.theme, "dark");
        let _ = std::fs::remove_file(dir.join("settings.json"));
    }

    #[test]
    fn tek2_one_wrong_field_keeps_the_feed_and_its_url() {
        let v: serde_json::Value = serde_json::from_str(r#"{"icsFeeds":[{"id":"ics:a","name":"A","protectedUrl":"dpapi:xx","colorPreset":"preset4","enabled":"true"},{"id":"ics:b","protectedUrl":"dpapi:yy","enabled":true}]}"#).unwrap();
        let (s, bad) = lenient_settings(&v);
        let s = s.unwrap();
        assert_eq!(s.ics_feeds.len(), 2, "a feed with one wrong-typed field is kept");
        assert_eq!(s.ics_feeds[0].protected_url.as_deref(), Some("dpapi:xx"));
        assert_eq!(bad, vec!["icsFeeds[0]".to_string()]);
    }

    #[test]
    fn tek2_a_feed_deleted_before_quitting_is_gone_at_the_next_start() {
        // settings.json (saved at once by the UI) no longer has the feed; cache.json still does
        let mut c = Cache::default();
        c.calendars.push(Calendar { id: "ics:aaaa11112222".into(), name: "Home".into(), provider_id: Some("ics".into()), ..Default::default() });
        let mut e = Event { id: "ics:aaaa11112222::x::1".into(), calendar_id: Some("ics:aaaa11112222".into()), start_utc: "2026-12-16T12:00:00Z".into(), end_utc: "2026-12-16T13:00:00Z".into(), ..Default::default() };
        e.finalize();
        c.events.push(e);
        c.feed_errors.insert("ics:aaaa11112222".into(), "net".into());
        c.add_coverage("ics:aaaa11112222", NaiveDate::from_ymd_opt(2026, 12, 9).unwrap(), NaiveDate::from_ymd_opt(2027, 1, 20).unwrap());
        let (c2, changed) = startup_cache(c.clone(), &Settings::default(), true);
        assert!(changed && c2.events.is_empty() && c2.calendars.is_empty() && c2.feed_errors.is_empty() && c2.coverage.is_empty());
        // settings that could not be read prove nothing: nothing is dropped
        let (c3, changed) = startup_cache(c, &Settings::default(), false);
        assert!(!changed && c3.events.len() == 1);
    }

    #[test]
    fn last_an_empty_feed_id_never_moves_anything() {
        // a feed with no id gets one; nothing in the cache was ever the feed "" (meetings with an
        // empty calendar id belong to other calendars)
        let mut s = Settings::default();
        s.ics_feeds = vec![IcsFeed { id: "".into(), name: "No id".into(), enabled: true, ..Default::default() }];
        let s = sane(s);
        assert!(!s.ics_feeds[0].id.is_empty());
        assert!(s.renamed.iter().all(|(old, _)| !old.is_empty()), "{:?}", s.renamed);
        let mut c = Cache::default();
        c.events.push(Event { id: "w1".into(), calendar_id: Some("".into()), ..Default::default() });
        c.calendars.push(Calendar { id: "".into(), ..Default::default() });
        assert!(!move_feed(&mut c, "", "ics:new011112222"));
        assert_eq!(c.events[0].calendar_id.as_deref(), Some(""));
        assert_eq!(c.calendars[0].id, "");
    }

    #[test]
    fn zh15_an_all_day_date_with_non_ascii_never_panics() {
        for raw in ["ab€€€T00:00:00Z", "年年年T00:00:00Z", "2026-12-1€T00:00:00Z"] {
            let mut e = Event { id: "x".into(), start_utc: raw.into(), end_utc: raw.into(), is_all_day: true, ..Default::default() };
            e.finalize();
        }
        assert_eq!(scrub_urls("会议 https://例子.example/秘密?a=1 结束"), "会议 https://例子.example/<redacted> 结束");
    }
}

