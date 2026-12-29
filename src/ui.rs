//! The flyout, drawn immediate-mode each frame with Direct2D. Same tokens and metrics as
//! wwwroot/styles.css (sizes in DIPs = CSS px), so it reads like FlashCal v1.3.

use crate::gfx::{Align, Gfx, OofPrefix};
use crate::i18n::{Tr, tr};
use crate::layout;
use crate::model::{Cache, Event, Settings};
use crate::palette::{Color, Theme, event_colors, theme};
use chrono::{DateTime, Duration, Local, NaiveDate, Timelike};
use std::time::Instant;

/// How long a button waits for the sync thread's answer before it can be used again (a full
/// sync with slow ICS feeds takes minutes, a lost answer never comes)
pub const BUSY_LIMIT: std::time::Duration = std::time::Duration::from_secs(10 * 60);
/// 2.0.7: an answer still on its way shows its ring only after this (a quick answer never flickers)
pub const RSVP_RING_AFTER: std::time::Duration = std::time::Duration::from_millis(250);
/// An answer with no reply by then says it is still waiting (2.0.7 freed its buttons with an
/// error while it could still go out). Its buttons stay locked until the real result, or until
/// BUSY_LIMIT for a worker that never replies (the worker drops it long before: mcp::RSVP_QUEUE_LIMIT)
pub const RSVP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
/// An answer sent from the detail sheet and not back yet: its meeting, the button, since when,
/// and whether the 30 s "still waiting" was said
#[derive(Clone, Debug)]
pub struct RsvpPending { pub key: EvKey, pub verb: &'static str, pub t0: Instant, pub told: bool, pub seq: u64 }
/// the ring's centre from the top of a 28 DIP answer button: on the label's capitals
const RING_CY: f32 = 14.5;
/// the ring's box (DIP): a 12 DIP ring, radius 9 of 24, stroke 1.5 DIP
pub const RING_BOX: f32 = 16.0;
/// 2.0.8: the answer ring drawn in its own small surface instead of the frame (the frame is
/// drawn once, then only the ring turns): its box in window DIP, colour and start
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingSpec { pub x: f32, pub y: f32, pub c: Color, pub t0: Instant }

#[cfg(test)]
thread_local! { pub static BODY_BUILDS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum View { Day, Agenda }

pub enum Body { Day(Vec<usize>, Vec<layout::Placed>), List(Vec<(NaiveDate, Vec<usize>)>, &'static str) }

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    FreeSlots, Calendars, Refresh, Pin, Settings, BeginDrag,
    SearchFocus, SearchClear,
    Today, ViewDay, ViewAgenda, Add,
    WeekPrev, WeekNext, SelectDay(NaiveDate),
    // event actions name the event (id + start), never a cache index: a sync can replace the
    // cache between the frame that drew the button and the click (2.0.4)
    Open(EvKey), Join(EvKey), Chat(EvKey),
    CloseOverlay, CopyLink(EvKey), OpenWeb(EvKey), Rsvp(EvKey, &'static str),
    SlotDay, SlotWeek, CopySlots, WorkStart, WorkEnd,
    OpenOutlook, Swallow, ToggleBackdrop,
    // popovers and sheets added in 0.2
    DatePicker, MonthPrev, MonthNext, PickDate(NaiveDate),
    // calendars and feeds by id: a sync can reorder them between the frame and the click (2.0.5)
    ToggleCal(String), ToggleDeclined, AddIcs,
    SetTheme(u8), OpenMenu(u8), SetLang(usize), SetReminder(u32), CaptureHotkey, ToggleAutostart, Quit,
    Focus(Field), Dur(i64), ToggleAllDay, ToggleTeams, Create, CreateDate, MoreInOutlook,
    // 2.0.0: ICS feeds sheet, update check
    IcsColor(usize), IcsCycle(String), IcsDelete(String), IcsSubmit, CheckUpdate, OpenRelease,
}

/// An event as an action names it: its id and start (recurring ICS occurrences share nothing
/// else), resolved against the cache of the moment by App::find
#[derive(Clone, Debug, PartialEq)]
pub struct EvKey(pub String, pub i64);

#[derive(Clone, Copy, PartialEq, Debug, Hash)]
pub enum Field { None, Title, Start, End, Attendees, Location, IcsUrl, IcsName }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pop { None, Calendars, Settings, Month, Create, Ics }

pub struct CreateForm {
    pub title: String, pub date: NaiveDate, pub start: String, pub end: String,
    pub all_day: bool, pub teams: bool, pub attendees: String, pub location: String,
    pub error: Option<String>, pub busy: bool,
    /// which opening of the form this is: a late answer to an older one leaves it alone
    pub session: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct R { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }
impl R {
    pub fn has(&self, px: f32, py: f32) -> bool { px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h }
    pub fn clip_to(&self, o: &R) -> R { self.inter(o) }
    fn inter(&self, o: &R) -> R {
        let x0 = self.x.max(o.x); let y0 = self.y.max(o.y);
        let x1 = (self.x + self.w).min(o.x + o.w); let y1 = (self.y + self.h).min(o.y + o.h);
        R { x: x0, y: y0, w: (x1 - x0).max(0.0), h: (y1 - y0).max(0.0) }
    }
}

/// The answer buttons are offered (and an answer is sent) only for a meeting you were invited to
/// Seconds a toast stays on screen
pub const TOAST_S: f32 = 1.8;
/// 2.0.10: an answer that was not sent says why and what to do: about 4 s to read it
pub const ANSWER_TOAST_S: f32 = 4.0;
/// Line height of a wrapped toast
pub const TOAST_LINE_H: f32 = 16.0;
/// Lines a toast takes in a flyout `w` DIP wide: one when it fits, else wrapped over the width
/// (2.0.10: the narrowest flyout, 400 DIP, cut long answer messages)
pub fn toast_lines(g: &Gfx, msg: &str, w: f32) -> u32 {
    let room = w - 2.0 * 12.0 - 24.0;
    if g.measure(msg, 12.0, 500) <= room { return 1; }
    (g.measure_wrap_lh(msg, 12.0, 500, room, TOAST_LINE_H) / TOAST_LINE_H).round().max(1.0) as u32
}
/// 2.0.11: the emoji an out-of-office title gets for `avail` DIP of room: the three when they
/// leave room for about 4 title characters (`title4`: their width, or the whole title's when
/// shorter), else the palm alone on the same terms, else nothing. `full` and `palm` include the
/// gap before the title. Nothing for other events, or without a colour emoji font
pub fn oof_prefix(oof: bool, emoji_ok: bool, avail: f32, full: f32, palm: f32, title4: f32) -> OofPrefix {
    if !oof || !emoji_ok { return OofPrefix::None; }
    if avail >= full + title4 { OofPrefix::Full } else if avail >= palm + title4 { OofPrefix::Palm } else { OofPrefix::None }
}
/// The prefix an out-of-office title gets when drawn in `avail` DIP at this size and weight
/// The card's second line: the location, else the organizer. An ICS feed stores a missing one
/// as "" (golden ics.json), so blank text counts as none: a card without a second line is the
/// 36 DIP one-line card, with the time and title on the same line.
fn card_subtitle(e: &Event) -> Option<&str> {
    e.location.as_deref().filter(|s| !s.trim().is_empty())
        .or_else(|| e.organizer_name.as_deref().filter(|s| !s.trim().is_empty()))
}

/// Height of an Agenda card: 52 DIP with a second line, 36 without.
fn agenda_row_h(e: &Event) -> f32 { if card_subtitle(e).is_some() { 52.0 } else { 36.0 } }

fn oof_pre(g: &Gfx, e: &Event, size: f32, weight: u32, avail: f32) -> OofPrefix {
    if !e.is_oof() || !g.emoji_ok() { return OofPrefix::None; }
    let t4: String = e.title.chars().take(4).collect();
    oof_prefix(true, true, avail, g.prefix_w(OofPrefix::Full, size, weight), g.prefix_w(OofPrefix::Palm, size, weight), g.measure(&t4, size, weight))
}
pub fn can_rsvp(e: &Event) -> bool { let r = e.resp(); r != "organizer" && r != "none" && !r.is_empty() && !e.id.is_empty() }

/// A feed's delete or colour button and a meeting's Join, Chat or answer act only when shown
/// whole: a sliver left by a scroll or a short sheet is not a button (2.0.5). `r` is the
/// control, `shown` its visible part.
pub fn cut_off_button(a: &Act, r: &R, shown: &R) -> bool {
    matches!(a, Act::IcsDelete(_) | Act::IcsCycle(_) | Act::Join(_) | Act::Chat(_) | Act::Rsvp(..)) && (shown.w < r.w - 0.01 || shown.h < r.h - 0.01)
}

/// ring: the answer ring left to its own surface (App::ring_split); ring_inline: one was drawn
/// in the frame (it turns only by redrawing the frame)
/// caret: where the focused text box's caret is (DIP, top of its 14 DIP line): the IME puts its
/// candidate list there (2.0.12)
pub struct Frame { pub hits: Vec<(R, Act)>, clip: Option<R>, pub mouse: (f32, f32), pub content_h: f32, pub view_h: f32, pub animating: bool, pub ring: Option<RingSpec>, pub ring_inline: bool, pub caret: Option<(f32, f32)> }
impl Frame {
    pub fn new(mouse: (f32, f32)) -> Frame { Frame { hits: vec![], clip: None, mouse, content_h: 0.0, view_h: 0.0, animating: false, ring: None, ring_inline: false, caret: None } }
    fn hit(&mut self, x: f32, y: f32, w: f32, h: f32, a: Act) {
        let mut r = R { x, y, w, h };
        if let Some(c) = &self.clip {
            let v = r.inter(c);
            if cut_off_button(&a, &r, &v) { return; }
            r = v;
        }
        if r.w > 0.0 && r.h > 0.0 { self.hits.push((r, a)); }
    }
    fn hov(&self, x: f32, y: f32, w: f32, h: f32) -> bool {
        let inside = R { x, y, w, h }.has(self.mouse.0, self.mouse.1);
        inside && self.clip.map(|c| c.has(self.mouse.0, self.mouse.1)).unwrap_or(true)
    }
}

pub struct App {
    pub cache: Cache,
    pub source: &'static str,
    pub st: Settings,
    pub tr: Tr,
    pub dark: bool,
    pub mica: bool,
    pub vis: Vec<usize>,
    pub sel: NaiveDate,
    pub view: View,
    pub query: String,
    pub search_focus: bool,
    pub scroll: f32,
    pub scroll_target: f32,
    pub detail: Option<usize>,
    pub detail_t0: Instant,
    pub slots_open: bool,
    pub slots_t0: Instant,
    pub slot_week: bool,
    pub toast: Option<(String, Instant)>,
    /// seconds the toast stays (TOAST_S, or ANSWER_TOAST_S for an answer that was not sent)
    pub toast_life: f32,
    pub now_override: Option<DateTime<Local>>,
    pub started: Instant,
    pub syncing: bool,
    pub pinned: bool,
    pub w: f32,
    pub h: f32,
    pub no_anim: bool,
    /// 2.0.8: the live window draws the answer ring in its own surface (Frame::ring)
    pub ring_split: bool,
    /// bumped whenever events change (content cache key)
    pub data_ver: u64,
    /// (key of day, view, search and data, whether the body is an empty day)
    pub empty_day: std::cell::Cell<Option<(u64, bool)>>,
    pub pop: Pop,
    pub pop_t0: Instant,
    /// open dropdown in the settings popover: 1 language, 2 reminders
    pub menu: u8,
    pub month_view: NaiveDate,
    pub month_for_create: bool,
    pub form: CreateForm,
    pub focus: Field,
    pub capturing_hotkey: bool,
    /// 2.0.13: the global shortcut is registered (Settings says so when it is not)
    pub hotkey_ok: bool,
    /// 2.0.13: the header element whose tooltip shows (the pointer rested on it)
    pub tip: Option<Act>,
    pub version: &'static str,
    pub quit: bool,
    /// last sync attempt failed (cache kept, data may be stale)
    pub sync_failed: bool,
    /// sync asked for by a click, started by the main loop (it owns the scheduler state)
    pub want_sync: Option<crate::mcp::Trigger>,
    pub ics: IcsForm,
    /// last update check: Ok(update) or an error code; `update_busy` while it runs
    pub update: Option<Result<crate::update::Update, String>>,
    pub update_busy: bool,
    /// since when the refresh, create, ICS add and update buttons are busy (busy_watchdog)
    pub busy_t: [Option<Instant>; 4],
    /// Work IQ found on this PC (else ICS-only mode)
    pub has_workiq: bool,
    /// event whose invitation the worker is reading for its join link (detail sheet)
    pub link_pending: Option<String>,
    /// counts the openings of the create and ICS forms (their `session`)
    pub form_seq: u64,
    /// answers sent and not back yet (2.0.7): one per meeting, kept across redraws and syncs
    pub rsvp_pending: Vec<RsvpPending>,
    pub rsvp_seq: u64,
    /// Windows animations are off (SPI_GETCLIENTAREAANIMATION): a static mark, no spinning
    pub reduce_motion: bool,
    /// 2.0.12: the IME composition of the focused text box
    pub ime: crate::ime::Ime,
}

/// ICS sheet state; `hosts` caches each feed's host (the URL is decrypted once, never shown)
#[derive(Default)]
pub struct IcsForm { pub url: String, pub name: String, pub color: String, pub busy: bool, pub error: Option<String>, pub hosts: Vec<(String, String)>, pub scroll: f32, pub session: u64 }

pub const FOOTER: f32 = 32.0;

impl App {
    pub fn new(cache: Cache, source: &'static str, st: Settings, dark: bool) -> App {
        let tr = tr(&st.language);
        let mica = st.mica;
        let pinned = st.is_pinned;
        let mut a = App {
            cache, source, tr, dark, mica, vis: vec![], sel: Local::now().date_naive(), view: View::Day, query: String::new(),
            search_focus: false, scroll: 0.0, scroll_target: 0.0, detail: None, detail_t0: Instant::now(), slots_open: false,
            slots_t0: Instant::now(), slot_week: false, toast: None, toast_life: TOAST_S, now_override: None, started: Instant::now(), syncing: false,
            pinned, w: st.window_width.unwrap_or(460) as f32, h: st.window_height.unwrap_or(760) as f32, st,
            no_anim: false, ring_split: false, data_ver: 0, empty_day: std::cell::Cell::new(None),
            pop: Pop::None, pop_t0: Instant::now(), menu: 0, month_view: Local::now().date_naive(), month_for_create: false,
            form: CreateForm { title: String::new(), date: Local::now().date_naive(), start: "09:00".into(), end: "09:30".into(), all_day: false, teams: true, attendees: String::new(), location: String::new(), error: None, busy: false, session: 0 }, form_seq: 0,
            focus: Field::None, capturing_hotkey: false, hotkey_ok: true, tip: None, version: env!("CARGO_PKG_VERSION"), quit: false, sync_failed: false, want_sync: None, ics: IcsForm::default(), update: None, update_busy: false, busy_t: [None; 4], has_workiq: true, link_pending: None,
            rsvp_pending: vec![], rsvp_seq: 0, reduce_motion: false, ime: crate::ime::Ime::default(),
        };
        // a failure the worker saved in cache.json (2.0.10) is still the state at the next start
        a.sync_failed = a.cache.sync_failed;
        a.refresh_visible();
        a
    }
    pub fn now(&self) -> DateTime<Local> { self.now_override.unwrap_or_else(Local::now) }
    pub fn th(&self) -> Theme { theme(self.dark) }
    pub fn refresh_visible(&mut self) { self.vis = layout::visible_in(&self.cache.events, &self.st, &self.cache.calendars); self.data_ver += 1; }
    /// What decides the body's size: day, view and search (a new one means a new height)
    pub fn layout_sig(&self) -> u64 { self.key(("layout", self.sel, self.view == View::Agenda, self.query.trim().to_string())) }
    pub fn ek(&self, i: usize) -> EvKey { self.cache.events.get(i).map(|e| EvKey(e.id.clone(), e.s)).unwrap_or(EvKey(String::new(), 0)) }
    /// The event an action names, in the cache of now (None: it is gone, or cancelled since)
    pub fn find(&self, k: &EvKey) -> Option<usize> {
        if k.0.is_empty() { return None; }
        let live = |e: &&Event| !e.is_cancelled;
        self.cache.events.iter().position(|e| e.id == k.0 && e.s == k.1 && live(&e)).or_else(|| self.cache.events.iter().position(|e| e.id == k.0 && live(&e)))
    }
    /// The meeting an action button was drawn for, at the start it had then (Join, Chat, an
    /// answer): a meeting moved since gets no action from the old button
    pub fn find_exact(&self, k: &EvKey) -> Option<usize> {
        if k.0.is_empty() { return None; }
        self.cache.events.iter().position(|e| e.id == k.0 && e.s == k.1 && !e.is_cancelled)
    }
    pub fn set_cache(&mut self, mut c: Cache) {
        // settings.json unreadable: its defaults have no feed and prove nothing
        if !crate::model::settings_read_only() { crate::model::reconcile_feeds(&mut c, &self.st.ics_feeds); }
        c.finalize();
        let keep = self.detail.and_then(|i| self.cache.events.get(i)).map(|e| e.id.clone());
        self.cache = c;
        // the sheet stays on its meeting, and closes when the meeting left or was cancelled
        self.detail = keep.and_then(|id| self.cache.events.iter().position(|e| e.id == id && !e.is_cancelled));
        // an answer on its way stays with its meeting (moved or not), and goes when it left
        let pending = std::mem::take(&mut self.rsvp_pending);
        self.rsvp_pending = pending.into_iter().filter(|p| self.find(&p.key).is_some()).collect();
        self.refresh_visible();
    }
    pub fn initial_scroll(&mut self) {
        let now = self.now();
        // the Agenda is a list: an hour offset has no meaning there, start at the top
        let y = if self.view == View::Agenda { 0.0 } else if self.sel == now.date_naive() { ((now.hour() as f32) - 1.0).max(0.0) * 60.0 } else { 8.0 * 60.0 };
        self.scroll = y; self.scroll_target = y;
    }
    /// Reopen after a real absence: today, the current hour, no leftover search. The view (Day or
    /// Agenda) is a preference and stays.
    pub fn reopen_fresh(&mut self) {
        // nothing of the last visit stays open (sheet, slots, popovers, menus, forms)
        self.detail = None;
        self.slots_open = false;
        self.pop = Pop::None;
        self.menu = 0;
        self.month_for_create = false;
        self.capturing_hotkey = false;
        self.focus = Field::None;
        self.link_pending = None;
        self.sel = self.now().date_naive();
        self.month_view = self.sel;
        self.query.clear();
        self.search_focus = false;
        self.initial_scroll();
    }
    pub fn select(&mut self, d: NaiveDate) {
        self.sel = d;
        self.initial_scroll();
    }
    pub fn toast(&mut self, s: &str) { self.toast = Some((s.to_string(), Instant::now())); self.toast_life = TOAST_S; }
    /// A message that says what went wrong and what to do (an answer not sent): longer on screen
    /// A menu or panel of the header is open: no header tooltip, it would sit behind it (2.0.14)
    pub fn tips_blocked(&self) -> bool { self.pop != Pop::None || self.slots_open || self.menu != 0 }
    pub fn toast_long(&mut self, s: &str) { self.toast(s); self.toast_life = ANSWER_TOAST_S; }
    /// Is the toast on screen at `now`?
    pub fn toast_live_at(&self, now: Instant) -> bool { self.toast.as_ref().map(|(_, t0)| now.saturating_duration_since(*t0).as_secs_f32() < self.toast_life).unwrap_or(false) }
    fn toast_live(&self) -> bool { self.toast_live_at(Instant::now()) }

    /// "Données du 09:42, incomplètes" when the data behind free slots is doubtful: last sync
    /// failed, partial (a page, a calendar or an ICS feed missing) or older than 15 minutes.
    /// Rule of the ics-calendar plugin: a failed feed must never pass for free time.
    pub fn data_note(&self) -> Option<String> { self.data_note_in(&self.tr) }
    /// data_note in the language `tr` (the copied text uses the outbound one)
    fn data_note_in(&self, tr: &Tr) -> Option<String> {
        let now = self.now();
        let synced = self.cache.synced_local();
        let partial = self.cache.last_error.as_deref().map(|e| !e.is_empty()).unwrap_or(false);
        if let Some(d) = self.uncovered_slot_date() { return Some(Tr::fill(tr.x.not_synced, tr.date_short(d))); }
        if !self.data_doubtful() { return None; }
        let when = match synced {
            Some(s) if s.date_naive() == now.date_naive() => layout::hm(s),
            Some(s) => format!("{} {}", tr.date_short(s.date_naive()), layout::hm(s)),
            None => "-".into(),
        };
        Some(tr.data_note_text(&when, self.sync_failed, partial))
    }

    /// The warning bar under the week strip: Work IQ codes and ICS feed codes as sentences in
    /// the UI language (the codes themselves stay in the log)
    pub fn error_bar_text(&self) -> Option<String> {
        let raw = self.cache.last_error.as_deref().filter(|e| !e.is_empty())?;
        let x = self.tr.x;
        let mut parts: Vec<String> = vec![];
        for p in raw.split(" | ") {
            // codes only; anything else (an error text kept by an older version) is never shown
            let t = if p == "no-source" { self.tr.s.no_source_notice.to_string() }
                else if p.starts_with("workiq:pages:") { x.workiq_partial.to_string() }
                else if p.starts_with("workiq:") { x.workiq_failed.to_string() }
                else if let Some((who, code)) = p.rsplit_once(": ").filter(|(who, code)| self.is_feed_label(who) && known_ics_code(code)) { format!("{who}{}{}", self.tr.colon(), self.ics_error_text(code)) }
                else { x.sync_incomplete.to_string() };
            if !parts.contains(&t) { parts.push(t); }
        }
        Some(parts.join(" | "))
    }

    /// "Name" or "Name (host)" of a feed in the settings (how feeds.rs names a failed feed)
    fn is_feed_label(&self, who: &str) -> bool {
        self.st.ics_feeds.iter().any(|f| {
            let n = crate::feeds::calendar_of(f).name;
            who == n || who.strip_prefix(n.as_str()).and_then(|r| r.strip_prefix(" (")).and_then(|r| r.strip_suffix(')')).map(crate::ics::host_ok).unwrap_or(false)
        })
    }

    /// A request was just sent: its own BUSY_LIMIT starts now (an earlier request's clock,
    /// sampled by the 1 s tick, never carries over to it)
    pub fn sent(&mut self, k: usize) { self.busy_t[k] = Some(Instant::now()); }
    /// 2.0.8: each answer sent gets its own number; its reply names it back
    pub fn rsvp_next_seq(&mut self) -> u64 { self.rsvp_seq += 1; self.rsvp_seq }
    /// The answer on its way for this meeting (event id), if any
    pub fn rsvp_waiting(&self, id: &str) -> Option<&RsvpPending> { self.rsvp_pending.iter().find(|p| p.key.0 == id) }
    /// An answer was sent for this meeting
    pub fn rsvp_begin(&mut self, key: EvKey, verb: &'static str, now: Instant, seq: u64) {
        self.rsvp_end(&key.0);
        self.rsvp_pending.push(RsvpPending { key, verb, t0: now, told: false, seq });
    }
    /// Its answer came back (or failed)
    pub fn rsvp_end(&mut self, id: &str) { self.rsvp_pending.retain(|p| p.key.0 != id); }
    /// The 1 s check of the answers on their way: the toast to show, if any. After RSVP_TIMEOUT
    /// "still waiting" (once, the buttons stay locked); after BUSY_LIMIT the buttons are free
    /// again with "not confirmed" (a worker that never replies: the answer may have gone out).
    pub fn rsvp_watchdog(&mut self, now: Instant) -> Option<&'static str> {
        let age = |p: &RsvpPending| now.saturating_duration_since(p.t0);
        let n = self.rsvp_pending.len();
        self.rsvp_pending.retain(|p| age(p) <= BUSY_LIMIT);
        if self.rsvp_pending.len() != n { return Some(self.tr.x.rsvp_unconfirmed); }
        let mut say = false;
        for p in self.rsvp_pending.iter_mut().filter(|p| !p.told && age(p) > RSVP_TIMEOUT) { p.told = true; say = true; }
        say.then_some(self.tr.x.rsvp_still_waiting)
    }
    /// Changes when a ring appears or goes (an answer sent, its 250 ms passed, its reply): a
    /// frame drawn with another phase is out of date, the same phase only needs the ring turned
    pub fn ring_phase(&self, now: Instant) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ self.rsvp_pending.len() as u64;
        for p in &self.rsvp_pending {
            let on = now.saturating_duration_since(p.t0) >= RSVP_RING_AFTER;
            h = (h ^ (p.seq.wrapping_mul(2) + on as u64)).wrapping_mul(0x100_0000_01b3);
        }
        h
    }
    /// 2.0.9: an answer ring is on screen, or will be once RSVP_RING_AFTER passes: the detail
    /// sheet shows a meeting whose answer is on its way (the ring timer runs only then)
    pub fn ring_on_screen(&self) -> bool {
        self.detail.and_then(|i| self.cache.events.get(i)).map(|e| self.rsvp_waiting(&e.id).is_some()).unwrap_or(false)
    }
    /// The button of this meeting that shows the ring now (only once RSVP_RING_AFTER passed)
    pub fn rsvp_ring(&self, id: &str, now: Instant) -> Option<&'static str> {
        self.rsvp_waiting(id).filter(|p| now.saturating_duration_since(p.t0) >= RSVP_RING_AFTER).map(|p| p.verb)
    }
    /// A request the sync thread accepted but never answered (its answer lost, the thread
    /// stuck) frees its button after BUSY_LIMIT: the refresh, ICS add or update check can be
    /// tried again. A late answer is still applied. True when one was freed. A meeting being
    /// created is never freed: a slow worker may still send it, and a second Create would invite
    /// everyone twice. Its form can be closed, and a new form is a new request.
    pub fn busy_watchdog(&mut self, now: Instant) -> bool {
        let mut freed = false;
        let flags = [self.syncing, self.form.busy, self.ics.busy, self.update_busy];
        for (k, busy) in flags.into_iter().enumerate() {
            if !busy { self.busy_t[k] = None; continue; }
            if k == 1 { continue; }
            let t = *self.busy_t[k].get_or_insert(now);
            if now.saturating_duration_since(t) <= BUSY_LIMIT { continue; }
            self.busy_t[k] = None;
            freed = true;
            match k {
                0 => { self.syncing = false; self.sync_failed = true; }
                2 => self.ics.busy = false,
                _ => self.update_busy = false,
            }
        }
        if freed { crate::model::log("[ui] a request got no answer in 10 min: its button is free again"); }
        freed
    }

    /// May the tray tooltip say "Clear for today"? Only on data known for today that is neither
    /// old nor partial (the same rules as the "Data from ..." note)
    pub fn tip_trusted(&self) -> bool { self.today_known() && !self.data_doubtful() }

    /// The last sync failed, was partial, or is older than three sync periods (15 min at least)
    fn data_doubtful(&self) -> bool {
        let partial = self.cache.last_error.as_deref().map(|e| !e.is_empty()).unwrap_or(false);
        let stale_after = (self.st.sync_interval_minutes.max(1) as i64 * 3).max(15);
        let stale = self.cache.synced_local().map(|s| (self.now() - s).num_minutes() > stale_after).unwrap_or(true);
        stale || partial || self.sync_failed
    }

    /// Is today known for every calendar the day relies on, after a sync that did not fail?
    pub fn today_known(&self) -> bool {
        let ids = layout::slot_calendars(&self.st, &self.cache.calendars);
        let d = self.now().date_naive();
        !self.sync_failed && !ids.is_empty() && ids.iter().all(|c| self.cache.is_covered(c, d))
    }

    /// First date free slots would show that is not known for every calendar they rely on
    /// (None: all known). The dates are exactly the ones `free_slots` evaluates; no calendar to
    /// rely on (nothing synced yet) means unknown.
    pub fn uncovered_slot_date(&self) -> Option<NaiveDate> {
        let dates = layout::slot_dates(&self.st, self.sel, self.slot_week, self.now());
        let ids = layout::slot_calendars(&self.st, &self.cache.calendars);
        if ids.is_empty() { return dates.first().copied(); }
        dates.into_iter().find(|d| ids.iter().any(|c| !self.cache.is_covered(c, *d)))
    }

    /// Free slots over the calendars the day view shows (an empty choice = the default
    /// calendar only, like the flyout); nothing when the dates were never synced
    /// Text sent to other people: in the UI language once a native speaker approved it (i18n::OUTBOUND)
    fn tr_out(&self) -> Tr { crate::i18n::tr_outbound(self.tr.lang) }
    /// The panel shows the text as it will be copied
    pub fn slots(&self) -> (usize, String) {
        let out = self.tr_out();
        if let Some(d) = self.uncovered_slot_date() { return (0, Tr::fill(out.x.not_synced, out.date_short(d))); }
        let mut st = self.st.clone();
        st.enabled_calendar_ids = layout::enabled_ids(&self.st, &self.cache.calendars);
        layout::free_slots(&self.cache.events, &st, self.sel, self.slot_week, self.now(), &out)
    }

    /// Text put on the clipboard by "Copy free slots" (with the data note when doubtful)
    pub fn slots_copy_text(&self) -> String {
        let text = self.slots().1;
        match self.data_note_in(&self.tr_out()) { Some(n) if !text.contains(&n) => format!("{text}\n({n})"), _ => text }
    }

    fn anim(&self, t0: Instant, ms: f32) -> f32 {
        if self.no_anim { return 1.0; }
        let t = (t0.elapsed().as_secs_f32() * 1000.0 / ms).clamp(0.0, 1.0);
        // cubic-bezier(0.23, 1, 0.32, 1) is close to easeOutQuint
        1.0 - (1.0 - t).powi(5)
    }

    /// Overlays (sheet, popover, toast) are drawn in one immediate pass; otherwise the window
    /// is split in a base layer (chrome) and a scrolled content surface moved by DirectComposition.
    pub fn overlay_active(&self) -> bool {
        self.detail.is_some() || self.slots_open || self.pop != Pop::None || self.toast_live()
    }

    fn body_model(&self) -> Body {
        #[cfg(test)]
        BODY_BUILDS.with(|c| c.set(c.get() + 1));
        let searching = !self.query.trim().is_empty();
        if self.view == View::Day && !searching {
            let (all_day, placed) = layout::day_layout(&self.cache.events, &self.vis, self.sel);
            Body::Day(all_day, placed)
        } else {
            let groups = if searching { layout::search(&self.cache.events, &self.vis, &self.query) } else { layout::agenda(&self.cache.events, &self.vis, self.sel) };
            Body::List(groups, if searching { self.tr.no_results } else { self.tr.no_events_agenda })
        }
    }

    pub fn body_height(&self, body: &Body) -> f32 {
        match body {
            Body::Day(..) => 8.0 + 1440.0 + 16.0,
            Body::List(groups, _) => {
                let mut y: f32 = 8.0;
                for (_, list) in groups {
                    y += 18.0 + 4.0 + 1.0 + 6.0;
                    for &i in list {
                        y += agenda_row_h(&self.cache.events[i]) + 4.0;
                    }
                    y += 10.0;
                }
                (y + 16.0).max(80.0)
            }
        }
    }

    /// Everything above the scrolled body. Returns the body top.
    fn chrome(&self, g: &Gfx, f: &mut Frame, t: &Theme, body: &Body) -> f32 {
        let w = self.w;
        let mut y = 0.0;
        self.topbar(g, f, t, w);
        y += 40.0;
        self.search(g, f, t, w, y);
        y += 40.0;
        self.controls(g, f, t, w, y);
        y += 38.0;
        y = self.week(g, f, t, w, y);
        let now = self.now();
        if self.query.trim().is_empty() {
            if let Some(n) = layout::next_meeting(&self.cache.events, &self.vis, now.timestamp()) {
                y = self.next_pill(g, f, t, w, y, &n);
            }
        }
        if let Some(err) = self.error_bar_text() {
            let err = err.as_str();
            y += 8.0;
            g.fill_rr(12.0, y, w - 24.0, 28.0, 7.0, Color::rgba(230, 188, 60, 0.14));
            g.stroke_rr(12.0, y, w - 24.0, 28.0, 7.0, Color::rgba(230, 188, 60, 0.35), 1.0);
            g.text(err, 11.5, 400, 22.0, y, w - 44.0, 28.0, t.ink, Align::Left);
            y += 28.0;
        }
        if let Body::Day(all_day, _) = body { if !all_day.is_empty() { y = self.all_day(g, f, t, w, y, all_day); } }
        self.header_tip(g, f, t);
        y
    }

    fn body(&self, g: &Gfx, f: &mut Frame, t: &Theme, top: f32, bottom: f32, body: &Body, scroll: f32, bar: bool) {
        let now = self.now();
        let today = now.date_naive();
        match body {
            Body::Day(all_day, placed) => self.timeline(g, f, t, self.w, top, bottom, placed, !all_day.is_empty(), today, now, scroll, bar),
            Body::List(groups, empty) => self.agenda(g, f, t, self.w, top, bottom, groups, today, empty, scroll, bar),
        }
    }

    fn bg(&self, t: &Theme) -> Color { if self.mica { t.bg.with_alpha(if t.dark { 0.80 } else { 0.84 }) } else { t.bg } }

    /// Full immediate frame (snapshots, overlays, and the comparison mode)
    fn paint_bg(&self, g: &Gfx, t: &Theme) {
        g.clear(self.bg(t));
        if self.st.backdrop {
            let p = crate::model::own_dir().join("backdrop.png");
            if p.exists() { g.backdrop(&p, self.w, self.h, g.dpi(), backdrop_opacity(t.dark), self.bg(t)); }
        }
    }

    pub fn draw(&self, g: &Gfx, f: &mut Frame) {
        g.set_locale(self.tr.lang);
        let t = self.th();
        self.paint_bg(g, &t);
        if crate::gfx::dbg("clear") { return; }
        let body = self.body_model();
        let top = self.chrome(g, f, &t, &body);
        self.body(g, f, &t, top, self.h - FOOTER, &body, self.scroll, true);
        self.footer(g, f, &t, self.w, self.h);
        self.overlays(g, f, &t);
    }

    /// Base layer only: background + chrome + footer. Returns (body top, body bottom, body height).
    pub fn draw_base(&self, g: &Gfx, f: &mut Frame) -> (f32, f32, f32) {
        g.set_locale(self.tr.lang);
        let t = self.th();
        self.paint_bg(g, &t);
        // clear-only floor (FCR_DBG=clear): the same exe drawing a plain colour, layered too
        if crate::gfx::dbg("clear") { f.hit(0.0, 0.0, self.w, self.h, Act::Swallow); return (40.0, self.h - FOOTER, 1.0); }
        let body = self.body_model();
        let top = self.chrome(g, f, &t, &body);
        self.footer(g, f, &t, self.w, self.h);
        (top, self.h - FOOTER, self.body_height(&body))
    }

    /// Window of the scrolled content kept in the surface: three screens around the viewport,
    /// so a long agenda never allocates a giant bitmap. Returns (s0, height).
    pub fn content_window(content_h: f32, view_h: f32, scroll: f32, cur_s0: Option<f32>) -> (f32, f32) {
        let hgt = content_h.min(view_h * 3.0).max(1.0);
        let max_s0 = (content_h - hgt).max(0.0);
        if let Some(s0) = cur_s0 { if scroll >= s0 && scroll + view_h <= s0 + hgt && s0 <= max_s0 { return (s0, hgt); } }
        (((scroll - view_h).max(0.0)).min(max_s0).floor(), hgt)
    }

    /// Scrolled content from s0, transparent background, `hgt` tall.
    pub fn draw_content(&self, g: &Gfx, f: &mut Frame, s0: f32, hgt: f32) -> f32 {
        if crate::gfx::dbg("clear") { return 1.0; }
        g.set_locale(self.tr.lang);
        let t = self.th();
        let body = self.body_model();
        let ch = self.body_height(&body);
        g.clip(0.0, 0.0, self.w, hgt);
        self.body(g, f, &t, -s0, hgt, &body, 0.0, false);
        g.unclip();
        ch
    }

    fn key<T: std::hash::Hash>(&self, extra: T) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.sel, self.view == View::Day, &self.query, self.dark, self.mica, self.data_ver, (self.w * 4.0) as u32, self.st.backdrop).hash(&mut h);
        let now = self.now();
        (now.date_naive(), now.hour(), now.minute()).hash(&mut h);
        extra.hash(&mut h);
        h.finish()
    }
    pub fn content_key<T: std::hash::Hash>(&self, extra: T) -> u64 { self.key(("content", extra)) }
    /// Part of the content key: an empty day draws its "No events" message at the top of the
    /// visible part, so the layer is redrawn when it scrolls; a day with events is only moved
    pub fn content_scroll_key(&self) -> i64 {
        // whether the body is an empty day: known once per day, view, search and data (never
        // rebuilt on every scroll frame)
        let k = self.key(("empty-day", self.sel, self.view == View::Day, self.query.trim(), self.data_ver));
        let empty = match self.empty_day.get() {
            Some((at, e)) if at == k => e,
            _ => { let e = matches!(self.body_model(), Body::Day(a, p) if a.is_empty() && p.is_empty()); self.empty_day.set(Some((k, e))); e }
        };
        if empty { (self.scroll * 4.0) as i64 } else { -1 }
    }
    /// The tooltip of a header element
    pub fn tip_text(&self, a: &Act) -> Option<&'static str> {
        let s = self.tr.s;
        Some(match a {
            Act::BeginDrag => self.tr.x.move_hint,
            Act::Pin => s.pin_title,
            Act::Refresh => s.refresh_title,
            Act::Settings => s.settings,
            Act::Calendars => s.calendars,
            Act::FreeSlots => s.free_slots_title,
            _ => return None,
        })
    }

    /// 2.0.13: the tooltip of the header element the pointer rests on, under it, kept inside the
    /// window (drawn last in the chrome, over the search box)
    fn header_tip(&self, g: &Gfx, f: &Frame, t: &Theme) {
        let Some(a) = &self.tip else { return };
        let Some(msg) = self.tip_text(a) else { return };
        let Some((r, _)) = f.hits.iter().rev().find(|(r, x)| x == a && r.y < 40.0) else { return };
        let tw = g.measure(msg, 12.0, 400).min(self.w - 24.0) + 16.0;
        // under the brand for the handle, centred under a button; inside the search box's edges
        let x = if *a == Act::BeginDrag { 16.0f32.min((self.w - 12.0 - tw).max(12.0)) } else { (r.x + r.w / 2.0 - tw / 2.0).clamp(12.0, (self.w - 12.0 - tw).max(12.0)) };
        let y = 37.0;
        g.shadow(x, y, tw, 26.0, 6.0, t.shadow, 8.0, 4.0);
        // lighter than the search box on the dark theme, so the two never merge
        g.fill_rr(x, y, tw, 26.0, 6.0, if self.dark { Color::hex(0x38383E) } else { t.popover });
        g.stroke_rr(x, y, tw, 26.0, 6.0, t.border_strong, 1.0);
        g.text(msg, 12.0, 400, x + 8.0, y, tw - 16.0, 26.0, t.ink, Align::Left);
    }

    pub fn base_key(&self, hover: Option<usize>) -> u64 {
        let caret = self.search_focus && (self.started.elapsed().as_millis() / 530) % 2 == 0;
        let spin = if self.syncing { self.started.elapsed().as_millis() / 8 } else { 0 };
        self.key(("base", hover, self.tip.as_ref().and_then(|a| self.tip_text(a)), self.hotkey_ok, self.search_focus, caret, spin, self.syncing, self.pinned, self.cache.last_error.is_some(), (self.slots_open, self.has_workiq), (&self.ime.preedit, self.ime.cursor)))
    }

    fn overlays(&self, g: &Gfx, f: &mut Frame, t: &Theme) {
        let (w, h) = (self.w, self.h);
        if self.slots_open { self.slots_popover(g, f, t, w); }
        match self.pop {
            Pop::Calendars => self.calendars_popover(g, f, t, w),
            Pop::Settings => self.settings_popover(g, f, t, w),
            Pop::Month => self.month_popover(g, f, t),
            Pop::Create => self.create_sheet(g, f, t, w, h),
            Pop::Ics => self.ics_sheet(g, f, t, w, h),
            Pop::None => {}
        }
        if let Some(i) = self.detail { self.detail_sheet(g, f, t, w, h, i); }
        if let Some((msg, t0)) = &self.toast {
            let age = t0.elapsed().as_secs_f32();
            let life = self.toast_life;
            if age < life {
                let a = if age < 0.15 { age / 0.15 } else if age > life - 0.3 { (life - age) / 0.3 } else { 1.0 };
                // 2.0.10: one line when it fits, otherwise wrapped over the flyout's width
                let lines = toast_lines(g, msg, w);
                let room = w - 2.0 * 12.0 - 24.0;
                let (tw, th) = if lines <= 1 { (g.measure(msg, 12.0, 500) + 24.0, 32.0) } else { (room + 24.0, 16.0 + TOAST_LINE_H * lines as f32) };
                let tx = (w - tw) / 2.0;
                let ty = h - FOOTER - 44.0 - (th - 32.0);
                g.shadow(tx, ty, tw, th, 8.0, t.shadow.with_alpha(a), 10.0, 6.0);
                g.fill_rr(tx, ty, tw, th, 8.0, t.popover.with_alpha(a));
                g.stroke_rr(tx, ty, tw, th, 8.0, t.border_strong.with_alpha(a), 1.0);
                if lines <= 1 { g.text(msg, 12.0, 500, tx, ty, tw, th, t.ink.with_alpha(a), Align::Center); }
                else { g.text_center_wrap(msg, 12.0, 500, tx + 12.0, ty, room, th, t.ink.with_alpha(a)); }
                f.animating = true;
            }
        }
    }

    fn icon_btn(&self, g: &Gfx, f: &mut Frame, t: &Theme, x: f32, y: f32, icon: &str, act: Act, pressed: bool) {
        let hov = f.hov(x, y, 28.0, 28.0);
        if pressed { g.fill_rr(x, y, 28.0, 28.0, 6.0, t.accent_soft); }
        else if hov { g.fill_rr(x, y, 28.0, 28.0, 6.0, t.surface_hover); }
        let c = if pressed { t.accent } else if hov { t.ink } else { t.ink2 };
        let rot = icon == "refresh" && self.syncing;
        if rot {
            let ang = self.started.elapsed().as_secs_f32() * 360.0 / 0.65;
            unsafe {
                let m = windows_numerics::Matrix3x2::rotation_around(ang, windows_numerics::Vector2 { x: x + 14.0, y: y + 14.0 });
                g.dc.SetTransform(&m);
            }
            f.animating = true;
        }
        g.icon(icon, x + 6.0, y + 6.0, 16.0, c, 1.7);
        if rot { unsafe { g.dc.SetTransform(&windows_numerics::Matrix3x2::identity()); } }
        f.hit(x, y, 28.0, 28.0, act);
    }

    fn topbar(&self, g: &Gfx, f: &mut Frame, t: &Theme, w: f32) {
        g.icon("brand", 12.0, 11.0, 18.0, t.ink, 1.6);
        g.icon("bolt", 12.0, 11.0, 18.0, t.accent, 0.0);
        let nw = g.text("FlashCal", 14.0, 600, 38.0, 0.0, 120.0, 40.0, t.ink, Align::Left);
        // drag handle: the header from the brand to the first button moves the window, pinned
        // or not (2.0.13, issue #2: only the brand of a pinned window did, with a hand cursor)
        let first_btn = w - 12.0 - 28.0 - 4.0 * 32.0;
        f.hit(6.0, 2.0, (first_btn - 4.0 - 6.0).max(0.0), 36.0, Act::BeginDrag);
        let dot = if self.syncing { t.accent } else if self.cache.last_error.is_some() { t.danger } else { t.ok };
        g.circle(38.0 + nw + 8.0 + 3.5, 20.0, 3.5, dot.with_alpha(0.9));
        let mut x = w - 12.0 - 28.0;
        let y = 6.0;
        self.icon_btn(g, f, t, x, y, "gear", Act::Settings, self.pop == Pop::Settings); x -= 32.0;
        self.icon_btn(g, f, t, x, y, "pin", Act::Pin, self.pinned); x -= 32.0;
        self.icon_btn(g, f, t, x, y, "refresh", Act::Refresh, false); x -= 32.0;
        self.icon_btn(g, f, t, x, y, "layers", Act::Calendars, self.pop == Pop::Calendars); x -= 32.0;
        self.icon_btn(g, f, t, x, y, "clock", Act::FreeSlots, self.slots_open);
    }

    fn search(&self, g: &Gfx, f: &mut Frame, t: &Theme, w: f32, y: f32) {
        let (x, bw) = (12.0, w - 24.0);
        g.fill_rr(x, y, bw, 32.0, 8.0, t.surface);
        g.stroke_rr(x, y, bw, 32.0, 8.0, if self.search_focus { t.accent } else { t.border }, 1.0);
        g.icon("search", x + 10.0, y + 8.5, 15.0, t.muted, 1.8);
        let tx = x + 10.0 + 15.0 + 8.0 + 3.0;
        let tw = bw - (tx - x) - 34.0;
        f.hit(x, y, bw, 32.0, Act::SearchFocus);
        let pre = if self.search_focus { self.ime.preedit.as_str() } else { "" };
        if self.query.is_empty() && pre.is_empty() {
            g.text(self.tr.search, 12.5, 400, tx, y, tw, 32.0, t.muted, Align::Left);
            if self.search_focus { self.caret(g, t, tx, y); f.caret = Some((tx, y + 9.0)); }
        } else if !pre.is_empty() {
            // 2.0.12: the text being composed by the IME, underlined after what was typed
            self.edit_text(g, f, t, tx, y, tw, &self.query, pre, false);
        } else {
            let qw = g.text(&self.query, 12.5, 400, tx, y, tw, 32.0, t.ink, Align::Left);
            if self.search_focus { self.caret(g, t, tx + qw + 1.0, y); f.caret = Some((tx + qw + 1.0, y + 9.0)); }
            let cx = x + bw - 6.0 - 20.0;
            let hov = f.hov(cx, y + 6.0, 20.0, 20.0);
            if hov { g.fill_rr(cx, y + 6.0, 20.0, 20.0, 4.0, t.surface_hover); }
            g.icon("close", cx + 3.5, y + 9.5, 13.0, if hov { t.ink } else { t.muted }, 2.0);
            f.hit(cx, y + 6.0, 20.0, 20.0, Act::SearchClear);
        }
    }
    /// The text box that has the keyboard (Field::None = the search box), None when no box
    /// does: the IME is on only then (main.rs)
    pub fn ime_target(&self) -> Option<Field> {
        if self.capturing_hotkey { return None; }
        let form = match self.pop { Pop::Create => !matches!(self.focus, Field::None | Field::IcsUrl | Field::IcsName), Pop::Ics => matches!(self.focus, Field::IcsUrl | Field::IcsName), _ => false };
        if form { Some(self.focus) } else if self.search_focus { Some(Field::None) } else { None }
    }
    /// A focused box's value and the IME preedit after it (underlined), the caret in the
    /// preedit; `tail`: keep the end visible when too long (the form fields)
    #[allow(clippy::too_many_arguments)]
    fn edit_text(&self, g: &Gfx, f: &mut Frame, t: &Theme, x: f32, y: f32, tw: f32, value: &str, pre: &str, tail: bool) {
        let full = format!("{value}{pre}");
        let fw = g.measure(&full, 12.5, 400);
        let shown: String = if tail && fw > tw {
            let mut s: Vec<char> = full.chars().collect();
            while !s.is_empty() && g.measure(&s.iter().collect::<String>(), 12.5, 400) > tw - 4.0 { s.remove(0); }
            s.into_iter().collect()
        } else { full.clone() };
        // the part cut off on the left (0 when nothing was cut)
        let off = if shown.len() < full.len() { fw - g.measure(&shown, 12.5, 400) } else { 0.0 };
        g.text(&shown, 12.5, 400, x, y, tw, 32.0, t.ink, Align::Left);
        let a = (g.measure(value, 12.5, 400) - off).clamp(0.0, tw);
        let b = (fw - off).clamp(0.0, tw);
        if !pre.is_empty() && b > a { g.fill_rect(x + a, y + 23.0, b - a, 1.0, t.ink); }
        let cx = x + (g.measure(&format!("{value}{}", self.ime.before_cursor()), 12.5, 400) - off).clamp(0.0, tw) + 1.0;
        self.caret(g, t, cx, y);
        f.caret = Some((cx, y + 9.0));
    }
    fn caret(&self, g: &Gfx, t: &Theme, x: f32, y: f32) {
        let on = self.no_anim || (self.started.elapsed().as_millis() / 530) % 2 == 0;
        if on { g.fill_rect(x, y + 9.0, 1.0, 14.0, t.ink); }
    }

    fn controls(&self, g: &Gfx, f: &mut Frame, t: &Theme, w: f32, y: f32) {
        let label = self.tr.date_long(self.sel);
        let lw = g.measure(&label, 15.0, 600);
        let bw = 4.0 + lw + 6.0 + 14.0 + 8.0;
        if f.hov(12.0, y, bw, 30.0) { g.fill_rr(12.0, y, bw, 30.0, 6.0, t.surface_hover); }
        g.text(&label, 15.0, 600, 16.0, y, lw + 2.0, 30.0, t.ink, Align::Left);
        g.icon("down", 16.0 + lw + 6.0, y + 8.0, 14.0, t.ink, 2.0);
        f.hit(12.0, y, bw, 30.0, Act::DatePicker);
        let today = self.now().date_naive();
        if self.sel != today {
            let tx = 12.0 + bw + 6.0;
            let tw = g.measure(self.tr.today, 11.5, 500) + 16.0;
            let hov = f.hov(tx, y + 3.0, tw, 24.0);
            g.fill_rr(tx, y + 3.0, tw, 24.0, 6.0, if hov { t.surface_hover } else { t.surface });
            g.stroke_rr(tx, y + 3.0, tw, 24.0, 6.0, t.border_strong, 1.0);
            g.text(self.tr.today, 11.5, 500, tx, y + 3.0, tw, 24.0, t.accent, Align::Center);
            f.hit(tx, y + 3.0, tw, 24.0, Act::Today);
        }
        // add button
        let ax = w - 12.0 - 28.0;
        let hov = f.hov(ax, y + 1.0, 28.0, 28.0);
        g.fill_rr(ax, y + 1.0, 28.0, 28.0, 7.0, if hov { t.accent_solid_hover } else { t.accent_solid });
        g.icon("plus", ax + 6.5, y + 7.5, 15.0, Color::hex(0xFFFFFF), 2.2);
        f.hit(ax, y + 1.0, 28.0, 28.0, Act::Add);
        // segmented
        let w1 = g.measure(self.tr.day, 12.0, 600) + 20.0;
        let w2 = g.measure(self.tr.agenda, 12.0, 600) + 20.0;
        let sw = w1 + w2 + 6.0;
        let sx = ax - 6.0 - sw;
        g.fill_rr(sx, y + 1.0, sw, 30.0 - 2.0, 7.0, t.surface);
        g.stroke_rr(sx, y + 1.0, sw, 28.0, 7.0, t.border, 1.0);
        for (i, (lbl, bwid, act, active)) in [(self.tr.day, w1, Act::ViewDay, self.view == View::Day), (self.tr.agenda, w2, Act::ViewAgenda, self.view == View::Agenda)].into_iter().enumerate() {
            let bx = sx + 3.0 + if i == 0 { 0.0 } else { w1 };
            let by = y + 3.0;
            let hov = f.hov(bx, by, bwid, 24.0);
            if active { g.fill_rr(bx, by, bwid, 24.0, 5.0, t.seg_active); }
            else if hov { g.fill_rr(bx, by, bwid, 24.0, 5.0, t.surface_hover); }
            g.text(lbl, 12.0, if active { 600 } else { 500 }, bx, by, bwid, 24.0, if active { t.ink } else { t.ink2 }, Align::Center);
            f.hit(bx, by, bwid, 24.0, act);
        }
    }

    fn week(&self, g: &Gfx, f: &mut Frame, t: &Theme, w: f32, y: f32) -> f32 {
        let ph = 58.0;
        let today = self.now().date_naive();
        let ws = layout::week_start(self.sel);
        let ny = y + (ph - 36.0) / 2.0;
        for (x, icon, act) in [(8.0, "left", Act::WeekPrev), (w - 8.0 - 24.0, "right", Act::WeekNext)] {
            let hov = f.hov(x, ny, 24.0, 36.0);
            if hov { g.fill_rr(x, ny, 24.0, 36.0, 6.0, t.surface_hover); }
            g.icon(icon, x + 5.0, ny + 11.0, 14.0, if hov { t.ink } else { t.muted }, 2.0);
            f.hit(x, ny, 24.0, 36.0, act);
        }
        let gx = 8.0 + 24.0 + 4.0;
        let gw = w - 2.0 * gx;
        let cw = (gw - 6.0 * 2.0) / 7.0;
        for i in 0..7 {
            let d = ws + Duration::days(i);
            let x = gx + i as f32 * (cw + 2.0);
            let hov = f.hov(x, y, cw, ph);
            if hov { g.fill_rr(x, y, cw, ph, 8.0, t.surface_hover); }
            g.text(self.tr.weekdays_short[i as usize], 11.0, 500, x, y + 4.0, cw, 15.0, t.muted, Align::Center);
            let cx = x + cw / 2.0;
            let cy = y + 4.0 + 15.0 + 3.0 + 13.0;
            let selected = d == self.sel;
            let is_today = d == today;
            if selected { g.circle(cx, cy, 13.0, t.accent_solid); }
            let num = format!("{}", chrono::Datelike::day(&d));
            let (col, wt) = if selected { (Color::hex(0xFFFFFF), 600) } else if is_today { (t.accent, 600) } else { (t.ink, 500) };
            g.text(&num, 12.5, wt, cx - 13.0, cy - 13.0, 26.0, 26.0, col, Align::Center);
            let has = self.vis.iter().any(|&k| layout::on_date(&self.cache.events[k], d));
            if has { g.circle(cx, cy + 13.0 + 3.0 + 2.0, 2.0, if selected { t.accent } else { t.muted }); }
            f.hit(x, y, cw, ph, Act::SelectDay(d));
        }
        let by = y + ph + 8.0;
        g.fill_rect(0.0, by, w, 1.0, t.border);
        by + 1.0
    }

    fn next_pill(&self, g: &Gfx, f: &mut Frame, t: &Theme, w: f32, y: f32, n: &layout::Next) -> f32 {
        let e = &self.cache.events[n.idx];
        let y = y + 8.0;
        let (x, pw, ph) = (12.0, w - 24.0, if e.join_url.is_some() { 38.0 } else { 32.0 });
        g.fill_rr(x, y, pw, ph, 8.0, t.surface);
        g.stroke_rr(x, y, pw, ph, 8.0, t.border_strong, 1.0);
        let badge = if n.live { self.tr.live_now.to_string() } else { self.tr.in_minutes(n.mins) };
        let bw = g.text(&badge, 11.0, 600, x + 10.0, y, 120.0, ph, if n.live { t.now } else { t.accent }, Align::Left);
        let mut right = x + pw - 8.0;
        if e.join_url.is_some() {
            let lbl = self.tr.join_short;
            let jw = g.measure(lbl, 11.5, 600) + 20.0;
            let jx = right - jw;
            let hov = f.hov(jx, y + 7.0, jw, 24.0);
            g.fill_rr(jx, y + 7.0, jw, 24.0, 6.0, if hov { t.accent_solid_hover } else { t.accent_solid });
            g.text(lbl, 11.5, 600, jx, y + 7.0, jw, 24.0, Color::hex(0xFFFFFF), Align::Center);
            f.hit(jx, y + 7.0, jw, 24.0, Act::Join(self.ek(n.idx)));
            right = jx - 8.0;
            if e.join_url.as_deref().and_then(crate::ics::teams_chat_link).is_some() {
                let cx = jx - 6.0 - 24.0;
                let hov = f.hov(cx, y + 7.0, 24.0, 24.0);
                g.fill_rr(cx, y + 7.0, 24.0, 24.0, 6.0, if hov { t.surface_hover } else { t.surface });
                g.stroke_rr(cx, y + 7.0, 24.0, 24.0, 6.0, t.border_strong, 1.0);
                g.icon("chat", cx + 5.0, y + 12.0, 14.0, t.ink, 1.8);
                f.hit(cx, y + 7.0, 24.0, 24.0, Act::Chat(self.ek(n.idx)));
                right = cx - 8.0;
            }
        }
        let tx = x + 10.0 + bw + 8.0;
        g.text(&e.title, 12.5, 500, tx, y, right - tx, ph, t.ink, Align::Left);
        f.hit(x, y, right - x, ph, Act::Open(self.ek(n.idx)));
        y + ph
    }

    fn all_day(&self, g: &Gfx, f: &mut Frame, t: &Theme, w: f32, y: f32, list: &[usize]) -> f32 {
        let mut x = 12.0;
        let mut cy = y + 8.0;
        for &i in list {
            let e = &self.cache.events[i];
            let c = event_colors(e.color_preset.as_deref(), t.dark);
            // 2.0.11: an out-of-office chip grows by its emoji (cut back to the palm or nothing when narrow)
            let grow = if e.is_oof() && g.emoji_ok() { g.prefix_w(OofPrefix::Full, 11.5, 500) } else { 0.0 };
            let tw = (g.measure(&e.title, 11.5, 500) + grow + 8.0 + 3.0 + 6.0 + 8.0).min(w - 24.0);
            if x + tw > w - 12.0 && x > 12.0 { x = 12.0; cy += 30.0; }
            let hov = f.hov(x, cy, tw, 24.0);
            let k = if hov { 1.08 } else { 1.0 };
            g.fill_rr(x, cy, tw, 24.0, 6.0, c.surface.brighten(k));
            g.stroke_rr(x, cy, tw, 24.0, 6.0, c.border, 1.0);
            g.fill_rr(x + 8.0, cy + 6.0, 3.0, 12.0, 2.0, c.accent);
            g.text_p(oof_pre(g, e, 11.5, 500, tw - 25.0), &e.title, 11.5, 500, x + 17.0, cy, tw - 25.0, 24.0, c.text, Align::Left);
            f.hit(x, cy, tw, 24.0, Act::Open(self.ek(i)));
            x += tw + 6.0;
        }
        let by = cy + 24.0 + 8.0;
        g.fill_rect(0.0, by, w, 1.0, t.border);
        by + 1.0
    }

    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::too_many_arguments)]
    fn timeline(&self, g: &Gfx, f: &mut Frame, t: &Theme, w: f32, top: f32, bottom: f32, placed: &[layout::Placed], has_all_day: bool, today: NaiveDate, now: DateTime<Local>, scroll: f32, bar: bool) {
        let vh = bottom - top;
        f.view_h = vh;
        f.content_h = 8.0 + 1440.0 + 16.0;
        let clip = R { x: 0.0, y: top, w, h: vh };
        g.clip(0.0, top, w, vh);
        f.clip = Some(clip);
        let oy = top - scroll;
        let gx = 4.0 + 48.0;
        let gr = w - 12.0;
        // grid
        g.fill_rect(gx, oy + 8.0, 1.0, 1440.0, t.grid_hour);
        for hr in 0..24 {
            let ly = oy + 8.0 + hr as f32 * 60.0;
            if ly > bottom + 60.0 || ly < top - 60.0 { continue; }
            g.fill_rect(gx, ly, gr - gx, 1.0, t.grid_hour);
            g.line_dashed(gx, ly + 30.5, gr, ly + 30.5, t.grid_half, 1.0);
            let under_pill = self.sel == today && (now.hour() as f32 * 60.0 + now.minute() as f32 - hr as f32 * 60.0).abs() < 12.0;
            if hr > 0 && !under_pill {
                let lbl = format!("{:02}:00", hr);
                g.text(&lbl, 11.0, 400, 4.0, ly - 8.0, 48.0 - 8.0, 16.0, t.muted, Align::Right);
            }
        }
        // events
        let x0 = gx + 1.0 + 3.0;
        let cw = gr - x0;
        for p in placed {
            let e = &self.cache.events[p.idx];
            let ex = x0 + (p.lane as f32 / p.lanes as f32) * cw + 2.0;
            let ew = (p.span as f32 / p.lanes as f32) * cw - 4.0;
            let ey = oy + 8.0 + p.top + 1.0;
            let eh = (p.height - 2.0).max(22.0);
            if ey > bottom || ey + eh < top { continue; }
            self.event_card(g, f, t, e, p.idx, ex, ey, ew, eh);
        }
        // now line
        if self.sel == today {
            let mins = now.hour() as f32 * 60.0 + now.minute() as f32;
            let ny = oy + 8.0 + mins;
            let lx = gx - 4.0;
            g.circle(lx + 3.5, ny, 3.5, t.now);
            g.fill_rect(lx + 7.0, ny - 0.75, gr - lx - 7.0, 1.5, t.now);
            let lbl = layout::hm(now);
            let bw = g.measure(&lbl, 10.0, 600) + 8.0;
            let bx = lx - 8.0 - bw;
            g.fill_rr(bx, ny - 7.5, bw, 15.0, 4.0, t.now);
            g.text(&lbl, 10.0, 600, bx, ny - 7.5, bw, 15.0, Color::hex(0xFFFFFF), Align::Center);
        }
        if placed.is_empty() && !has_all_day {
            // at the top of the visible part, in both render paths (the layered content is drawn
            // from its own origin, with scroll 0)
            let ey = top - scroll + self.scroll + 24.0;
            g.text(self.tr.no_events_day, 13.0, 400, gx, ey, gr - gx, 40.0, t.muted, Align::Center);
        }
        f.clip = None;
        g.unclip();
        if bar { self.scrollbar(g, t, w, top, vh, f.content_h, scroll); }
    }

    /// (x, y, w, h) of the scrollbar thumb, None when everything fits
    pub fn thumb(w: f32, top: f32, vh: f32, ch: f32, scroll: f32) -> Option<(f32, f32, f32, f32)> {
        if ch <= vh + 0.5 { return None; }
        let th = (vh * vh / ch).max(24.0);
        let ty = top + (scroll / (ch - vh)).clamp(0.0, 1.0) * (vh - th);
        Some((w - 6.0, ty, 6.0, th))
    }

    fn scrollbar(&self, g: &Gfx, t: &Theme, w: f32, top: f32, vh: f32, ch: f32, scroll: f32) {
        if let Some((x, y, tw, th)) = Self::thumb(w, top, vh, ch, scroll) { g.fill_rr(x, y, tw, th, 3.0, t.border_strong); }
    }

    #[allow(clippy::too_many_arguments)]
    fn event_card(&self, g: &Gfx, f: &mut Frame, t: &Theme, e: &Event, idx: usize, x: f32, y: f32, w: f32, h: f32) {
        let c = event_colors(e.color_preset.as_deref(), t.dark);
        let resp = e.resp();
        let show = e.show();
        let declined = resp == "declined";
        let tentative = !declined && (show == "tentative" || resp == "tentativelyaccepted");
        let free = !declined && !tentative && show == "free";
        let hov = f.hov(x, y, w, h);
        let k = if hov { 1.09 } else { 1.0 };
        let (surface, border, accent, ink, muted) = if declined {
            (t.surface.with_alpha(0.72), t.border, t.muted.with_alpha(0.72), t.muted.with_alpha(0.72), t.muted.with_alpha(0.72))
        } else {
            (if free { Color { a: 0.0, ..c.surface } } else { c.surface.brighten(k) }, if free { c.accent } else { c.border.brighten(k) }, c.accent, c.text, c.muted)
        };
        g.fill_rr(x, y, w, h, 7.0, surface);
        if tentative { g.stroke_rr_dashed(x, y, w, h, 7.0, border, 1.0); } else { g.stroke_rr(x, y, w, h, 7.0, border, 1.0); }
        // accent bar clipped to the card's left edge
        g.clip(x, y, 3.0, h);
        if tentative {
            let mut sy = y - 6.0;
            while sy < y + h + 6.0 {
                g.line(x - 1.0, sy + 4.0, x + 4.0, sy - 1.0, accent, 2.1);
                sy += 6.0;
            }
        } else {
            g.fill_rr(x, y, 10.0, h, 7.0, accent);
        }
        g.unclip();
        // badges
        let mut right = x + w - 6.0;
        if e.join_url.is_some() && !declined {
            let bx = right - 22.0;
            let by = y + 3.0;
            let bh = (h - 6.0).min(20.0);
            let hb = f.hov(bx, by, 22.0, bh);
            g.fill_rr(bx, by, 22.0, bh, 5.0, if hb { t.accent_solid_hover } else { t.accent_solid });
            g.icon("video", bx + 5.0, by + bh / 2.0 - 6.0, 12.0, Color::hex(0xFFFFFF), 2.0);
            f.hit(x, y, w, h, Act::Open(self.ek(idx)));
            f.hit(bx, by, 22.0, bh, Act::Join(self.ek(idx)));
            right = bx - 4.0;
        } else {
            f.hit(x, y, w, h, Act::Open(self.ek(idx)));
        }
        if e.is_recurring && w >= 96.0 {
            let iy = if e.join_url.is_some() && !declined { y + 3.0 + ((h - 6.0).min(20.0) - 11.0) / 2.0 } else { y + 5.0 };
            g.icon("recur", right - 11.0, iy, 11.0, muted.with_alpha(0.85), 2.0);
            right -= 15.0;
        }
        let tx = x + 9.0;
        let tw = right - tx;
        let tall = h >= 54.0;
        let pre = oof_pre(g, e, 12.0, 600, tw);
        g.clip(x, y, w, h);
        let title_h = if tall {
            g.text_wrap_p(pre, &e.title, 12.0, 600, tx, y + 3.0, tw, 30.0, ink, Some(15.0));
            if g.measure_p(pre, &e.title, 12.0, 600) > tw { 30.0 } else { 15.0 }
        } else {
            if declined { g.text_strike_p(pre, &e.title, 12.0, 600, tx, y + 3.0, tw, 15.0, ink); } else { g.text_p(pre, &e.title, 12.0, 600, tx, y + 3.0, tw, 15.0, ink, Align::Left); }
            15.0
        };
        if h >= 38.0 {
            if let Some(s) = card_subtitle(e) {
                let sy = y + 3.0 + title_h + 1.0;
                if sy + 14.0 <= y + h + 2.0 { g.text(s, 11.0, 400, tx, sy, x + w - 6.0 - tx, 15.0, muted, Align::Left); }
            }
        }
        g.unclip();
    }

    #[allow(clippy::too_many_arguments)]
    fn agenda(&self, g: &Gfx, f: &mut Frame, t: &Theme, w: f32, top: f32, bottom: f32, groups: &[(NaiveDate, Vec<usize>)], today: NaiveDate, empty: &str, scroll: f32, bar: bool) {
        let vh = bottom - top;
        f.view_h = vh;
        g.clip(0.0, top, w, vh);
        f.clip = Some(R { x: 0.0, y: top, w, h: vh });
        let mut y = top + 8.0 - scroll;
        if groups.is_empty() {
            g.text(empty, 13.0, 400, 12.0, top + 40.0, w - 24.0, 20.0, t.muted, Align::Center);
        }
        for (d, list) in groups {
            g.text(&if self.query.trim().is_empty() { self.tr.date_agenda(*d) } else { self.tr.date_search(*d) }, 12.0, 600, 12.0, y, w - 24.0, 18.0, if *d == today { t.accent } else { t.ink2 }, Align::Left);
            y += 18.0 + 4.0;
            g.fill_rect(12.0, y, w - 24.0, 1.0, t.border);
            y += 1.0 + 6.0;
            for &i in list {
                let e = &self.cache.events[i];
                let c = event_colors(e.color_preset.as_deref(), t.dark);
                let sub = card_subtitle(e);
                let has_sub = sub.is_some();
                let rh = agenda_row_h(e);
                let (x, rw) = (12.0, w - 24.0);
                if y + rh >= top && y <= bottom {
                    let hov = f.hov(x, y, rw, rh);
                    g.fill_rr(x, y, rw, rh, 8.0, if hov { t.surface_hover } else { t.surface });
                    g.stroke_rr(x, y, rw, rh, 8.0, if hov { t.border_strong } else { t.border }, 1.0);
                    g.fill_rr(x + 8.0, y + 8.0, 3.0, rh - 16.0, 2.0, c.accent);
                    let time = if e.is_all_day { self.tr.all_day.to_string() } else { self.tr.range(&layout::hm(e.start_local()), &layout::hm(e.end_local())) };
                    if e.is_all_day && g.measure(&time, 11.5, 400) > 74.0 {
                        let th = g.measure_wrap(&time, 11.5, 400, 74.0);
                        g.text_wrap(&time, 11.5, 400, x + 8.0 + 3.0 + 10.0, y + ((rh - th) / 2.0).max(2.0), 74.0, th + 1.0, t.ink2, Some(15.0));
                    } else {
                        g.text(&time, 11.5, 400, x + 8.0 + 3.0 + 10.0, y, 74.0, rh, t.ink2, Align::Left);
                    }
                    let bx = x + 8.0 + 3.0 + 10.0 + 74.0 + 10.0;
                    let mut right = x + rw - 8.0;
                    f.hit(x, y, rw, rh, Act::Open(self.ek(i)));
                    if e.join_url.is_some() && !e.is_declined() {
                        let jx = right - 22.0;
                        let jy = y + (rh - 20.0) / 2.0;
                        let hb = f.hov(jx, jy, 22.0, 20.0);
                        g.fill_rr(jx, jy, 22.0, 20.0, 5.0, if hb { t.accent_solid_hover } else { t.accent_solid });
                        g.icon("video", jx + 5.0, jy + 4.0, 12.0, Color::hex(0xFFFFFF), 2.0);
                        f.hit(jx, jy, 22.0, 20.0, Act::Join(self.ek(i)));
                        right = jx - 10.0;
                    }
                    let ty = if has_sub { y + 8.0 } else { y + 9.0 };
                    let pre = oof_pre(g, e, 12.5, 600, right - bx);
                    if e.is_declined() { g.text_strike_p(pre, &e.title, 12.5, 600, bx, ty, right - bx, 18.0, t.muted); } else { g.text_p(pre, &e.title, 12.5, 600, bx, ty, right - bx, 18.0, t.ink, Align::Left); }
                    if let Some(s) = sub {
                        g.text(s, 11.5, 400, bx, y + 26.0, right - bx, 17.0, t.muted, Align::Left);
                    }
                }
                y += rh + 4.0;
            }
            y += 14.0 - 4.0;
        }
        f.content_h = (y + scroll - top + 16.0).max(80.0);
        f.clip = None;
        g.unclip();
        if bar { self.scrollbar(g, t, w, top, vh, f.content_h, scroll); }
    }

    fn footer(&self, g: &Gfx, f: &mut Frame, t: &Theme, w: f32, h: f32) {
        let y = h - FOOTER;
        g.fill_rect(0.0, y, w, 1.0, t.border);
        let status = if self.syncing { self.tr.syncing.to_string() } else {
            match self.cache.synced_local() { Some(s) => self.tr.synced_at(&layout::hm(s)), None => String::new() }
        };
        g.text(&status, 11.5, 400, 12.0, y, w * 0.6, FOOTER, t.muted, Align::Left);
        // the hidden cross: 9 px, nearly invisible, toggles the backdrop
        let (cx, cw) = (w - 16.0, 12.0);
        let chov = f.hov(cx - 2.0, y + 8.0, cw + 4.0, 16.0);
        let ca = if chov { 0.55 } else if self.st.backdrop { 0.30 } else { 0.16 };
        // drawn, not a font glyph: Segoe UI has no U+271D and the fallback boxes it
        let (mx, my) = (cx + cw / 2.0, y + FOOTER / 2.0);
        let c = t.muted.with_alpha(ca);
        g.fill_rect(mx - 0.5, my - 5.0, 1.0, 10.0, c);
        g.fill_rect(mx - 2.75, my - 2.5, 5.5, 1.0, c);
        f.hit(cx - 2.0, y + 8.0, cw + 4.0, 16.0, Act::ToggleBackdrop);
        // ICS feeds only (no Work IQ, so no Microsoft 365 account): no Outlook to open. A failed
        // sync or an expired session keeps the link
        if !self.has_workiq { return; }
        let lw = g.measure(self.tr.open_outlook, 11.5, 500) + 8.0;
        let lx = cx - 4.0 - lw;
        let hov = f.hov(lx, y + 6.0, lw, 20.0);
        g.text(self.tr.open_outlook, 11.5, 500, lx, y, lw, FOOTER, t.accent, Align::Center);
        if hov { g.fill_rect(lx + 4.0, y + 22.0, lw - 8.0, 1.0, t.accent); }
        f.hit(lx, y + 6.0, lw, 20.0, Act::OpenOutlook);
    }

    fn slots_popover(&self, g: &Gfx, f: &mut Frame, t: &Theme, w: f32) {
        let a = self.anim(self.slots_t0, 160.0);
        if a < 1.0 { f.animating = true; }
        g.fill_rect(0.0, 0.0, w, self.h, t.scrim.with_alpha(a));
        f.hit(0.0, 0.0, w, self.h, Act::CloseOverlay);
        let (pw, px, py) = (296.0, w - 12.0 - 296.0, 42.0);
        let (count, text) = self.slots();
        let tw = pw - 24.0 - 20.0;
        // measured with the line height it is drawn with (17.4): the natural one (16) made the
        // box too short and DirectWrite dropped the last line ("Availability (GMT):" alone)
        let text_h = g.measure_wrap_lh(&text, 12.0, 400, tw, 17.4).max(17.4).min(140.0 - 16.0);
        // doubtful data (failed, partial or old sync): said here and in the copied text
        let note = self.data_note().filter(|n| !text.contains(n.as_str()));
        let note_h = if note.is_some() { 16.0 + 8.0 } else { 0.0 };
        let ph = 12.0 + 28.0 + 10.0 + 26.0 + 10.0 + (text_h + 16.0) + 10.0 + note_h + 32.0 + 12.0;
        g.set_opacity_layer(a, -4.0 * (1.0 - a), 0.96 + 0.04 * a, px + pw, py);
        g.shadow(px, py, pw, ph, 12.0, t.shadow, 16.0, 12.0);
        g.fill_rr(px, py, pw, ph, 12.0, t.popover);
        g.stroke_rr(px, py, pw, ph, 12.0, t.border_strong, 1.0);
        f.hit(px, py, pw, ph, Act::Swallow);
        let (ix, mut y) = (px + 12.0, py + 12.0);
        g.text(self.tr.free_slots, 12.5, 600, ix, y, 150.0, 28.0, t.ink, Align::Left);
        let w1 = g.measure(self.tr.slot_day, 11.5, 600) + 18.0;
        let w2 = g.measure(self.tr.slot_week, 11.5, 600) + 18.0;
        let sx = px + pw - 12.0 - (w1 + w2 + 6.0);
        g.fill_rr(sx, y, w1 + w2 + 6.0, 28.0, 7.0, t.surface);
        g.stroke_rr(sx, y, w1 + w2 + 6.0, 28.0, 7.0, t.border, 1.0);
        for (i, (lbl, bw, act, on)) in [(self.tr.slot_day, w1, Act::SlotDay, !self.slot_week), (self.tr.slot_week, w2, Act::SlotWeek, self.slot_week)].into_iter().enumerate() {
            let bx = sx + 3.0 + if i == 0 { 0.0 } else { w1 };
            let hv = f.hov(bx, y + 2.0, bw, 24.0);
            if on { g.fill_rr(bx, y + 2.0, bw, 24.0, 5.0, t.seg_active); } else if hv { g.fill_rr(bx, y + 2.0, bw, 24.0, 5.0, t.surface_hover); }
            g.text(lbl, 11.5, if on { 600 } else { 500 }, bx, y + 2.0, bw, 24.0, if on { t.ink } else { t.ink2 }, Align::Center);
            f.hit(bx, y + 2.0, bw, 24.0, act);
        }
        y += 28.0 + 10.0;
        // work hours: two compact pickers (click cycles, like the v1.3 selects)
        g.text(self.tr.work_hours, 12.5, 400, ix, y, 140.0, 26.0, t.ink2, Align::Left);
        let sw = 66.0;
        let ex = px + pw - 12.0 - sw;
        let sepw = 12.0;
        let stx = ex - sepw - sw;
        for (bx, val, act) in [(stx, self.st.workday_start_hour, Act::WorkStart), (ex, self.st.workday_end_hour, Act::WorkEnd)] {
            let hv = f.hov(bx, y, sw, 26.0);
            g.fill_rr(bx, y, sw, 26.0, 6.0, if hv { t.surface_hover } else { t.surface });
            g.stroke_rr(bx, y, sw, 26.0, 6.0, t.border_strong, 1.0);
            g.text(&format!("{:02}:00", val), 12.0, 400, bx + 8.0, y, sw - 24.0, 26.0, t.ink, Align::Left);
            g.icon("down", bx + sw - 8.0 - 10.0, y + 8.0, 10.0, t.ink2, 2.4);
            f.hit(bx, y, sw, 26.0, act);
        }
        g.text("-", 12.0, 400, stx + sw, y, sepw, 26.0, t.ink2, Align::Center);
        y += 26.0 + 10.0;
        g.fill_rr(ix, y, pw - 24.0, text_h + 16.0, 8.0, t.surface);
        g.stroke_rr(ix, y, pw - 24.0, text_h + 16.0, 8.0, t.border, 1.0);
        g.text_wrap(&text, 12.0, 400, ix + 10.0, y + 8.0, tw, text_h + 1.0, t.ink, Some(17.4));
        y += text_h + 16.0 + 10.0;
        if let Some(n) = &note {
            g.circle(ix + 4.0, y + 8.0, 3.0, t.warn);
            g.text(n, 11.5, 400, ix + 12.0, y, pw - 36.0, 16.0, t.warn, Align::Left);
            y += note_h;
        }
        let hov = count > 0 && f.hov(ix, y, pw - 24.0, 32.0);
        g.fill_rr(ix, y, pw - 24.0, 32.0, 7.0, if count == 0 { t.accent_solid.with_alpha(0.45) } else if hov { t.accent_solid_hover } else { t.accent_solid });
        g.text(self.tr.copy_slots, 12.5, 500, ix, y, pw - 24.0, 32.0, Color::hex(0xFFFFFF), Align::Center);
        if count > 0 { f.hit(ix, y, pw - 24.0, 32.0, Act::CopySlots); }
        g.pop_layer();
    }

    fn detail_sheet(&self, g: &Gfx, f: &mut Frame, t: &Theme, w: f32, h: f32, i: usize) {
        let e = &self.cache.events[i];
        let a = self.anim(self.detail_t0, 190.0);
        if a < 1.0 { f.animating = true; }
        g.fill_rect(0.0, 0.0, w, h, t.scrim.with_alpha(a));
        f.hit(0.0, 0.0, w, h, Act::CloseOverlay);
        let c = event_colors(e.color_preset.as_deref(), t.dark);
        let (sx, sw) = (8.0, w - 16.0);
        let iw = sw - 28.0;
        // rows
        let s = e.start_local();
        let en = e.end_local();
        let when = if e.is_all_day { format!("{} ({})", self.tr.date_detail(s.date_naive()), self.tr.all_day) } else { self.tr.when(&self.tr.date_detail(s.date_naive()), &layout::hm(s), &layout::hm(en)) };
        let mut rows: Vec<(&str, String)> = vec![(self.tr.when, when)];
        if self.cache.calendars.len() > 1 {
            if let Some(cal) = self.cache.calendars.iter().find(|c| Some(&c.id) == e.calendar_id.as_ref()) { rows.push((self.tr.calendar, cal.name.clone())); }
        }
        if let Some(l) = e.location.as_deref().filter(|s| !s.is_empty()) { rows.push((self.tr.location, l.to_string())); }
        if let Some(o) = e.organizer_name.as_deref().filter(|s| !s.is_empty()) { rows.push((self.tr.organizer, o.to_string())); }
        if !e.categories.is_empty() { rows.push((self.tr.category, e.categories.join(", "))); }
        if let Some(sa) = self.tr.show_as(&e.show()) { rows.push((self.tr.status, if e.is_recurring { format!("{} ({})", sa, self.tr.recurring) } else { sa.to_string() })); }
        let resp = e.resp();
        let can_rsvp = can_rsvp(e);
        let total_att = (e.total_attendee_count.unwrap_or(0) as usize).max(e.attendees.len());
        // measure
        let title_w = iw - 18.0 - 36.0;
        let pre = oof_pre(g, e, 15.0, 600, title_w);
        let title_h = g.measure_wrap_p(pre, &e.title, 15.0, 600, title_w).max(20.0);
        let vw = iw - 90.0;
        let row_hs: Vec<f32> = rows.iter().map(|(_, v)| g.measure_wrap(v, 12.5, 400, vw).max(17.5)).collect();
        // the invitation is being read for its join link: quiet text where Join will appear
        let finding = e.join_url.is_none() && self.link_pending.as_deref() == Some(e.id.as_str());
        let has_actions = e.join_url.is_some() || e.web_link.is_some() || finding;
        let att_rows = e.attendees.len().min(20);
        let att_h = (att_rows as f32 * 20.8 - 4.0).min(132.0);
        let mut ch = 14.0 + title_h.max(28.0) + 12.0 + row_hs.iter().sum::<f32>() + 6.0 * (rows.len() as f32 - 1.0) + 12.0;
        if has_actions { ch += 32.0 + 12.0; }
        if can_rsvp { ch += 10.0 + 16.0 + 6.0 + 28.0 + 10.0; }
        if total_att > 0 { ch += 10.0 + 16.0 + 6.0 + att_h; }
        ch += 14.0;
        let sh = ch.min(h - 56.0);
        let sy = h - 8.0 - sh;
        g.set_opacity_layer(a, 12.0 * (1.0 - a), 0.98 + 0.02 * a, w / 2.0, sy + sh);
        g.shadow(sx, sy, sw, sh, 12.0, t.shadow, 16.0, 12.0);
        g.fill_rr(sx, sy, sw, sh, 12.0, t.popover);
        g.stroke_rr(sx, sy, sw, sh, 12.0, t.border_strong, 1.0);
        f.hit(sx, sy, sw, sh, Act::Swallow);
        g.clip(sx, sy, sw, sh);
        // the hits are clipped like the pixels: a button cut off at the bottom is not clickable
        let prev_clip = f.clip;
        f.clip = Some(R { x: sx, y: sy, w: sw, h: sh });
        let ix = sx + 14.0;
        let mut y = sy + 14.0;
        g.fill_rr(ix, y + 5.0, 10.0, 10.0, 3.0, c.accent);
        g.text_wrap_p(pre, &e.title, 15.0, 600, ix + 18.0, y, title_w, title_h + 2.0, t.ink, Some(19.5));
        let cbx = sx + sw - 14.0 - 28.0;
        let hov = f.hov(cbx, y - 2.0, 28.0, 28.0);
        if hov { g.fill_rr(cbx, y - 2.0, 28.0, 28.0, 6.0, t.surface_hover); }
        g.icon("close", cbx + 6.0, y + 4.0, 16.0, if hov { t.ink } else { t.ink2 }, 2.0);
        f.hit(cbx, y - 2.0, 28.0, 28.0, Act::CloseOverlay);
        y += title_h.max(28.0) + 12.0;
        for ((k, v), rh) in rows.iter().zip(row_hs.iter()) {
            g.text(k, 11.5, 400, ix, y, 82.0, 17.0, t.muted, Align::Left);
            g.text_wrap(v, 12.5, 400, ix + 90.0, y, vw, *rh + 1.0, t.ink, None);
            y += rh + 6.0;
        }
        y += 12.0 - 6.0;
        if has_actions {
            let mut bx = ix;
            if finding {
                let tw = g.measure(self.tr.x.finding_link, 12.0, 400);
                g.text(self.tr.x.finding_link, 12.0, 400, bx + 2.0, y, tw + 4.0, 32.0, t.muted, Align::Left);
                bx += tw + 18.0;
            }
            if let Some(u) = e.join_url.as_deref() {
                let lbl = if u.contains("teams.") { self.tr.join_teams } else { self.tr.join_short };
                let bw = g.measure(lbl, 12.5, 500) + 24.0 + 15.0 + 6.0;
                let hv = f.hov(bx, y, bw, 32.0);
                g.fill_rr(bx, y, bw, 32.0, 7.0, if hv { t.accent_solid_hover } else { t.accent_solid });
                g.icon("video", bx + 12.0, y + 8.5, 15.0, Color::hex(0xFFFFFF), 1.9);
                g.text(lbl, 12.5, 500, bx + 12.0 + 15.0 + 6.0, y, bw - 33.0, 32.0, Color::hex(0xFFFFFF), Align::Left);
                f.hit(bx, y, bw, 32.0, Act::Join(self.ek(i)));
                bx += bw + 8.0;
                if crate::ics::teams_chat_link(u).is_some() {
                    // compact, like Outlook's Chat next to Join: icon + label, nothing more
                    let bw = 10.0 + 15.0 + 6.0 + g.measure(self.tr.x.chat, 12.5, 500) + 11.0;
                    let hv = f.hov(bx, y, bw, 32.0);
                    g.fill_rr(bx, y, bw, 32.0, 7.0, if hv { t.surface_hover } else { t.surface });
                    g.stroke_rr(bx, y, bw, 32.0, 7.0, t.border_strong, 1.0);
                    g.icon("chat", bx + 10.0, y + 8.5, 15.0, t.ink, 1.8);
                    g.text(self.tr.x.chat, 12.5, 500, bx + 10.0 + 15.0 + 6.0, y, bw - 31.0, 32.0, t.ink, Align::Left);
                    f.hit(bx, y, bw, 32.0, Act::Chat(self.ek(i)));
                    bx += bw + 8.0;
                }
                let hv = f.hov(bx, y, 38.0, 32.0);
                g.fill_rr(bx, y, 38.0, 32.0, 7.0, if hv { t.surface_hover } else { t.surface });
                g.stroke_rr(bx, y, 38.0, 32.0, 7.0, t.border_strong, 1.0);
                g.icon("copy", bx + 12.0, y + 9.0, 14.0, t.ink, 1.8);
                f.hit(bx, y, 38.0, 32.0, Act::CopyLink(self.ek(i)));
                bx += 38.0 + 8.0;
            }
            if e.web_link.is_some() {
                let lbl = self.tr.open_in_outlook;
                let bw = g.measure(lbl, 12.5, 500) + 24.0;
                let hv = f.hov(bx, y, bw, 32.0);
                g.fill_rr(bx, y, bw, 32.0, 7.0, if hv { t.surface_hover } else { t.surface });
                g.stroke_rr(bx, y, bw, 32.0, 7.0, t.border_strong, 1.0);
                g.text(lbl, 12.5, 500, bx, y, bw, 32.0, t.ink, Align::Center);
                f.hit(bx, y, bw, 32.0, Act::OpenWeb(self.ek(i)));
            }
            y += 32.0 + 12.0;
        }
        if can_rsvp {
            g.fill_rect(ix, y, iw, 1.0, t.border);
            y += 10.0;
            g.text(self.tr.response, 11.5, 400, ix, y, iw, 16.0, t.muted, Align::Left);
            y += 16.0 + 6.0;
            let bw = (iw - 12.0) / 3.0;
            let opts = [(self.tr.accept, "accept", resp == "accepted", t.ok), (self.tr.tentative, "tentativelyAccept", resp == "tentativelyaccepted", t.warn), (self.tr.decline, "decline", resp == "declined", t.danger)];
            // an answer on its way (2.0.7): no button takes a click; after RSVP_RING_AFTER the
            // clicked one shows a turning ring and the two others fade
            let waiting = self.rsvp_waiting(&e.id);
            let ring = self.rsvp_ring(&e.id, Instant::now());
            for (k, (lbl, verb, on, col)) in opts.into_iter().enumerate() {
                let bx = ix + k as f32 * (bw + 6.0);
                let hv = waiting.is_none() && f.hov(bx, y, bw, 28.0);
                let a = if ring.is_some() && ring != Some(verb) { 0.55 } else { 1.0 };
                let fade = |c: Color| Color { a: c.a * a, ..c };
                if on {
                    g.fill_rr(bx, y, bw, 28.0, 6.0, fade(col.with_alpha(0.16)));
                    g.stroke_rr(bx, y, bw, 28.0, 6.0, fade(col), 1.0);
                } else {
                    g.fill_rr(bx, y, bw, 28.0, 6.0, if hv { t.surface_hover } else { fade(t.surface) });
                    g.stroke_rr(bx, y, bw, 28.0, 6.0, fade(t.border_strong), 1.0);
                }
                let tc = fade(if on { col } else if hv { t.ink } else { t.ink2 });
                match (ring == Some(verb), waiting) {
                    (true, Some(p)) => self.answer_ring(g, f, lbl, bx, y, bw, tc, p.t0),
                    _ => { g.text(lbl, 12.0, 500, bx, y, bw, 28.0, tc, Align::Center); }
                }
                if waiting.is_none() { f.hit(bx, y, bw, 28.0, Act::Rsvp(self.ek(i), verb)); }
            }
            y += 28.0 + 10.0;
        }
        if total_att > 0 {
            g.fill_rect(ix, y, iw, 1.0, t.border);
            y += 10.0;
            g.text(&format!("{} ({})", self.tr.attendees, total_att), 11.5, 400, ix, y, iw, 16.0, t.muted, Align::Left);
            y += 16.0 + 6.0;
            let list_bottom = (y + att_h).min(sy + sh - 14.0);
            g.clip(ix, y, iw, (list_bottom - y).max(0.0));
            for a in e.attendees.iter().take(att_rows) {
                if y + 16.8 > list_bottom + 0.5 { break; }
                let r = self.tr.resp_label(&a.response.as_deref().unwrap_or("").to_ascii_lowercase());
                let rw = if r.is_empty() { 0.0 } else { g.measure(r, 11.0, 400) + 4.0 };
                g.text(a.name.as_deref().or(a.email.as_deref()).unwrap_or(""), 12.0, 400, ix, y, iw - rw - 8.0, 16.8, t.ink, Align::Left);
                if rw > 0.0 { g.text(r, 11.0, 400, ix + iw - rw, y, rw, 16.8, t.muted, Align::Right); }
                y += 20.8;
            }
            g.unclip();
        }
        f.clip = prev_clip;
        g.unclip();
        g.pop_layer();
    }
}


impl App {
    /// The clicked answer button while Outlook has not replied: a 12 px ring in the label's
    /// colour (a faint track and a turning arc, one turn in 0.9 s) left of the label, which stays
    /// where it was (the ring alone when there is no room). With Windows animations off, the
    /// label and a static ellipsis after it.
    fn answer_ring(&self, g: &Gfx, f: &mut Frame, lbl: &str, bx: f32, y: f32, bw: f32, c: Color, t0: Instant) {
        let lw = g.measure(lbl, 12.0, 500);
        let lx = bx + (bw - lw) / 2.0;
        if self.reduce_motion {
            g.text(lbl, 12.0, 500, bx, y, bw, 28.0, c, Align::Center);
            g.text("\u{2026}", 12.0, 500, lx + lw, y, 16.0, 28.0, c, Align::Left);
            return;
        }
        let fits = lx - bx >= 6.0 + 12.0 + 6.0;
        let (cx, cy) = (if fits { lx - 6.0 - 6.0 } else { bx + bw / 2.0 }, y + RING_CY);
        let (rx, ry) = (cx - RING_BOX / 2.0, cy - RING_BOX / 2.0);
        // 2.0.8: the live window turns the ring in its own surface, over a frame drawn once.
        // In place (redrawn with the frame) when it would not look the same on top: the sheet
        // still moving, a toast that may cover it, or the box cut by the sheet's edge
        let inside = f.clip.map(|c| c.x <= rx && c.y <= ry && rx + RING_BOX <= c.x + c.w && ry + RING_BOX <= c.y + c.h).unwrap_or(true);
        let toast = self.toast_live();
        if self.ring_split && inside && !toast && g.transform_is_identity() { f.ring = Some(RingSpec { x: rx, y: ry, c, t0 }); }
        else { self.draw_ring(g, rx, ry, c, t0); f.ring_inline = true; }
        if fits { g.text(lbl, 12.0, 500, bx, y, bw, 28.0, c, Align::Center); }
    }
    /// The ring in its 16 DIP box at (x, y): a faint track and an arc turning once in 0.9 s
    pub fn draw_ring(&self, g: &Gfx, x: f32, y: f32, c: Color, t0: Instant) {
        let deg = if self.no_anim { 300.0 } else { (t0.elapsed().as_millis() % 900) as f32 / 900.0 * 360.0 };
        g.icon_turned("ring", x, y, RING_BOX, Color { a: c.a * 0.2, ..c }, 2.25, 0.0);
        g.icon_turned("arc", x, y, RING_BOX, c, 2.25, deg);
    }
}

// ---------------------------------------------------------------------------------------------
// Popovers and sheets of v1.3 (calendars, settings, mini month, create), same CSS metrics.
use chrono::Datelike as _;
impl App {
    fn pop_frame(&self, g: &Gfx, f: &mut Frame, t: &Theme, px: f32, py: f32, pw: f32, ph: f32, origin_right: bool) {
        let a = self.anim(self.pop_t0, 160.0);
        if a < 1.0 { f.animating = true; }
        f.hit(0.0, 0.0, self.w, self.h, Act::CloseOverlay);
        g.set_opacity_layer(a, -4.0 * (1.0 - a), 0.96 + 0.04 * a, if origin_right { px + pw } else { px }, py);
        g.shadow(px, py, pw, ph, 12.0, t.shadow, 16.0, 12.0);
        g.fill_rr(px, py, pw, ph, 12.0, t.popover);
        g.stroke_rr(px, py, pw, ph, 12.0, t.border_strong, 1.0);
        f.hit(px, py, pw, ph, Act::Swallow);
    }

    fn checkbox(&self, g: &Gfx, t: &Theme, x: f32, y: f32, s: f32, on: bool) {
        if on {
            g.fill_rr(x, y, s, s, 3.0, t.accent_solid);
            g.icon("check", x + 1.5, y + 1.5, s - 3.0, Color::hex(0xFFFFFF), 3.0);
        } else {
            g.fill_rr(x, y, s, s, 3.0, t.surface);
            g.stroke_rr(x + 0.5, y + 0.5, s - 1.0, s - 1.0, 2.5, t.muted, 1.0);
        }
    }

    /// .toggle-row: padding 5px 4px, gap 8, 12.5 px
    fn toggle_row(&self, g: &Gfx, f: &mut Frame, t: &Theme, x: f32, y: f32, w: f32, on: bool, label: &str, act: Act) -> f32 {
        let h = 27.5;
        if f.hov(x, y, w, h) { g.fill_rr(x, y, w, h, 6.0, t.surface_hover); }
        self.checkbox(g, t, x + 4.0, y + (h - 14.0) / 2.0, 14.0, on);
        g.text(label, 12.5, 400, x + 4.0 + 14.0 + 8.0, y, w - 30.0, h, t.ink, Align::Left);
        f.hit(x, y, w, h, act);
        h
    }

    fn divider(&self, g: &Gfx, t: &Theme, x: f32, y: f32, w: f32) -> f32 { g.fill_rect(x, y + 10.0, w, 1.0, t.border); 21.0 }

    fn calendars_popover(&self, g: &Gfx, f: &mut Frame, t: &Theme, w: f32) {
        let pw = 244.0;
        let (px, py) = (w - 44.0 - pw, 42.0);
        let cals = &self.cache.calendars;
        let n = cals.len().max(1) as f32;
        let ph = 12.0 + 17.5 + 10.0 + n * 27.5 + (n - 1.0) * 4.0 + 21.0 + 27.5 + 21.0 + 28.0 + 12.0;
        self.pop_frame(g, f, t, px, py, pw, ph, true);
        let (ix, iw) = (px + 12.0, pw - 24.0);
        let mut y = py + 12.0;
        g.text(self.tr.calendars(), 12.5, 600, ix, y, iw, 17.5, t.ink, Align::Left);
        y += 17.5 + 10.0;
        for c in cals.iter() {
            let on = layout::cal_enabled(&self.st, cals, &c.id);
            let h = 27.5;
            if f.hov(ix, y, iw, h) { g.fill_rr(ix, y, iw, h, 6.0, t.surface_hover); }
            self.checkbox(g, t, ix + 4.0, y + (h - 14.0) / 2.0, 14.0, on);
            let col = match c.color_token.as_deref() {
                Some(h) if h.starts_with('#') && h.len() == 7 => u32::from_str_radix(&h[1..], 16).map(Color::hex).unwrap_or(t.accent),
                tok => event_colors(tok, t.dark).accent,
            };
            g.circle(ix + 4.0 + 14.0 + 8.0 + 4.0, y + h / 2.0, 4.0, col);
            let is_ics = c.provider_id.as_deref() == Some("ics") || c.id.starts_with(crate::ics::ID_PREFIX);
            let badge = if c.is_default { self.tr.s.default_cal } else if is_ics { "ICS" } else if c.can_edit { "" } else { self.tr.s.read_only };
            let bw = if badge.is_empty() { 0.0 } else { g.measure(badge, 11.0, 400) + 4.0 };
            let nx = ix + 4.0 + 14.0 + 8.0 + 8.0 + 8.0;
            g.text(&c.name, 12.5, 400, nx, y, iw - (nx - ix) - bw - 8.0, h, t.ink, Align::Left);
            if bw > 0.0 { g.text(badge, 11.0, 400, ix + iw - 4.0 - bw, y, bw, h, t.muted, Align::Right); }
            f.hit(ix, y, iw, h, Act::ToggleCal(c.id.clone()));
            y += h + 4.0;
        }
        y -= 4.0;
        y += self.divider(g, t, ix, y, iw);
        y += self.toggle_row(g, f, t, ix, y, iw, self.st.show_declined, self.tr.s.show_declined, Act::ToggleDeclined);
        y += self.divider(g, t, ix, y, iw);
        let hov = f.hov(ix, y, iw, 28.0);
        if hov { g.fill_rr(ix, y, iw, 28.0, 6.0, t.surface_hover); }
        g.icon("plus", ix + 4.0, y + 7.0, 14.0, t.accent, 1.9);
        g.text(self.tr.s.add_ics_link, 12.0, 500, ix + 4.0 + 14.0 + 8.0, y, iw - 30.0, 28.0, t.accent, Align::Left);
        f.hit(ix, y, iw, 28.0, Act::AddIcs);
        g.pop_layer();
    }

    fn select_box(&self, g: &Gfx, f: &mut Frame, t: &Theme, right: f32, y: f32, label: &str, options: &[String], act: Act, open: bool) -> (f32, f32) {
        let widest = options.iter().map(|o| g.measure(o, 12.0, 400)).fold(0.0f32, f32::max);
        let bw = widest + 8.0 + 22.0 + 4.0;
        let bx = right - bw;
        let hov = f.hov(bx, y, bw, 26.0);
        g.fill_rr(bx, y, bw, 26.0, 6.0, if hov || open { t.surface_hover } else { t.surface });
        g.stroke_rr(bx, y, bw, 26.0, 6.0, if open { t.accent } else { t.border_strong }, 1.0);
        g.text(label, 12.0, 400, bx + 8.0, y, bw - 26.0, 26.0, t.ink, Align::Left);
        g.icon("down", bx + bw - 8.0 - 11.0, y + 7.5, 11.0, t.ink, 2.8);
        f.hit(bx, y, bw, 26.0, act);
        (bx, bw)
    }

    fn settings_popover(&self, g: &Gfx, f: &mut Frame, t: &Theme, w: f32) {
        let pw = 276.0;
        let (px, py) = (w - 12.0 - pw, 42.0);
        // 2.0.13: one more line under the shortcut when it is not registered
        let ph = 12.0 + 17.5 + 10.0 + (30.0 + 10.0) + 4.0 * (26.0 + 10.0) + 27.5 + 21.0 + 17.0 + 8.0 + 17.0 + 21.0 + 12.5 * 1.35 + 12.0 + 12.0 + if self.hotkey_ok { 0.0 } else { 18.0 };
        self.pop_frame(g, f, t, px, py, pw, ph, true);
        let s = self.tr.s;
        let (ix, iw) = (px + 12.0, pw - 24.0);
        let right = ix + iw;
        let mut y = py + 12.0;
        g.text(s.settings, 12.5, 600, ix, y, iw, 17.5, t.ink, Align::Left);
        y += 17.5 + 10.0;
        // theme: segmented small
        g.text(s.theme, 12.5, 400, ix, y, 110.0, 30.0, t.ink2, Align::Left);
        let opts = [(s.auto, 0u8), (s.dark, 1), (s.light, 2)];
        let cur = match self.st.theme.as_str() { "dark" => 1, "light" => 2, _ => 0 };
        let ws: Vec<f32> = opts.iter().map(|(l, _)| g.measure(l, 11.5, 600) + 18.0).collect();
        let sw = ws.iter().sum::<f32>() + 6.0;
        let sx = right - sw;
        g.fill_rr(sx, y, sw, 30.0, 7.0, t.surface);
        g.stroke_rr(sx, y, sw, 30.0, 7.0, t.border, 1.0);
        let mut bx = sx + 3.0;
        for (i, (lbl, k)) in opts.iter().enumerate() {
            let on = *k == cur;
            let hv = f.hov(bx, y + 3.0, ws[i], 24.0);
            if on { g.fill_rr(bx, y + 3.0, ws[i], 24.0, 5.0, t.seg_active); } else if hv { g.fill_rr(bx, y + 3.0, ws[i], 24.0, 5.0, t.surface_hover); }
            g.text(lbl, 11.5, if on { 600 } else { 500 }, bx, y + 3.0, ws[i], 24.0, if on { t.ink } else { t.ink2 }, Align::Center);
            f.hit(bx, y + 3.0, ws[i], 24.0, Act::SetTheme(*k));
            bx += ws[i];
        }
        y += 30.0 + 10.0;
        // language
        g.text(s.language, 12.5, 400, ix, y, 120.0, 26.0, t.ink2, Align::Left);
        let li = crate::i18n::LANGS.iter().position(|l| *l == self.tr.lang).unwrap_or(1);
        let lang_opts: Vec<String> = LANG_NAMES.iter().map(|x| x.to_string()).collect();
        let lang_box = self.select_box(g, f, t, right, y, LANG_NAMES[li], &lang_opts, Act::OpenMenu(1), self.menu == 1);
        let lang_y = y;
        y += 26.0 + 10.0;
        // reminders
        g.text(s.reminders, 12.5, 400, ix, y, 120.0, 26.0, t.ink2, Align::Left);
        let rem = reminder_label(self.st.reminder_lead_minutes, self.tr.x.reminder_off, self.tr.x.minutes);
        let rem_opts: Vec<String> = [0u32, 5, 10, 15].iter().map(|m| reminder_label(*m, self.tr.x.reminder_off, self.tr.x.minutes)).collect();
        let rem_box = self.select_box(g, f, t, right, y, &rem, &rem_opts, Act::OpenMenu(2), self.menu == 2);
        let rem_y = y;
        y += 26.0 + 10.0;
        // ICS
        g.text(s.ics_feeds, 12.5, 400, ix, y, 120.0, 26.0, t.ink2, Align::Left);
        let n_feeds = self.st.ics_feeds.len();
        let manage = if n_feeds == 0 { s.manage_ics_zero.to_string() } else { Tr::fill(s.manage_ics, n_feeds) };
        let lbl = manage.as_str();
        let bw = g.measure(lbl, 12.0, 500) + 20.0;
        let hv = f.hov(right - bw, y, bw, 26.0);
        g.fill_rr(right - bw, y, bw, 26.0, 6.0, if hv { t.surface_hover } else { t.surface });
        g.stroke_rr(right - bw, y, bw, 26.0, 6.0, t.border_strong, 1.0);
        g.text(lbl, 12.0, 500, right - bw, y, bw, 26.0, t.ink, Align::Center);
        f.hit(right - bw, y, bw, 26.0, Act::AddIcs);
        y += 26.0 + 10.0;
        // shortcut keycap
        g.text(s.shortcut, 12.5, 400, ix, y, 140.0, 26.0, t.ink2, Align::Left);
        let key = if self.capturing_hotkey { s.shortcut_press.to_string() } else { self.st.rust_hotkey.clone() };
        let kw = g.measure(&key, 11.5, 500) + 18.0;
        let kx = right - kw;
        let hv = f.hov(kx, y, kw, 26.0);
        let cap = self.capturing_hotkey;
        g.fill_rr(kx, y, kw, 26.0, 6.0, if cap { t.accent_soft } else if hv { t.surface_hover } else { t.surface });
        let taken = !self.hotkey_ok && !cap;
        g.stroke_rr(kx, y, kw, 26.0, 6.0, if cap { t.accent } else if taken { t.danger } else { t.border_strong }, 1.0);
        g.text(&key, 11.5, 500, kx, y, kw, 26.0, if cap { t.accent } else if taken { t.danger } else { t.ink }, Align::Center);
        f.hit(kx, y, kw, 26.0, Act::CaptureHotkey);
        y += 26.0 + 10.0;
        // 2.0.13: the shortcut is taken by another app (it does nothing until changed)
        if !self.hotkey_ok {
            g.text(s.shortcut_conflict, 11.5, 500, ix, y - 6.0, iw, 16.0, t.danger, Align::Right);
            y += 18.0;
        }
        // start with Windows
        y += self.toggle_row(g, f, t, ix, y, iw, self.st.auto_start, s.auto_start, Act::ToggleAutostart);
        y += self.divider(g, t, ix, y, iw);
        // meta (margin-top 8 collapses into the divider's 10)
        g.text(s.provider, 12.0, 400, ix, y, iw / 2.0, 17.0, t.muted, Align::Left);
        let feeds_on = self.st.ics_feeds.iter().any(|f| f.enabled);
        let provider = match (self.has_workiq, feeds_on) { (true, true) => "Work IQ + ICS", (true, false) => "Work IQ MCP", (false, true) => "ICS", (false, false) => "-" };
        g.text(provider, 12.0, 500, ix + iw / 2.0, y, iw / 2.0, 17.0, t.ink2, Align::Right);
        y += 17.0 + 8.0;
        // version + "Check" (v1.3 UpdateChecker); when newer, the button opens the release page
        g.text(&format!("{} {}", s.version_label, self.version), 12.0, 400, ix, y, iw / 2.0, 17.0, t.muted, Align::Left);
        let (ulbl, act, accent) = match (&self.update, self.update_busy) {
            (_, true) => (s.checking_update.to_string(), Act::Swallow, false),
            (Some(Ok(u)), _) if u.newer => (Tr::fill(s.update_available, &u.latest), Act::OpenRelease, true),
            (Some(Ok(_)), _) => (s.up_to_date.to_string(), Act::CheckUpdate, false),
            (Some(Err(_)), _) => (s.update_check_failed.to_string(), Act::CheckUpdate, false),
            (None, _) => (s.check_update.to_string(), Act::CheckUpdate, false),
        };
        let uw = g.measure(&ulbl, 11.5, 500) + 16.0;
        let ux = right - uw;
        let hv = f.hov(ux, y - 3.0, uw, 23.0);
        g.fill_rr(ux, y - 3.0, uw, 23.0, 6.0, if accent { t.accent_soft } else if hv { t.surface_hover } else { t.surface });
        g.stroke_rr(ux, y - 3.0, uw, 23.0, 6.0, if accent { t.accent } else { t.border_strong }, 1.0);
        g.text(&ulbl, 11.5, 500, ux, y - 3.0, uw, 23.0, if accent { t.accent } else { t.ink }, Align::Center);
        f.hit(ux, y - 3.0, uw, 23.0, act);
        y += 17.0;
        y += self.divider(g, t, ix, y, iw);
        let qh = 12.5 * 1.35 + 12.0;
        let hv = f.hov(ix, y, iw, qh);
        if hv { g.fill_rr(ix, y, iw, qh, 6.0, t.danger.with_alpha(0.12)); }
        g.text(s.quit, 12.5, 500, ix + 4.0, y, iw - 8.0, qh, t.danger, Align::Left);
        f.hit(ix, y, iw, qh, Act::Quit);
        // dropdown menus last (on top)
        if self.menu == 1 {
            let items: Vec<(String, Act, bool)> = LANG_NAMES.iter().enumerate().map(|(i, n)| (n.to_string(), Act::SetLang(i), i == li)).collect();
            self.menu_list(g, f, t, lang_box.0, lang_y + 30.0, lang_box.1.max(120.0), &items);
        } else if self.menu == 2 {
            let items: Vec<(String, Act, bool)> = [0u32, 5, 10, 15].iter().map(|m| (reminder_label(*m, self.tr.x.reminder_off, self.tr.x.minutes), Act::SetReminder(*m), *m == self.st.reminder_lead_minutes)).collect();
            self.menu_list(g, f, t, rem_box.0, rem_y + 30.0, rem_box.1.max(90.0), &items);
        }
        g.pop_layer();
    }

    fn menu_list(&self, g: &Gfx, f: &mut Frame, t: &Theme, x: f32, y: f32, w: f32, items: &[(String, Act, bool)]) {
        let x = x.min(self.w - 12.0 - w);
        let h = items.len() as f32 * 26.0 + 8.0;
        g.shadow(x, y, w, h, 8.0, t.shadow, 12.0, 8.0);
        g.fill_rr(x, y, w, h, 8.0, t.popover);
        g.stroke_rr(x, y, w, h, 8.0, t.border_strong, 1.0);
        f.hit(x, y, w, h, Act::Swallow);
        for (i, (lbl, act, on)) in items.iter().enumerate() {
            let iy = y + 4.0 + i as f32 * 26.0;
            let hv = f.hov(x + 4.0, iy, w - 8.0, 26.0);
            if *on { g.fill_rr(x + 4.0, iy, w - 8.0, 26.0, 5.0, t.accent_soft); } else if hv { g.fill_rr(x + 4.0, iy, w - 8.0, 26.0, 5.0, t.surface_hover); }
            g.text(lbl, 12.0, if *on { 600 } else { 400 }, x + 12.0, iy, w - 24.0, 26.0, if *on { t.accent } else { t.ink }, Align::Left);
            f.hit(x + 4.0, iy, w - 8.0, 26.0, act.clone());
        }
    }

    fn month_popover(&self, g: &Gfx, f: &mut Frame, t: &Theme) {
        let (px, pw) = (12.0, 252.0);
        let py = if self.month_for_create { (self.h - 8.0 - 308.0 + 14.0 + 28.0 + 12.0 + 32.0 + 10.0 + 32.0 + 4.0).min(self.h - 12.0 - 266.0) } else { 116.0 };
        let cw = (pw - 24.0 - 6.0 * 2.0) / 7.0;
        let ph = 12.0 + 36.0 + 8.0 + 15.0 + 4.0 + 6.0 * 28.0 + 5.0 * 2.0 + 12.0;
        self.pop_frame(g, f, t, px, py, pw, ph, false);
        let (ix, iw) = (px + 12.0, pw - 24.0);
        let mut y = py + 12.0;
        for (x, icon, act) in [(ix, "left", Act::MonthPrev), (ix + iw - 28.0, "right", Act::MonthNext)] {
            let hv = f.hov(x, y + 4.0, 28.0, 28.0);
            if hv { g.fill_rr(x, y + 4.0, 28.0, 28.0, 6.0, t.surface_hover); }
            g.icon(icon, x + 8.0, y + 12.0, 12.0, if hv { t.ink } else { t.ink2 }, 1.8);
            f.hit(x, y + 4.0, 28.0, 28.0, act);
        }
        let first = self.month_view.with_day(1).unwrap();
        g.text(&self.tr.month_year(first), 13.0, 600, ix + 28.0, y, iw - 56.0, 36.0, t.ink, Align::Center);
        y += 36.0 + 8.0;
        for i in 0..7 {
            g.text(self.tr.weekdays_short[i], 11.0, 400, ix + i as f32 * (cw + 2.0), y, cw, 15.0, t.muted, Align::Center);
        }
        y += 15.0 + 4.0;
        let start = layout::week_start(first);
        let today = self.now().date_naive();
        let sel = if self.month_for_create { self.form.date } else { self.sel };
        for r in 0..6 {
            for c in 0..7 {
                let d = start + Duration::days((r * 7 + c) as i64);
                let x = ix + c as f32 * (cw + 2.0);
                let cy = y + r as f32 * 30.0;
                let outside = d.month() != first.month();
                let is_sel = d == sel;
                let hv = f.hov(x, cy, cw, 28.0);
                if is_sel { g.fill_rr(x, cy, cw, 28.0, 6.0, t.accent_solid); } else if hv { g.fill_rr(x, cy, cw, 28.0, 6.0, t.surface_hover); }
                let (col, wt) = if is_sel { (Color::hex(0xFFFFFF), 600) } else if d == today { (t.accent, 600) } else if outside { (t.muted.with_alpha(0.45), 400) } else { (t.ink, 400) };
                g.text(&d.day().to_string(), 12.0, wt, x, cy, cw, 28.0, col, Align::Center);
                f.hit(x, cy, cw, 28.0, Act::PickDate(d));
            }
        }
        g.pop_layer();
    }

    fn input(&self, g: &Gfx, f: &mut Frame, t: &Theme, x: f32, y: f32, w: f32, value: &str, ph: &str, field: Field, icon: Option<&str>) {
        let focused = self.focus == field;
        g.fill_rr(x, y, w, 32.0, 7.0, t.surface);
        g.stroke_rr(x, y, w, 32.0, 7.0, if focused { t.accent } else { t.border_strong }, 1.0);
        let tw = w - 20.0 - if icon.is_some() { 20.0 } else { 0.0 };
        let pre = if focused { self.ime.preedit.as_str() } else { "" };
        if value.is_empty() && pre.is_empty() {
            g.text(ph, 12.5, 400, x + 10.0, y, tw, 32.0, t.muted, Align::Left);
            if focused { self.caret(g, t, x + 10.0, y); f.caret = Some((x + 10.0, y + 9.0)); }
        } else if !pre.is_empty() {
            self.edit_text(g, f, t, x + 10.0, y, tw, value, pre, true);
        } else {
            // keep the end of long values visible while typing
            let vw = g.measure(value, 12.5, 400);
            let shown: String = if vw > tw && focused { let mut s: String = value.chars().rev().collect(); while g.measure(&s.chars().rev().collect::<String>(), 12.5, 400) > tw - 4.0 && !s.is_empty() { s.pop(); } s.chars().rev().collect() } else { value.to_string() };
            let qw = g.text(&shown, 12.5, 400, x + 10.0, y, tw, 32.0, t.ink, Align::Left);
            if focused { self.caret(g, t, x + 10.0 + qw + 1.0, y); f.caret = Some((x + 10.0 + qw + 1.0, y + 9.0)); }
        }
        if let Some(ic) = icon { g.icon(ic, x + w - 10.0 - 15.0, y + 8.5, 15.0, t.ink, 1.7); }
        f.hit(x, y, w, 32.0, if field == Field::None { Act::CreateDate } else { Act::Focus(field) });
    }

    pub fn create_sheet_height(&self) -> f32 {
        14.0 + 28.0 + 12.0 + 32.0 + 10.0 + 32.0 + 10.0 + 24.0 + 10.0 + 32.0 + 10.0 + 32.0 + if self.form.error.is_some() { 10.0 + 17.0 } else { 0.0 } + 10.0 + 6.0 + 32.0 + 14.0
    }

    fn create_sheet(&self, g: &Gfx, f: &mut Frame, t: &Theme, w: f32, h: f32) {
        let a = self.anim(self.pop_t0, 190.0);
        if a < 1.0 { f.animating = true; }
        g.fill_rect(0.0, 0.0, w, h, t.scrim.with_alpha(a));
        f.hit(0.0, 0.0, w, h, Act::CloseOverlay);
        let s = self.tr.s;
        let (sx, sw) = (8.0, w - 16.0);
        let sh = self.create_sheet_height();
        let sy = h - 8.0 - sh;
        g.set_opacity_layer(a, 12.0 * (1.0 - a), 0.98 + 0.02 * a, w / 2.0, sy + sh);
        g.shadow(sx, sy, sw, sh, 12.0, t.shadow, 16.0, 12.0);
        g.fill_rr(sx, sy, sw, sh, 12.0, t.popover);
        g.stroke_rr(sx, sy, sw, sh, 12.0, t.border_strong, 1.0);
        f.hit(sx, sy, sw, sh, Act::Swallow);
        let (ix, iw) = (sx + 14.0, sw - 28.0);
        let mut y = sy + 14.0;
        g.text(s.create_heading, 15.0, 600, ix, y, iw - 36.0, 28.0, t.ink, Align::Left);
        let cbx = ix + iw - 28.0;
        let hov = f.hov(cbx, y, 28.0, 28.0);
        if hov { g.fill_rr(cbx, y, 28.0, 28.0, 6.0, t.surface_hover); }
        g.icon("close", cbx + 6.0, y + 6.0, 16.0, if hov { t.ink } else { t.ink2 }, 2.0);
        f.hit(cbx, y, 28.0, 28.0, Act::CloseOverlay);
        y += 28.0 + 12.0;
        let fm = &self.form;
        self.input(g, f, t, ix, y, iw, &fm.title, s.title_placeholder, Field::Title, None);
        y += 32.0 + 10.0;
        // 1.3fr 0.85fr 0.85fr, gap 6
        let unit = (iw - 12.0) / 3.0;
        let (w1, w2) = (unit * 1.3, unit * 0.85);
        let date_txt = fm.date.format(self.tr.x.date_input).to_string();
        self.input(g, f, t, ix, y, w1, &date_txt, "", Field::None, Some("cal"));
        if fm.all_day {
            for (x, v) in [(ix + w1 + 6.0, &fm.start), (ix + w1 + 6.0 + w2 + 6.0, &fm.end)] {
                g.fill_rr(x, y, w2, 32.0, 7.0, t.surface.with_alpha(0.5));
                g.stroke_rr(x, y, w2, 32.0, 7.0, t.border, 1.0);
                g.text(v, 12.5, 400, x + 10.0, y, w2 - 20.0, 32.0, t.muted, Align::Left);
            }
        } else {
            self.input(g, f, t, ix + w1 + 6.0, y, w2, &fm.start, "--:--", Field::Start, Some("clock"));
            self.input(g, f, t, ix + w1 + 6.0 + w2 + 6.0, y, w2, &fm.end, "--:--", Field::End, Some("clock"));
        }
        y += 32.0 + 10.0;
        // quick durations, all day, Teams
        let mut x = ix;
        for (lbl, m) in [(self.tr.x.dur_30, 30i64), (self.tr.x.dur_60, 60)] {
            let cw = g.measure(lbl, 11.5, 400) + 16.0;
            let hv = f.hov(x, y, cw, 24.0);
            g.fill_rr(x, y, cw, 24.0, 6.0, if hv { t.surface_hover } else { t.surface });
            g.stroke_rr(x, y, cw, 24.0, 6.0, t.border_strong, 1.0);
            g.text(lbl, 11.5, 400, x, y, cw, 24.0, if hv { t.ink } else { t.ink2 }, Align::Center);
            f.hit(x, y, cw, 24.0, Act::Dur(m));
            x += cw + 8.0;
        }
        for (on, lbl, act) in [(fm.all_day, s.all_day, Act::ToggleAllDay), (fm.teams, s.teams_meeting, Act::ToggleTeams)] {
            let lw = g.measure(lbl, 12.0, 400);
            self.checkbox(g, t, x, y + 5.5, 13.0, on);
            g.text(lbl, 12.0, 400, x + 13.0 + 5.0, y, lw + 4.0, 24.0, t.ink2, Align::Left);
            f.hit(x, y, 13.0 + 5.0 + lw, 24.0, act);
            x += 13.0 + 5.0 + lw + 8.0;
        }
        y += 24.0 + 10.0;
        self.input(g, f, t, ix, y, iw, &fm.attendees, s.attendees_placeholder, Field::Attendees, None);
        y += 32.0 + 10.0;
        self.input(g, f, t, ix, y, iw, &fm.location, s.location_placeholder, Field::Location, None);
        y += 32.0;
        if let Some(e) = &fm.error {
            y += 10.0;
            g.text(e, 12.0, 400, ix, y, iw, 17.0, t.danger, Align::Left);
            y += 17.0;
        }
        y += 10.0 + 6.0;
        // footer: Outlook link left (only with Microsoft 365, like the flyout's), Cancel + Create right
        if self.has_workiq {
            let lw = g.measure(s.more_in_outlook, 11.5, 500) + 8.0;
            let hv = f.hov(ix, y + 6.0, lw, 20.0);
            g.text(s.more_in_outlook, 11.5, 500, ix + 4.0, y, lw, 32.0, t.accent, Align::Left);
            if hv { g.fill_rect(ix + 4.0, y + 23.0, lw - 8.0, 1.0, t.accent); }
            f.hit(ix, y + 6.0, lw, 20.0, Act::MoreInOutlook);
        }
        let create_lbl = if fm.busy { s.creating } else { s.create };
        let bw2 = g.measure(create_lbl, 12.5, 500) + 24.0;
        let bw1 = g.measure(s.cancel, 12.5, 500) + 24.0;
        let bx2 = ix + iw - bw2;
        let bx1 = bx2 - 6.0 - bw1;
        let hv1 = f.hov(bx1, y, bw1, 32.0);
        g.fill_rr(bx1, y, bw1, 32.0, 7.0, if hv1 { t.surface_hover } else { t.surface });
        g.stroke_rr(bx1, y, bw1, 32.0, 7.0, t.border_strong, 1.0);
        g.text(s.cancel, 12.5, 500, bx1, y, bw1, 32.0, t.ink, Align::Center);
        f.hit(bx1, y, bw1, 32.0, Act::CloseOverlay);
        let hv2 = f.hov(bx2, y, bw2, 32.0);
        g.fill_rr(bx2, y, bw2, 32.0, 7.0, if fm.busy { t.accent_solid.with_alpha(0.6) } else if hv2 { t.accent_solid_hover } else { t.accent_solid });
        g.text(create_lbl, 12.5, 500, bx2, y, bw2, 32.0, Color::hex(0xFFFFFF), Align::Center);
        f.hit(bx2, y, bw2, 32.0, Act::Create);
        g.pop_layer();
    }
}

impl App {
    pub fn ics_sheet_height(&self) -> f32 {
        let n = self.st.ics_feeds.len();
        let list = if n == 0 { 40.0 } else { self.ics_list_h() };
        list + self.ics_sheet_rest()
    }
    /// A client too short for the sheet with one feed row: the sheet fills the client, its title
    /// and its footer (the error, the privacy line and Add) stay put and the part between them
    /// (feeds, fields, colours) scrolls with the wheel as one
    pub fn ics_short(&self) -> bool { self.ics_sheet_height() > self.h - 16.0 }
    /// the scrolled part when short: every feed row, the fields and the colours
    fn ics_body_h(&self) -> f32 {
        let n = self.st.ics_feeds.len();
        let list = if n == 0 { 40.0 } else { n as f32 * 46.0 - 6.0 };
        list + 21.0 + 32.0 + 10.0 + 32.0 + 10.0 + 24.0 + 10.0
    }
    /// the footer when short: the error, then the privacy line and Add
    fn ics_foot_h(&self) -> f32 { let err = if self.ics.error.is_some() { 6.0 + 17.0 } else { 0.0 }; err + 4.0 + 32.0 + 14.0 }
    /// the room of the scrolled part when short (the title row takes 14 + 28 + 12)
    fn ics_body_room(&self) -> f32 { (self.h - 16.0 - 54.0 - self.ics_foot_h()).max(0.0) }
    /// the feeds sheet without its list
    fn ics_sheet_rest(&self) -> f32 {
        14.0 + 28.0 + 12.0 + 21.0 + 32.0 + 10.0 + 32.0 + 10.0 + 24.0 + if self.ics.error.is_some() { 10.0 + 17.0 } else { 0.0 } + 10.0 + 4.0 + 32.0 + 14.0
    }
    /// height of the feed list: whole rows that fit in the client with the rest of the sheet,
    /// one row at least, the wheel scrolls the others (2.0.5)
    pub fn ics_list_h(&self) -> f32 {
        let fit = ((self.h - 16.0 - self.ics_sheet_rest() + 6.0) / 46.0).floor().max(1.0) * 46.0 - 6.0;
        (self.st.ics_feeds.len() as f32 * 46.0 - 6.0).min(176.0).min(fit)
    }
    /// The keyboard moved to a field of a short sheet: scroll just enough to show it whole, 2 DIP
    /// clear of the lines drawn on the edges of the scrolled part (a field already shown that way
    /// keeps the scroll)
    pub fn ics_reveal_focus(&mut self) {
        if !self.ics_short() { return; }
        let n = self.st.ics_feeds.len();
        let list = if n == 0 { 40.0 } else { n as f32 * 46.0 - 6.0 };
        let top = list + 21.0 + match self.focus { Field::IcsUrl => 0.0, Field::IcsName => 42.0, _ => return };
        let (room, max) = (self.ics_body_room(), self.ics_scroll_max());
        // the margin shrinks when the room barely holds the field
        let pad = ((room - 32.0) / 2.0).clamp(0.0, 2.0);
        let (a, z) = (top - pad, top + 32.0 + pad);
        let sc = self.ics.scroll.clamp(0.0, max);
        let sc = if a < sc || room < z - a { a } else if z > sc + room { z - room } else { sc };
        self.ics.scroll = sc.clamp(0.0, max);
    }
    /// how far the wheel scrolls the feed list
    pub fn ics_scroll_max(&self) -> f32 {
        if self.ics_short() { return (self.ics_body_h() - self.ics_body_room()).max(0.0); }
        (self.st.ics_feeds.len() as f32 * 46.0 - 6.0 - self.ics_list_h()).max(0.0)
    }

    /// v1.3 ICS sheet: feeds (color dot cycles, host or error, delete), add form with swatches
    fn ics_sheet(&self, g: &Gfx, f: &mut Frame, t: &Theme, w: f32, h: f32) {
        let a = self.anim(self.pop_t0, 190.0);
        if a < 1.0 { f.animating = true; }
        g.fill_rect(0.0, 0.0, w, h, t.scrim.with_alpha(a));
        f.hit(0.0, 0.0, w, h, Act::CloseOverlay);
        let s = self.tr.s;
        let (sx, sw) = (8.0, w - 16.0);
        let short = self.ics_short();
        // on the bottom edge; a window too short for the whole sheet gets it from top to bottom
        let sh = if short { h - 16.0 } else { self.ics_sheet_height() };
        let sy = (h - 8.0 - sh).max(8.0);
        g.set_opacity_layer(a, 12.0 * (1.0 - a), 0.98 + 0.02 * a, w / 2.0, sy + sh);
        g.shadow(sx, sy, sw, sh, 12.0, t.shadow, 16.0, 12.0);
        g.fill_rr(sx, sy, sw, sh, 12.0, t.popover);
        g.stroke_rr(sx, sy, sw, sh, 12.0, t.border_strong, 1.0);
        f.hit(sx, sy, sw, sh, Act::Swallow);
        let (ix, iw) = (sx + 14.0, sw - 28.0);
        let mut y = sy + 14.0;
        g.text(s.ics_feeds, 15.0, 600, ix, y, iw - 36.0, 28.0, t.ink, Align::Left);
        let cbx = ix + iw - 28.0;
        let hov = f.hov(cbx, y, 28.0, 28.0);
        if hov { g.fill_rr(cbx, y, 28.0, 28.0, 6.0, t.surface_hover); }
        g.icon("close", cbx + 6.0, y + 6.0, 16.0, if hov { t.ink } else { t.ink2 }, 2.0);
        f.hit(cbx, y, 28.0, 28.0, Act::CloseOverlay);
        y += 28.0 + 12.0;
        // short: the part under the title is clipped (pixels and clicks) above the footer and
        // scrolled by the wheel
        let body_bot = sy + sh - self.ics_foot_h();
        let outer = f.clip;
        if short {
            g.clip(sx, y, sw, body_bot - y);
            f.clip = Some(R { x: sx, y, w: sw, h: body_bot - y }.clip_to(&R { x: 0.0, y: 0.0, w, h }));
            y -= self.ics.scroll.clamp(0.0, self.ics_scroll_max());
        }
        let feeds = &self.st.ics_feeds;
        if feeds.is_empty() {
            g.text_wrap(s.ics_empty, 12.0, 400, ix + 4.0, y + 4.0, iw - 8.0, 36.0, t.muted, Some(17.4));
            y += 40.0;
        } else {
            let list_h = if short { feeds.len() as f32 * 46.0 - 6.0 } else { self.ics_list_h() };
            if !short { g.clip(ix, y, iw, list_h); }
            // the hits are clipped like the pixels: a row below the list is not clickable, and
            // the wheel scrolls the list (2.0.5)
            // and to the client: a row above a short window is never a button (2.0.5)
            let prev = f.clip;
            f.clip = Some(R { x: ix, y, w: iw, h: list_h }.clip_to(&prev.unwrap_or(R { x: 0.0, y: 0.0, w, h })));
            let mut ry = if short { y } else { y - self.ics.scroll.clamp(0.0, self.ics_scroll_max()) };
            for fd in feeds.iter() {
                g.fill_rr(ix, ry, iw, 40.0, 8.0, t.surface);
                g.stroke_rr(ix, ry, iw, 40.0, 8.0, t.border, 1.0);
                let col = event_colors(Some(&fd.color_preset), t.dark).accent;
                let dh = f.hov(ix + 8.0, ry + 10.0, 20.0, 20.0);
                g.circle(ix + 8.0 + 10.0, ry + 20.0, if dh { 9.0 } else { 8.0 }, col);
                f.hit(ix + 8.0, ry + 10.0, 20.0, 20.0, Act::IcsCycle(fd.id.clone()));
                let tx = ix + 8.0 + 20.0 + 8.0;
                let tw = iw - (tx - ix) - 8.0 - 28.0 - 8.0;
                g.text(&fd.name, 12.5, 500, tx, ry + 4.0, tw, 17.0, t.ink, Align::Left);
                let err = self.cache.feed_errors.get(&fd.id).map(|e| self.ics_error_text(e));
                let host = self.ics.hosts.iter().find(|(id, _)| *id == fd.id).map(|x| x.1.clone()).unwrap_or_else(|| "ICS".into());
                g.text(err.as_deref().unwrap_or(&host), 11.0, 400, tx, ry + 21.0, tw, 15.0, if err.is_some() { t.danger } else { t.muted }, Align::Left);
                let bx = ix + iw - 8.0 - 28.0;
                let bh = f.hov(bx, ry + 6.0, 28.0, 28.0);
                if bh { g.fill_rr(bx, ry + 6.0, 28.0, 28.0, 6.0, t.danger.with_alpha(0.14)); }
                g.icon("close", bx + 7.0, ry + 13.0, 14.0, if bh { t.danger } else { t.ink2 }, 2.0);
                f.hit(bx, ry + 6.0, 28.0, 28.0, Act::IcsDelete(fd.id.clone()));
                ry += 46.0;
            }
            f.clip = prev;
            if !short { g.unclip(); }
            y += list_h;
        }
        y += self.divider(g, t, ix, y, iw);
        self.input(g, f, t, ix, y, iw, &self.ics.url, s.ics_url_placeholder, Field::IcsUrl, None);
        y += 32.0 + 10.0;
        self.input(g, f, t, ix, y, iw, &self.ics.name, s.ics_name_placeholder, Field::IcsName, None);
        y += 32.0 + 10.0;
        g.text(s.ics_color, 12.5, 400, ix, y, 120.0, 24.0, t.ink2, Align::Left);
        let mut cx = ix + iw - (crate::ics::COLORS.len() as f32 * 28.0 - 8.0);
        for (k, p) in crate::ics::COLORS.iter().enumerate() {
            let col = event_colors(Some(p), t.dark).accent;
            let on = self.ics.color == *p;
            if on { g.circle(cx + 10.0, y + 12.0, 13.5, t.ink); g.circle(cx + 10.0, y + 12.0, 12.0, t.popover); }
            g.circle(cx + 10.0, y + 12.0, if f.hov(cx, y + 2.0, 20.0, 20.0) { 10.5 } else { 10.0 }, col);
            f.hit(cx, y + 2.0, 20.0, 20.0, Act::IcsColor(k));
            cx += 28.0;
        }
        y += 24.0;
        if short {
            g.unclip();
            f.clip = outer;
            // a line where the scrolled part goes on, above or below
            let (sc, max) = (self.ics.scroll.clamp(0.0, self.ics_scroll_max()), self.ics_scroll_max());
            if sc > 0.5 { g.fill_rect(ix, sy + 54.0, iw, 1.0, t.border_strong); }
            if sc < max - 0.5 { g.fill_rect(ix, body_bot - 1.0, iw, 1.0, t.border_strong); }
            y = body_bot;
        }
        if let Some(e) = &self.ics.error {
            y += if short { 6.0 } else { 10.0 };
            g.text(e, 12.0, 400, ix, y, iw, 17.0, t.danger, Align::Left);
            y += 17.0;
        }
        y += if short { 4.0 } else { 10.0 + 4.0 };
        g.icon("lock", ix, y + 10.0, 12.0, t.ink2, 1.9);
        g.text(s.ics_privacy, 11.5, 400, ix + 17.0, y, iw - 120.0, 32.0, t.ink2, Align::Left);
        let lbl = if self.ics.busy { s.ics_validating } else { s.ics_add };
        let bw = g.measure(lbl, 12.5, 500) + 24.0;
        let bx = ix + iw - bw;
        let hv = f.hov(bx, y, bw, 32.0);
        g.fill_rr(bx, y, bw, 32.0, 7.0, if self.ics.busy { t.accent_solid.with_alpha(0.6) } else if hv { t.accent_solid_hover } else { t.accent_solid });
        g.text(lbl, 12.5, 500, bx, y, bw, 32.0, Color::hex(0xFFFFFF), Align::Center);
        f.hit(bx, y, bw, 32.0, Act::IcsSubmit);
        g.pop_layer();
    }

    /// error code of feeds.rs -> sentence in the UI language (host shown, never the URL)
    pub fn ics_error_text(&self, code: &str) -> String {
        let x = self.tr.x;
        let (k, arg) = code.split_once(':').unwrap_or((code, ""));
        match k {
            "bad-url" | "unsafe-redirect" | "private-host" => x.ics_bad_url.into(),
            "dup" => x.ics_duplicate.into(),
            "not-cal" => x.ics_not_calendar.into(),
            "too-big" => x.ics_too_big.into(),
            "too-complex" => x.ics_too_complex.into(),
            "net" | "timeout" | "redirects" => Tr::fill(x.ics_unreachable, if arg.is_empty() { "?" } else { arg }),
            "http" => Tr::fill(x.ics_http, arg),
            _ => x.sync_incomplete.into(),
        }
    }
}

/// An ICS error code as feeds.rs writes it, its argument included (a host, an HTTP status)
fn known_ics_code(code: &str) -> bool {
    let (k, arg) = code.split_once(':').unwrap_or((code, ""));
    match k {
        "bad-url" | "unsafe-redirect" | "private-host" | "dup" | "not-cal" | "too-big" | "too-complex" => arg.is_empty(),
        "net" | "timeout" | "redirects" => arg.is_empty() || crate::ics::host_ok(arg),
        "http" => arg.len() == 3 && arg.bytes().all(|b| b.is_ascii_digit()),
        _ => false,
    }
}

/// i18n::LANGS as the Settings list shows them; a beta language says so
pub const LANG_NAMES: [&str; 6] = ["Français", "English", "Español", "Nederlands", "Português", "简体中文"];
/// `minutes`: "{} min" (i18n X::minutes)
pub fn reminder_label(m: u32, off: &str, minutes: &str) -> String { if m == 0 { off.into() } else { Tr::fill(minutes, m) } }

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn r211_oof_prefix_follows_the_room_left_for_the_title() {
        // DIP widths: the three emoji with their gap 52, the palm with its gap 20, the title's
        // first 4 characters 26
        let pick = |avail: f32| oof_prefix(true, true, avail, 52.0, 20.0, 26.0);
        assert_eq!(pick(300.0), OofPrefix::Full);
        assert_eq!(pick(78.0), OofPrefix::Full, "three emoji + 4 characters fit exactly");
        assert_eq!(pick(77.9), OofPrefix::Palm, "one pixel short: the palm alone");
        assert_eq!(pick(46.0), OofPrefix::Palm);
        assert_eq!(pick(45.9), OofPrefix::None, "not even the palm + 4 characters: the title alone");
        assert_eq!(pick(0.0), OofPrefix::None);
        // a title shorter than 4 characters asks only for its own width
        assert_eq!(oof_prefix(true, true, 60.0, 52.0, 20.0, 8.0), OofPrefix::Full);
        // what each one draws: colour emoji before the title, nothing for None
        assert_eq!(OofPrefix::Full.emoji(), "\u{1F334}\u{1F30A}\u{2600}\u{FE0F}");
        assert_eq!(OofPrefix::Palm.emoji(), "\u{1F334}");
        assert_eq!(OofPrefix::None.emoji(), "");
    }

    /// 2.0.11: an app on 2026-12-16 10:00 with an all-day block and a timed block, both in the
    /// grey preset (so any yellow pixel is the sun emoji), shown as `show`
    fn app_oof(show: &str) -> App {
        let mut a = app_at("2026-12-16 10:00", 2, None);
        a.st.language = "en".into(); a.tr = crate::i18n::tr("en");
        a.mica = false;
        a.no_anim = true;
        let mut c = a.cache.clone();
        let mut hol = ev("hol", "main", "2026-12-16T00:00:00Z", "2026-12-17T00:00:00Z", true);
        hol.title = "Holidays".into();
        let mut den = ev("den", "main", "2026-12-16T11:00:00Z", "2026-12-16T12:00:00Z", false);
        den.title = "Dentist".into();
        for e in [&mut hol, &mut den] { e.show_as = Some(show.into()); e.color_preset = Some("preset14".into()); }
        c.events = vec![hol, den];
        let n = a.now_override;
        let mut b = App::new(c, "test", a.st.clone(), true);
        b.now_override = n; b.sel = a.sel; b.mica = false; b.no_anim = true;
        b
    }
    /// (sun-yellow pixels, every pixel) of one frame at 100 %
    fn draw_oof(g: &Gfx, a: &App) -> (usize, Vec<u8>) {
        let px = g.render_offscreen(a.w as u32, a.h as u32, 96.0, &mut |g| { let mut f = Frame::new((-1.0, -1.0)); a.draw(g, &mut f); }).unwrap();
        let yellow = px.chunks_exact(4).filter(|p| p[2] > 200 && p[1] > 140 && p[0] < 90).count();
        (yellow, px)
    }

    #[test]
    fn r211_out_of_office_blocks_draw_the_colour_emoji_and_nothing_else_changes() {
        let g = Gfx::new(false).unwrap();
        let (busy_y, busy_px) = draw_oof(&g, &app_oof("busy"));
        assert_eq!(busy_y, 0, "the grey fixture has no yellow of its own");
        // Day view: the all-day chip and the timed block get the sun (and the palm and sea)
        let (oof_y, _) = draw_oof(&g, &app_oof("OOF"));
        assert!(oof_y > 20, "out of office: the sun is drawn, {oof_y} yellow pixels");
        // Agenda rows
        let mut a = app_oof("oof"); a.view = View::Agenda; a.scroll = 0.0;
        let (ag_y, _) = draw_oof(&g, &a);
        let mut b = app_oof("busy"); b.view = View::Agenda; b.scroll = 0.0;
        assert!(ag_y > 20 && draw_oof(&g, &b).0 == 0, "agenda: {ag_y} yellow pixels");
        // the detail sheet title, over an empty day (no other block on screen)
        let mut a = app_oof("oof"); a.sel = a.sel + Duration::days(3); a.detail = Some(1);
        let mut b = app_oof("busy"); b.sel = b.sel + Duration::days(3); b.detail = Some(1);
        let (d_y, _) = draw_oof(&g, &a);
        assert!(d_y > 10 && draw_oof(&g, &b).0 == 0, "detail sheet: {d_y} yellow pixels");
        // no colour emoji font: not one pixel differs from the same blocks shown as busy
        let g2 = Gfx::new(false).unwrap();
        g2.emoji.set(Some(false));
        let (none_y, none_px) = draw_oof(&g2, &app_oof("oof"));
        assert_eq!(none_y, 0);
        let diff = none_px.chunks_exact(4).zip(busy_px.chunks_exact(4)).filter(|(x, y)| x != y).count();
        assert_eq!(diff, 0, "fallback: the title alone, exactly as before");
    }

    #[test]
    fn r211_frames_draw_the_emoji_from_a_cached_bitmap_never_from_the_font() {
        // the A/B of the first build: colour glyphs drawn by DirectWrite in the flyout cost
        // +12 MB and +22 ms per open. The flyout draws a bitmap made once (another process in
        // the shipped app); no frame asks DirectWrite for a colour glyph
        let g = Gfx::new(false).unwrap();
        let a = app_oof("oof");
        let _ = draw_oof(&g, &a);
        crate::gfx::COLOR_GLYPH_DRAWS.with(|c| c.set(0));
        let (y, _) = draw_oof(&g, &a);
        let mut b = app_oof("oof"); b.view = View::Agenda; b.scroll = 0.0;
        let _ = draw_oof(&g, &b);
        let n = crate::gfx::COLOR_GLYPH_DRAWS.with(|c| c.get());
        assert!(crate::gfx::EMOJI_BITMAP_DRAWS.with(|c| c.get()) > 0, "drawn from the bitmap");
        assert!(y > 20, "the emoji are still drawn: {y} yellow pixels");
        assert_eq!(n, 0, "colour glyph runs drawn by DirectWrite in the flyout's frames");
    }

    #[test]
    fn r211_emoji_cache_file_round_trips_and_refuses_damaged_files() {
        use crate::gfx::{EmojiSet, EmojiBmp};
        // 2.0.12: a file holds the eight bitmaps (emoji1 below), two of them with their own data here
        let mut set = super::reopen_tests::emoji_items(&super::reopen_tests::all_keys());
        set.items[0].1 = EmojiBmp { w: 3, h: 2, base: 1.5, adv: 2.5, px: (0..24).collect() };
        set.items[1].1 = EmojiBmp { w: 1, h: 1, base: 0.5, adv: 1.0, px: vec![1, 2, 3, 4] };
        let bytes = set.to_bytes();
        let back = EmojiSet::from_bytes(&bytes, 150).expect("round trip");
        assert_eq!(back.items.len(), 8);
        assert_eq!(back.items[0].1.px, (0..24).collect::<Vec<u8>>());
        assert_eq!((back.items[1].0, back.items[1].1.w, back.items[1].1.base), ((crate::gfx::OofPrefix::Palm, 115), 1, 0.5));
        assert!(EmojiSet::from_bytes(&bytes, 125).is_none(), "another scale's file");
        assert!(EmojiSet::from_bytes(&bytes[..bytes.len() - 1], 150).is_none(), "cut short");
        let mut big = bytes.clone(); big.push(0);
        assert!(EmojiSet::from_bytes(&big, 150).is_none(), "trailing bytes");
        let mut bad = bytes.clone(); bad[0] = b'X';
        assert!(EmojiSet::from_bytes(&bad, 150).is_none(), "not our file");
        assert!(EmojiSet::from_bytes(&[], 150).is_none());
        // a huge size in a damaged header is refused before any allocation
        let mut huge = bytes.clone();
        huge[14..18].copy_from_slice(&100_000u32.to_le_bytes());
        assert!(EmojiSet::from_bytes(&huge, 150).is_none(), "size out of range");
    }

    #[test]
    fn r211_a_wrapped_title_keeps_its_emoji_on_the_first_line_and_wraps_to_the_left_edge() {
        // the second build drew the palm one line too high on a two-line title (cut off by the
        // block), and indented every line of it
        let g = Gfx::new(false).unwrap();
        let (x, y, w) = (20.0f32, 40.0f32, 70.0f32);
        let px = g.render_offscreen(200, 120, 96.0, &mut |g| {
            g.clear(Color::hex(0x000000));
            g.text_wrap_p(OofPrefix::Palm, "Sick leave today", 12.0, 600, x, y, w, 30.0, Color::hex(0xFFFFFF), Some(15.0));
        }).unwrap();
        let at = |i: usize| (i % 200, i / 200);
        // colour: the palm (green or brown, never grey text)
        let col: Vec<(usize, usize)> = px.chunks_exact(4).enumerate().filter(|(_, p)| { let (mx, mn) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2])); mx as i32 - mn as i32 > 60 }).map(|(i, _)| at(i)).collect();
        assert!(!col.is_empty(), "the palm is drawn");
        let (y0, y1) = (col.iter().map(|p| p.1).min().unwrap(), col.iter().map(|p| p.1).max().unwrap());
        let cy = (y0 + y1) as f32 / 2.0;
        assert!(cy > y && cy < y + 15.0, "palm centre {cy} on the first line [{y}, {}]", y + 15.0);
        let x0 = col.iter().map(|p| p.0).min().unwrap() as f32;
        assert!(x0 >= x - 1.0 && x0 < x + 4.0, "palm starts at the left edge: {x0}");
        // grey text on the second line starts at the left edge, under the palm
        let line2: Vec<usize> = px.chunks_exact(4).enumerate().filter(|(i, p)| { let (_, yy) = at(*i); yy as f32 > y + 17.0 && (yy as f32) < y + 28.0 && p[0] > 120 && p[0].abs_diff(p[1]) < 20 }).map(|(i, _)| at(i).0).collect();
        assert!(!line2.is_empty(), "the title wraps to a second line");
        let lx = *line2.iter().min().unwrap() as f32;
        assert!(lx < x + 3.0, "the second line starts at the left edge, not indented: {lx}");
    }

    #[test]
    fn r211_emoji_bitmaps_are_cut_to_their_ink_and_must_be_in_colour() {
        use crate::gfx::trim_to_ink;
        // 6 x 2 BGRA, ink in columns 2 and 3 (one red pixel, one grey)
        let mut px = vec![0u8; 6 * 2 * 4];
        px[(2) * 4..(2) * 4 + 4].copy_from_slice(&[0, 0, 200, 255]);
        px[(6 + 3) * 4..(6 + 3) * 4 + 4].copy_from_slice(&[90, 90, 90, 255]);
        let (out, w, h) = trim_to_ink(&px, 6, 2).expect("ink in colour");
        assert_eq!((w, h), (4, 2), "the ink and a 1 px margin each side");
        assert_eq!(&out[4..8], &[0, 0, 200, 255], "column 2 is now column 1");
        assert_eq!(&out[(4 + 2) * 4..(4 + 2) * 4 + 4], &[90, 90, 90, 255]);
        // nothing drawn, or only grey (a font without colour glyphs): no emoji at all
        assert!(trim_to_ink(&vec![0u8; 6 * 2 * 4], 6, 2).is_none());
        let mut grey = vec![0u8; 6 * 2 * 4];
        grey[8..12].copy_from_slice(&[40, 40, 40, 255]);
        assert!(trim_to_ink(&grey, 6, 2).is_none(), "black-and-white glyphs never pass for the colour emoji");
    }

    #[test]
    fn r211_the_three_emoji_sit_close_together_as_in_the_mockup() {
        use crate::gfx::hcat_ink;
        // two trimmed glyphs (1 px margin each side): ink 2 px and 1 px wide, 1 px high
        let a = (vec![0, 0, 0, 0, 1, 1, 1, 255, 2, 2, 2, 255, 0, 0, 0, 0], 4u32);
        let b = (vec![0, 0, 0, 0, 3, 3, 3, 255, 0, 0, 0, 0], 3u32);
        let (px, w, adv) = hcat_ink(&[a, b], 1, 2);
        // margin, ink a (2), gap (2), ink b (1), margin
        assert_eq!((w, adv), (7, 5));
        let alpha: Vec<u8> = px.chunks_exact(4).map(|p| p[3]).collect();
        assert_eq!(alpha, vec![0, 255, 255, 0, 0, 255, 0]);
        assert_eq!(&px[20..24], &[3, 3, 3, 255]);
        // one glyph: unchanged
        let (_, w1, adv1) = hcat_ink(&[(vec![0, 0, 0, 0, 9, 9, 9, 255, 0, 0, 0, 0], 3)], 1, 2);
        assert_eq!((w1, adv1), (3, 1));
    }

    #[test]
    fn r211_no_prefix_on_other_events_or_without_the_colour_emoji_font() {
        assert_eq!(oof_prefix(false, true, 500.0, 52.0, 20.0, 26.0), OofPrefix::None, "not out of office");
        assert_eq!(oof_prefix(true, false, 500.0, 52.0, 20.0, 26.0), OofPrefix::None, "no colour emoji font: nothing extra, never boxes");
    }

    #[test]
    fn r3_cut_off_feed_and_meeting_buttons_take_no_click() {
        let mut f = Frame::new((-1.0, -1.0));
        f.clip = Some(R { x: 0.0, y: 0.0, w: 100.0, h: 100.0 });
        let k = EvKey("a".into(), 1);
        for a in [Act::Join(k.clone()), Act::Chat(k.clone()), Act::Rsvp(k.clone(), "accept"), Act::IcsDelete("ics:x".into()), Act::IcsCycle("ics:x".into())] {
            f.hits.clear();
            f.hit(10.0, 98.6, 28.0, 28.0, a.clone());
            f.hit(10.0, -27.0, 28.0, 28.0, a.clone());
            assert!(f.hits.is_empty(), "a sliver of {a:?} is not a button");
            f.hit(10.0, 50.0, 28.0, 28.0, a.clone());
            assert_eq!(f.hits.len(), 1, "{a:?} shown whole");
        }
        // ordinary content (an event card) stays clickable where it shows
        f.hits.clear();
        f.hit(0.0, 90.0, 100.0, 40.0, Act::Open(k));
        assert_eq!(f.hits[0].0.h, 10.0);
    }

    fn app_at(now: &str, synced_min_ago: i64, last_error: Option<&str>) -> App {
        let n = chrono::NaiveDateTime::parse_from_str(now, "%Y-%m-%d %H:%M").unwrap();
        let now = Local.from_local_datetime(&n).earliest().unwrap();
        let mut c = Cache::default();
        c.synced_at_utc = Some((now - Duration::minutes(synced_min_ago)).with_timezone(&chrono::Utc).to_rfc3339());
        c.last_error = last_error.map(String::from);
        // the default calendar, synced over the full window
        c.calendars = vec![crate::model::Calendar { id: "main".into(), name: "Calendar".into(), is_default: true, ..Default::default() }];
        let d = now.date_naive();
        c.add_coverage("main", d - Duration::days(7), d + Duration::days(35));
        let mut st = Settings::default();
        st.language = "fr".into();
        let mut a = App::new(c, "test", st, true);
        a.now_override = Some(now);
        a.sel = now.date_naive();
        a
    }

    #[test]
    fn bug8_copied_slots_say_when_data_is_doubtful() {
        // fresh and complete: no note
        let a = app_at("2026-12-16 10:00", 2, None);
        assert!(!a.slots_copy_text().contains("Données du"), "{}", a.slots_copy_text());
        // a failed or partial sync must never pass for free time
        let a = app_at("2026-12-16 10:00", 2, Some("2 page(s) en erreur"));
        let t = a.slots_copy_text();
        assert!(t.contains("Données du 09:58") && t.contains("incomplètes"), "{t}");
        // old cache
        let a = app_at("2026-12-16 10:00", 95, None);
        assert!(a.slots_copy_text().contains("Données du 08:25"), "{}", a.slots_copy_text());
        assert!(a.data_note().is_some(), "panel shows the same note");
        let mut a = app_at("2026-12-16 10:00", 2, None);
        a.sync_failed = true;
        assert!(a.slots_copy_text().contains("Données du 09:58"), "{}", a.slots_copy_text());
    }

    #[test]
    fn r210_a_failure_saved_by_the_last_run_shows_as_failed_at_the_next_start() {
        // 2.0.10 review B1: the worker saves a failed sync; the next start reads it from
        // cache.json and says so, with the events of the last good sync still on screen
        let mut a = app_at("2026-12-16 10:00", 2, None);
        let mut c = a.cache.clone();
        c.events = vec![ev("k", "main", "2026-12-16T13:00:00Z", "2026-12-16T13:30:00Z", false)];
        c.last_error = Some("workiq:exited".into());
        c.sync_failed = true;
        let n = a.now_override;
        a = App::new(c, "test", a.st.clone(), true);
        a.now_override = n;
        assert!(a.sync_failed, "the saved failure is the flyout's state");
        let note = a.data_note().unwrap_or_default();
        assert!(note.contains("dernière synchro en échec"), "{note}");
        assert_eq!(a.error_bar_text().as_deref(), Some(a.tr.x.workiq_failed), "the warning bar names it");
        assert_eq!(a.cache.events.len(), 1, "no event lost");
        // a partial sync saved (a page missing) stays "incomplete", not "failed"
        let mut c = a.cache.clone();
        c.last_error = Some("workiq:pages:1".into());
        c.sync_failed = false;
        let mut b = App::new(c, "test", a.st.clone(), true);
        b.now_override = n;
        assert!(!b.sync_failed && b.data_note().unwrap_or_default().contains("incomplètes"));
    }

    fn sub_ev(loc: Option<&str>, org: Option<&str>) -> Event {
        let mut e = ev("s1", "main", "2026-12-16T11:00:00Z", "2026-12-16T12:00:00Z", false);
        e.location = loc.map(String::from);
        e.organizer_name = org.map(String::from);
        e
    }

    #[test]
    fn r214_agenda_card_has_no_second_line_for_an_ics_event_without_location_or_organizer() {
        // an ICS feed stores a missing location and organizer as "" (tests/golden/ics.json)
        let e = sub_ev(Some(""), Some(""));
        assert_eq!(card_subtitle(&e), None);
        assert_eq!(agenda_row_h(&e), 36.0);
    }

    #[test]
    fn r214_agenda_card_no_location_and_an_empty_organizer_is_one_line() {
        let e = sub_ev(None, Some(""));
        assert_eq!(card_subtitle(&e), None);
        assert_eq!(agenda_row_h(&e), 36.0);
    }

    #[test]
    fn r214_agenda_card_blank_location_and_organizer_count_as_none() {
        let e = sub_ev(Some("  \t"), Some(" "));
        assert_eq!(card_subtitle(&e), None);
        assert_eq!(agenda_row_h(&e), 36.0);
    }

    #[test]
    fn r214_agenda_card_empty_location_falls_back_to_the_organizer() {
        let e = sub_ev(Some(""), Some("Alice"));
        assert_eq!(card_subtitle(&e), Some("Alice"));
        assert_eq!(agenda_row_h(&e), 52.0);
    }

    #[test]
    fn r214_agenda_card_location_comes_before_the_organizer() {
        let e = sub_ev(Some("Room 1"), Some("Alice"));
        assert_eq!(card_subtitle(&e), Some("Room 1"));
        assert_eq!(agenda_row_h(&e), 52.0);
    }

    #[test]
    fn r214_agenda_content_is_16_dip_shorter_per_ics_event_without_location_or_organizer() {
        let mut a = app_at("2026-12-16 10:00", 2, None);
        a.view = View::Agenda;
        let mut c = a.cache.clone();
        c.events = vec![sub_ev(Some("Room 1"), Some("Alice")), sub_ev(Some("Room 1"), Some("Alice"))];
        c.events[1].id = "s2".into();
        let n = a.now_override;
        let mut two = App::new(c.clone(), "test", a.st.clone(), true);
        two.now_override = n; two.sel = a.sel; two.view = View::Agenda;
        let h2 = two.body_height(&two.body_model());
        for e in c.events.iter_mut() { e.location = Some(String::new()); e.organizer_name = Some(String::new()); }
        let mut one = App::new(c, "test", a.st.clone(), true);
        one.now_override = n; one.sel = a.sel; one.view = View::Agenda;
        let h1 = one.body_height(&one.body_model());
        assert_eq!(h2 - h1, 32.0, "two empty-metadata ICS events: 2 x 16 DIP less ({h2} -> {h1})");
    }

    #[test]
    fn r214_all_day_label_fits_a_one_line_agenda_card_in_every_language() {
        // an all-day ICS event without location or organizer is now a 36 DIP card: its wrapped
        // "All day" label (74 DIP wide, 15 DIP lines) must stay at 2 lines or less
        let g = Gfx::new(false).unwrap();
        for l in crate::i18n::LANGS {
            let t = crate::i18n::tr(l);
            let lines = g.measure_wrap_lh(t.all_day, 11.5, 400, 74.0, 15.0) / 15.0;
            let th = g.measure_wrap(t.all_day, 11.5, 400, 74.0);
            assert!(lines <= 2.0 && th <= 36.0 - 4.0, "{l}: \"{}\" takes {lines} lines, {th} DIP", t.all_day);
        }
    }

    fn ev(id: &str, cal: &str, start: &str, end: &str, all_day: bool) -> Event {
        let mut e = Event { id: id.into(), calendar_id: Some(cal.into()), title: format!("T {id}"), start_utc: start.into(), end_utc: end.into(), is_all_day: all_day, show_as: Some("busy".into()), ..Default::default() };
        e.finalize();
        e
    }

    #[test]
    fn bug22_dates_outside_the_synced_window_are_never_free() {
        let mut a = app_at("2026-12-16 10:00", 2, None);
        a.st.language = "en".into(); a.tr = crate::i18n::tr("en");
        a.sel = NaiveDate::from_ymd_opt(2027, 2, 1).unwrap();
        let t = a.slots_copy_text();
        assert!(!t.contains("09:00"), "a date nobody synced must not read as a free day: {t}");
        assert!(a.data_note().is_some(), "the panel says so");
        // inside the window: unchanged
        a.sel = NaiveDate::from_ymd_opt(2026, 12, 17).unwrap();
        assert!(a.slots_copy_text().contains("09:00"), "{}", a.slots_copy_text());
    }

    #[test]
    fn bug23_a_feed_deleted_during_a_sync_does_not_come_back() {
        let mut a = app_at("2026-12-16 10:00", 2, None);
        let mut c = a.cache.clone();
        c.calendars.push(crate::model::Calendar { id: "ics:aaaa11112222".into(), name: "Home".into(), provider_id: Some("ics".into()), ..Default::default() });
        c.events.push(ev("ics:aaaa11112222::x::1", "ics:aaaa11112222", "2026-12-16T12:00:00Z", "2026-12-16T13:00:00Z", false));
        // settings no longer list the feed (deleted while the worker was syncing)
        a.st.ics_feeds.clear();
        a.set_cache(c);
        assert!(a.cache.events.iter().all(|e| !e.id.starts_with("ics:aaaa")), "events of a deleted feed are dropped");
        assert!(a.cache.calendars.iter().all(|x| x.id != "ics:aaaa11112222"));
    }

    #[test]
    fn bug24_fresh_reopen_closes_every_overlay() {
        let mut a = app_at("2026-12-16 10:00", 2, None);
        a.cache.events.push(ev("e1", "", "2026-12-16T12:00:00Z", "2026-12-16T13:00:00Z", false));
        a.refresh_visible();
        a.detail = Some(0); a.slots_open = true; a.pop = Pop::Settings; a.menu = 1; a.month_for_create = true; a.capturing_hotkey = true; a.focus = Field::Title;
        a.reopen_fresh();
        assert!(a.detail.is_none() && !a.slots_open && a.pop == Pop::None && a.menu == 0 && !a.month_for_create && !a.capturing_hotkey && a.focus == Field::None);
    }

    #[test]
    fn bug13_the_warning_bar_is_a_sentence_in_the_ui_language() {
        let mut a = app_at("2026-12-16 10:00", 2, Some("workiq:pages:2 | Home (calendar.example): http:503"));
        a.st.language = "en".into(); a.tr = crate::i18n::tr("en");
        // a feed of the settings (2.0.5 list: other names are never shown)
        a.st.ics_feeds.push(crate::model::IcsFeed { id: "ics:home11112222".into(), name: "Home".into(), enabled: true, ..Default::default() });
        let t = a.error_bar_text().unwrap();
        assert!(!t.contains("workiq:") && !t.contains("http:503"), "{t}");
        assert!(t.contains("Home (calendar.example)"), "the feed is named: {t}");
    }

    #[test]
    fn free_slots_and_the_day_view_agree_on_the_default_calendar() {
        let mut a = app_at("2026-12-16 08:00", 2, None);
        a.st.language = "en".into(); a.tr = crate::i18n::tr("en");
        a.cache.calendars = vec![crate::model::Calendar { id: "main".into(), name: "Calendar".into(), is_default: true, ..Default::default() }, crate::model::Calendar { id: "other".into(), name: "Other".into(), ..Default::default() }];
        // no explicit choice = default calendar only; an all-day event of another calendar is not shown...
        a.cache.events.push(ev("x", "other", "2026-12-16T00:00:00Z", "2026-12-17T00:00:00Z", true));
        a.refresh_visible();
        assert!(a.vis.is_empty());
        // ...so it must not eat the whole day in free slots either
        assert!(a.slots_copy_text().contains("09:00"), "{}", a.slots_copy_text());
    }

    // ---- 2.0.5 ----

    fn en(mut a: App) -> App { a.st.language = "en".into(); a.tr = crate::i18n::tr("en"); a }

    #[test]
    fn tek2_old_error_texts_and_the_no_source_code_are_shown_as_sentences() {
        let a = en(app_at("2026-12-16 10:00", 2, Some("legacy status with private subject")));
        assert_eq!(a.error_bar_text().as_deref(), Some("Sync incomplete"));
        let mut a = en(app_at("2026-12-16 10:00", 2, Some("no-source")));
        assert!(a.error_bar_text().unwrap().starts_with("No active calendar source"));
        a.st.language = "fr".into(); a.tr = crate::i18n::tr("fr");
        assert!(a.error_bar_text().unwrap().starts_with("Aucune source"), "follows a language switch");
    }

    #[test]
    fn l205_scrolling_does_not_rebuild_the_day_for_the_empty_day_check() {
        let mut a = en(app_at("2026-12-16 08:00", 2, None));
        let _ = a.content_scroll_key();
        BODY_BUILDS.with(|c| c.set(0));
        for k in 0..60 { a.scroll = k as f32 * 7.0; let _ = a.content_scroll_key(); }
        assert_eq!(BODY_BUILDS.with(|c| c.get()), 0, "60 scroll frames of the same day");
        // a new day or new data is checked again
        a.sel = a.sel + Duration::days(1);
        let _ = a.content_scroll_key();
        assert_eq!(BODY_BUILDS.with(|c| c.get()), 1);
    }

    #[test]
    fn l205_a_request_never_answered_frees_its_button() {
        let mut a = en(app_at("2026-12-16 10:00", 2, None));
        let t0 = Instant::now();
        a.syncing = true; a.form.busy = true; a.ics.busy = true; a.update_busy = true;
        assert!(!a.busy_watchdog(t0), "just sent");
        assert!(!a.busy_watchdog(t0 + std::time::Duration::from_secs(60)), "a slow answer is still awaited");
        assert!(a.busy_watchdog(t0 + BUSY_LIMIT + std::time::Duration::from_secs(1)));
        assert!(!a.syncing && !a.ics.busy && !a.update_busy, "every button can be used again");
        assert!(a.form.busy, "except a meeting being created: it is never sent twice");
        assert!(a.sync_failed, "the refresh that never came back is a failed sync");
        // a request sent later gets its own time
        a.syncing = true;
        assert!(!a.busy_watchdog(t0 + BUSY_LIMIT + std::time::Duration::from_secs(2)));
    }

    #[test]
    fn l205_the_tooltip_trusts_only_fresh_whole_data_for_today() {
        let a = en(app_at("2026-12-16 10:00", 2, None));
        assert!(a.tip_trusted(), "known today, synced 2 min ago, nothing missing");
        let a = en(app_at("2026-12-16 10:00", 2, Some("workiq:pages:1")));
        assert!(a.today_known() && !a.tip_trusted(), "a partial sync is not \"clear for today\"");
        let a = en(app_at("2026-12-16 10:00", 4 * 24 * 60, None));
        assert!(!a.tip_trusted(), "four-day-old data is not \"clear for today\"");
    }

    #[test]
    fn l205_a_warning_with_a_colon_is_shown_only_for_a_known_feed_and_code() {
        let mut a = en(app_at("2026-12-16 10:00", 2, Some("Private subject: legacy failure")));
        a.st.ics_feeds.push(crate::model::IcsFeed { id: "ics:home11112222".into(), name: "Home".into(), enabled: true, ..Default::default() });
        assert_eq!(a.error_bar_text().as_deref(), Some("Sync incomplete"), "an old text with a colon is never shown");
        a.cache.last_error = Some("Other (x.example): not-cal".into());
        assert_eq!(a.error_bar_text().as_deref(), Some("Sync incomplete"), "not a feed of the settings");
        a.cache.last_error = Some("Home (a.example): http:<b>private</b>".into());
        assert_eq!(a.error_bar_text().as_deref(), Some("Sync incomplete"), "a code with an argument it never has");
        a.cache.last_error = Some("Home (a.example): http:503".into());
        let t = a.error_bar_text().unwrap();
        assert!(t.starts_with("Home (a.example): ") && t.contains("503") && t != "Home (a.example): Sync incomplete", "{t}");
        a.cache.last_error = Some("Home: bad-url".into());
        assert!(a.error_bar_text().unwrap().starts_with("Home: "));
    }

    #[test]
    fn tek2_a_calendar_turned_on_but_not_synced_is_never_free() {
        let mut a = en(app_at("2026-12-16 08:00", 2, None));
        a.cache.calendars.push(crate::model::Calendar { id: "b".into(), name: "B".into(), ..Default::default() });
        a.st.enabled_calendar_ids = vec!["main".into(), "b".into()];
        let t = a.slots_copy_text();
        assert!(!t.contains("09:00") && t.contains("Not synced yet"), "{t}");
        // once B's window came back, the day is known
        let d = a.now().date_naive();
        a.cache.add_coverage("b", d, d + Duration::days(8));
        assert!(a.slots_copy_text().contains("09:00"), "{}", a.slots_copy_text());
    }

    #[test]
    fn tek2_three_workdays_check_the_dates_they_show() {
        // known through Sun 27 Dec (window [.., 28 Dec))
        let mut a = en(app_at("2026-12-21 08:00", 2, None));
        a.cache.coverage.clear();
        a.cache.add_coverage("main", NaiveDate::from_ymd_opt(2026, 12, 14).unwrap(), NaiveDate::from_ymd_opt(2026, 12, 28).unwrap());
        a.slot_week = true;
        a.sel = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        let t = a.slots_copy_text();
        assert!(t.contains("09:00") && !t.contains("Not synced"), "Tue 22, Wed 23, Thu 24 are known: {t}");
        // from Thu 24: Thu 24, Fri 25, Mon 28; Mon 28 was never synced
        a.sel = NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
        assert!(a.slots_copy_text().contains("Not synced yet"), "{}", a.slots_copy_text());
    }

    #[test]
    fn tek2_a_cache_from_before_2_0_5_proves_nothing() {
        // 1.3 and 2.0.0 to 2.0.4 caches: a global pair or only sync times
        let c: Cache = serde_json::from_str(r#"{"syncedAtUtc":"2026-12-16T07:58:00Z","fullSyncedAtUtc":"2026-12-16T07:58:00Z","covered":["2026-12-09","2027-01-20"],"calendars":[{"id":"main","name":"Calendar","isDefault":true}]}"#).unwrap();
        let n = chrono::NaiveDateTime::parse_from_str("2026-12-16 08:00", "%Y-%m-%d %H:%M").unwrap();
        let mut a = en(App::new(c, "test", Settings::default(), true));
        a.now_override = Some(Local.from_local_datetime(&n).earliest().unwrap());
        a.sel = n.date();
        assert!(a.slots_copy_text().contains("Not synced yet"), "{}", a.slots_copy_text());
    }

    #[test]
    fn tek2_copied_slots_carry_the_offset_of_their_own_dates() {
        let mut a = en(app_at("2027-03-25 08:00", 2, None));
        let d = NaiveDate::from_ymd_opt(2027, 3, 29).unwrap();
        a.cache.add_coverage("main", d - Duration::days(7), d + Duration::days(7));
        a.sel = d;
        let off = Local.from_local_datetime(&d.and_hms_opt(12, 0, 0).unwrap()).earliest().unwrap().offset().local_minus_utc() / 60;
        let want = if off == 0 { "GMT".to_string() } else { format!("UTC{}{:02}:{:02}", if off >= 0 { "+" } else { "-" }, off.abs() / 60, off.abs() % 60) };
        let t = a.slots_copy_text();
        assert!(t.contains(&format!("({want})")), "the heading uses the offset of 29 Mar, not of today: {t}");
    }

}

/// Backdrop strength: 26 % on dark, 12 % on light (the poster is dark, so it shows less on a
/// light panel). FCR_BD_OPACITY=dark,light overrides both (tuning only).
fn backdrop_opacity(dark: bool) -> f32 {
    if let Ok(v) = std::env::var("FCR_BD_OPACITY") {
        let p: Vec<f32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        if p.len() == 2 { return if dark { p[0] } else { p[1] }; }
    }
    if dark { 0.26 } else { LIGHT_BACKDROP }
}
const LIGHT_BACKDROP: f32 = 0.12;

/// Hidden this long, the next open comes back to today at the current hour (council, 16 Dec:
/// 60 s to 2 min; 2 min chosen). Its own constant: memory release is another concern.
pub const REOPEN_GRACE_S: i64 = 120;

/// Fresh reopen when the panel was hidden at least REOPEN_GRACE_S, when the date changed while
/// it was hidden (it never reopens on yesterday), or when the clock went backwards.
pub fn reopen_is_fresh(hidden_at: Option<chrono::DateTime<chrono::Local>>, now: chrono::DateTime<chrono::Local>) -> bool {
    match hidden_at {
        None => false,
        Some(h) => { let s = (now - h).num_seconds(); s < 0 || s >= REOPEN_GRACE_S || now.date_naive() != h.date_naive() }
    }
}

#[cfg(test)]
mod reopen_tests {
    use super::*;
    use chrono::{Local, TimeZone};
    fn t(d: u32, h: u32, m: u32, s: u32) -> chrono::DateTime<Local> { Local.with_ymd_and_hms(2026, 12, d, h, m, s).unwrap() }
    #[test]
    fn quick_click_away_keeps_the_day_a_real_absence_goes_back_to_today() {
        assert!(!reopen_is_fresh(None, t(16, 10, 0, 0)));                  // never hidden
        assert!(!reopen_is_fresh(Some(t(16, 10, 0, 0)), t(16, 10, 0, 30))); // 30 s
        assert!(!reopen_is_fresh(Some(t(16, 10, 0, 0)), t(16, 10, 1, 59))); // 119 s
        assert!(reopen_is_fresh(Some(t(16, 10, 0, 0)), t(16, 10, 2, 0)));   // 2 min
        assert!(reopen_is_fresh(Some(t(16, 10, 0, 0)), t(16, 15, 0, 0)));   // hours
    }
    #[test]
    fn midnight_and_clock_jumps_are_fresh() {
        assert!(reopen_is_fresh(Some(t(16, 23, 59, 30)), t(17, 0, 0, 10))); // 40 s but a new day
        assert!(reopen_is_fresh(Some(t(16, 10, 0, 0)), t(16, 9, 59, 0)));   // clock went back
    }

    // ---- 2.0.12: Simplified Chinese (beta)

    fn has_cjk(s: &str) -> bool { s.chars().any(|c| ('\u{3000}'..='\u{9FFF}').contains(&c) || ('\u{FF00}'..='\u{FFEF}').contains(&c)) }

    /// the Chinese demo calendar (tests/fixtures/zh_demo.json) on Wed 16 Dec 2026 at 10:35
    fn app_zh(lang: &str) -> App {
        let mut c: Cache = serde_json::from_str(include_str!("../tests/fixtures/zh_demo.json")).unwrap();
        c.finalize();
        let n = chrono::NaiveDateTime::parse_from_str("2026-12-16 10:35", "%Y-%m-%d %H:%M").unwrap();
        let now = Local.from_local_datetime(&n).earliest().unwrap();
        let d = now.date_naive();
        for id in ["cal-primary", "ics:demo01"] { c.add_coverage(id, d - Duration::days(7), d + Duration::days(35)); }
        let mut st = Settings::default();
        st.language = lang.into();
        st.ics_feeds = vec![crate::model::IcsFeed { id: "ics:demo01".into(), name: "团队截止日期".into(), color_preset: "preset8".into(), enabled: true, ..Default::default() }];
        let mut a = App::new(c, "test", st, true);
        a.now_override = Some(now);
        a.sel = d;
        a.no_anim = true;
        a.mica = false;
        a
    }

    /// Every string drawn on the screens of the app (each popover, sheet and state once)
    fn drawn_everywhere(mk: &dyn Fn() -> App) -> (Vec<String>, App) {
        let g = Gfx::new(false).unwrap();
        crate::gfx::DRAWN.with(|d| d.borrow_mut().clear());
        let shot = |a: &App| { let _ = g.render_offscreen(a.w as u32, a.h as u32, 96.0, &mut |g| { let mut f = Frame::new((-1.0, -1.0)); a.draw(g, &mut f); }); };
        let base = mk();
        shot(&base);
        let mut a = mk(); a.view = View::Agenda; shot(&a);
        let mut a = mk(); a.view = View::Agenda; a.query = "zzz-nothing".into(); shot(&a);
        let mut a = mk(); a.sel = a.sel + Duration::days(1); shot(&a);
        let mut a = mk(); a.sel = a.sel + Duration::days(4); shot(&a);
        // the detail sheet of the meeting to answer, and of an all-day block
        // the meeting to answer, an all-day block, an out-of-office block (ids of zh_demo.json)
        for id in ["z2", "z0", "z7"] {
            let mut a = mk(); a.detail = a.cache.events.iter().position(|e| e.id == id); assert!(a.detail.is_some()); shot(&a);
        }
        let mut a = mk(); a.detail = a.cache.events.iter().position(|e| e.id == "z2"); a.link_pending = None; a.cache.events[a.detail.unwrap()].join_url = None; a.link_pending = Some(a.cache.events[a.detail.unwrap()].id.clone()); shot(&a);
        let mut a = mk(); a.slots_open = true; shot(&a);
        let mut a = mk(); a.slots_open = true; a.slot_week = true; shot(&a);
        for (p, m) in [(Pop::Settings, 0), (Pop::Settings, 1), (Pop::Settings, 2), (Pop::Calendars, 0), (Pop::Month, 0), (Pop::Create, 0), (Pop::Ics, 0)] {
            let mut a = mk(); a.pop = p; a.menu = m; shot(&a);
        }
        let mut a = mk(); a.pop = Pop::Settings; a.capturing_hotkey = true; a.update = Some(Err("x".into())); shot(&a);
        let mut a = mk(); a.pop = Pop::Settings; a.update_busy = true; shot(&a);
        // 2.0.13: a shortcut taken by another app, and the header tooltips
        let mut a = mk(); a.pop = Pop::Settings; a.hotkey_ok = false; shot(&a);
        for act in [Act::BeginDrag, Act::Pin, Act::Refresh, Act::Settings, Act::Calendars, Act::FreeSlots] { let mut a = mk(); a.tip = Some(act); shot(&a); }
        let mut a = mk(); a.pop = Pop::Create; a.form.error = Some(a.tr.s.invalid_range.into()); a.form.busy = true; shot(&a);
        let mut a = mk(); a.pop = Pop::Ics; a.st.ics_feeds.clear(); a.ics.error = Some(a.ics_error_text("too-big")); shot(&a);
        let mut a = mk(); a.pop = Pop::Ics; a.ics.busy = true; a.cache.feed_errors.insert("ics:demo01".into(), "http:503".into()); shot(&a);
        let mut a = mk(); a.syncing = true; shot(&a);
        let mut a = mk(); a.cache.last_error = Some("workiq:pages:2 | no-source | 团队截止日期: net:example.com".into()); a.sync_failed = true; a.slots_open = true; shot(&a);
        let mut a = mk(); a.toast(a.tr.x.rsvp_unconfirmed); shot(&a);
        let out = crate::gfx::DRAWN.with(|d| d.borrow().clone());
        (out, base)
    }

    /// event data and names that are the same in every language
    fn is_data_or_name(s: &str, a: &App) -> bool {
        let c = &a.cache;
        let num = s.chars().all(|ch| ch.is_ascii_digit() || " :.-–/()%+".contains(ch));
        num || s == "zzz-nothing" || ["FlashCal", "ICS", "Teams", "Work IQ + ICS", "Work IQ MCP", "Ctrl+Alt+C", "-", "\u{2026}"].contains(&s) || LANG_NAMES.contains(&s)
            || c.events.iter().any(|e| e.title == s || e.location.as_deref() == Some(s) || e.organizer_name.as_deref() == Some(s) || e.attendees.iter().any(|x| x.name.as_deref() == Some(s) || x.email.as_deref() == Some(s)))
            || c.calendars.iter().any(|x| x.name == s) || a.st.ics_feeds.iter().any(|f| f.name == s)
    }

    #[test]
    fn zh7_every_string_drawn_in_chinese_is_chinese() {
        let (drawn, a) = drawn_everywhere(&|| app_zh("zh-Hans"));
        assert!(drawn.len() > 200, "{} strings drawn", drawn.len());
        // the copied free slots are drawn as they are copied (tr_outbound, Chinese since 2.0.13)
        let outbound = a.slots().1;
        let mut left: Vec<&String> = drawn.iter().filter(|s| !is_data_or_name(s, &a) && !has_cjk(s) && **s != outbound && !s.starts_with("Availability (")).collect();
        left.sort(); left.dedup();
        assert!(left.is_empty(), "English left on a Chinese screen: {left:?}");
    }

    #[test]
    fn zh6_copied_free_slots_are_chinese_in_the_chinese_ui() {
        // 2.0.13: approved by the native review (issue #2, rows 14 to 16)
        let zh = app_zh("zh-Hans");
        let t = zh.slots_copy_text();
        assert!(t.starts_with("有空 ("), "{t}");
        assert!(!t.contains("Availability"), "{t}");
        // the panel's own labels are unchanged
        assert_eq!(zh.tr.free_slots, "空闲时段");
        // a doubtful sync: the note is Chinese on screen and in the copied text, failure first
        let mut z = app_zh("zh-Hans"); z.sync_failed = true;
        let note = z.data_note().unwrap();
        assert!(note.starts_with("上次同步失败，数据截至 "), "{note}");
        assert!(z.slots_copy_text().contains(&note), "{}", z.slots_copy_text());
        // English copy unchanged
        assert!(app_zh("en").slots_copy_text().starts_with("Availability ("));
    }

    #[test]
    fn zh8_chinese_ranges_and_dates_in_the_sheets() {
        let mut a = app_zh("zh-Hans");
        let i = a.cache.events.iter().position(|e| e.title.starts_with("设计评审")).unwrap();
        a.detail = Some(i);
        crate::gfx::DRAWN.with(|d| d.borrow_mut().clear());
        let g = Gfx::new(false).unwrap();
        let _ = g.render_offscreen(a.w as u32, a.h as u32, 96.0, &mut |g| { let mut f = Frame::new((-1.0, -1.0)); a.draw(g, &mut f); });
        let d = crate::gfx::DRAWN.with(|d| d.borrow().clone());
        assert!(d.iter().any(|s| s == "12月16日 周三 10:00–11:00"), "{d:?}");
        assert!(d.iter().any(|s| s == "聊天"));
        let mut a = app_zh("zh-Hans"); a.view = View::Agenda;
        crate::gfx::DRAWN.with(|d| d.borrow_mut().clear());
        let _ = g.render_offscreen(a.w as u32, a.h as u32, 96.0, &mut |g| { let mut f = Frame::new((-1.0, -1.0)); a.draw(g, &mut f); });
        let d = crate::gfx::DRAWN.with(|d| d.borrow().clone());
        assert!(d.iter().any(|s| s == "14:00–15:00"), "{d:?}");
        assert!(d.iter().any(|s| s == "12月16日 星期三"), "{d:?}");
        let mut a = app_zh("zh-Hans"); a.pop = Pop::Create;
        crate::gfx::DRAWN.with(|d| d.borrow_mut().clear());
        let _ = g.render_offscreen(a.w as u32, a.h as u32, 96.0, &mut |g| { let mut f = Frame::new((-1.0, -1.0)); a.draw(g, &mut f); });
        let d = crate::gfx::DRAWN.with(|d| d.borrow().clone());
        let today = a.form.date.format("%Y/%m/%d").to_string();
        assert!(d.iter().any(|s| *s == today) && d.iter().any(|s| s == "30 分钟") && d.iter().any(|s| s == "1 小时"), "{d:?}");
        // English unchanged
        let mut e = app_zh("en"); e.detail = Some(i);
        crate::gfx::DRAWN.with(|d| d.borrow_mut().clear());
        let _ = g.render_offscreen(e.w as u32, e.h as u32, 96.0, &mut |g| { let mut f = Frame::new((-1.0, -1.0)); e.draw(g, &mut f); });
        let d = crate::gfx::DRAWN.with(|d| d.borrow().clone());
        assert!(d.iter().any(|s| s == "Wed 16 Dec, 10:00 - 11:00") && d.iter().any(|s| s == "Chat"), "{d:?}");
    }

    #[test]
    fn zh16_long_chinese_emoji_and_mixed_titles_go_through_every_cut_without_a_crash() {
        let mixed = ["季度规划：2027 年第一季度目标、预算与招聘计划评审🌴🌊☀️ with Contoso 上海办公室 and the 👩‍💻 team", "🎉", "年", "a\u{301}b\u{200D}c 中文 ½ ＡＢＣ"];
        let mk = || {
            let mut a = app_zh("zh-Hans");
            a.w = 400.0;
            for (k, e) in a.cache.events.iter_mut().enumerate() {
                e.title = mixed[k % mixed.len()].repeat(1 + k % 3);
                e.location = Some(mixed[(k + 1) % mixed.len()].into());
            }
            a.query = String::new();
            a
        };
        let (drawn, _) = drawn_everywhere(&mk);
        assert!(drawn.iter().any(|s| s.starts_with("季度规划")));
        // the typed search and form fields keep the end of a long value visible, cut on characters
        let mut a = mk();
        a.pop = Pop::Create;
        a.focus = Field::Title;
        a.form.title = mixed[0].repeat(4);
        let g = Gfx::new(false).unwrap();
        let _ = g.render_offscreen(a.w as u32, a.h as u32, 96.0, &mut |g| { let mut f = Frame::new((-1.0, -1.0)); a.draw(g, &mut f); });
        let mut a = mk();
        a.search_focus = true;
        a.query = mixed[0].repeat(3);
        let _ = g.render_offscreen(a.w as u32, a.h as u32, 96.0, &mut |g| { let mut f = Frame::new((-1.0, -1.0)); a.draw(g, &mut f); });
        for m in mixed { assert!(toast_lines(&g, &m.repeat(3), 400.0) >= 1); }
    }

    /// the ink of `s` drawn at 40 DIP (its bounding box, alpha only), with an explicit font
    /// family or (None) through the app's own text path
    fn glyph_ink(g: &Gfx, s: &str, family: Option<&str>, weight: u32, scale: f32) -> (usize, usize, Vec<u8>) {
        use windows::Win32::Graphics::DirectWrite::*;
        let (w, h) = ((200.0 * scale) as usize, (70.0 * scale) as usize);
        let px = g.render_offscreen(w as u32, h as u32, 96.0 * scale, &mut |g| {
            match family {
                None => { g.text(s, 40.0, weight, 4.0, 4.0, 190.0, 60.0, crate::palette::Color::hex(0x000000), Align::Left); }
                Some(fam) => unsafe {
                    let fw: Vec<u16> = fam.encode_utf16().chain(Some(0)).collect();
                    let loc: Vec<u16> = "zh-CN".encode_utf16().chain(Some(0)).collect();
                    let f = g.dwrite.CreateTextFormat(windows::core::PCWSTR(fw.as_ptr()), None, DWRITE_FONT_WEIGHT(weight as i32), DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, 40.0, windows::core::PCWSTR(loc.as_ptr())).unwrap();
                    let ws: Vec<u16> = s.encode_utf16().collect();
                    let l = g.dwrite.CreateTextLayout(&ws, &f, 190.0, 60.0).unwrap();
                    let b = g.dc.CreateSolidColorBrush(&crate::gfx::c2d(crate::palette::Color::hex(0x000000)), None).unwrap();
                    g.dc.DrawTextLayout(windows_numerics::Vector2 { x: 4.0, y: 4.0 }, &l, &b, windows::Win32::Graphics::Direct2D::D2D1_DRAW_TEXT_OPTIONS_CLIP);
                },
            }
        }).unwrap();
        let a = |x: usize, y: usize| px[(y * w + x) * 4 + 3];
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        for y in 0..h { for x in 0..w { if a(x, y) > 40 { x0 = x0.min(x); y0 = y0.min(y); x1 = x1.max(x); y1 = y1.max(y); } } }
        assert!(x1 > x0, "nothing drawn");
        let (bw, bh) = (x1 - x0 + 1, y1 - y0 + 1);
        (bw, bh, (y0..=y1).flat_map(|y| (x0..=x1).map(move |x| (y, x))).map(|(y, x)| a(x, y)).collect())
    }
    /// mean alpha difference of two inks laid on each other from their top-left corners
    fn ink_diff(a: &(usize, usize, Vec<u8>), b: &(usize, usize, Vec<u8>)) -> f32 {
        let (w, h) = (a.0.max(b.0), a.1.max(b.1));
        let at = |k: &(usize, usize, Vec<u8>), x: usize, y: usize| if x < k.0 && y < k.1 { k.2[y * k.0 + x] as f32 } else { 0.0 };
        let mut d = 0.0;
        for y in 0..h { for x in 0..w { d += (at(a, x, y) - at(b, x, y)).abs(); } }
        d / (w * h) as f32
    }

    #[test]
    fn zh17_chinese_text_is_drawn_with_microsoft_yahei_ui_at_every_scale() {
        // 骨 has different Chinese and Japanese shapes: the app's text with the zh-CN locale
        // must be Microsoft YaHei UI, never a Japanese face (Han unification)
        let g = Gfx::new(false).unwrap();
        let a = app_zh("zh-Hans");
        let _ = g.render_offscreen(a.w as u32, 50, 96.0, &mut |g| { let mut f = Frame::new((-1.0, -1.0)); a.draw(g, &mut f); });
        assert_eq!(g.locale(), "zh-CN", "drawing a Chinese UI sets its locale");
        let mut report = vec![];
        for scale in [1.0, 1.25, 1.5, 2.0] {
            for weight in [400, 600] {
                // measured again (up to 3 times) when the comparison misses: under the full
                // parallel suite a reference face was once drawn with another font (font cache
                // still loading); the app's own path never differs once loaded
                let ok = (0..3).any(|_| {
                    let app = glyph_ink(&g, "骨", None, weight, scale);
                    let (yh, jp) = (ink_diff(&app, &glyph_ink(&g, "骨", Some("Microsoft YaHei UI"), weight, scale)), ink_diff(&app, &glyph_ink(&g, "骨", Some("Yu Gothic UI"), weight, scale)));
                    report.push(format!("{scale}x w{weight}: YaHei {yh:.1}, Yu Gothic {jp:.1}"));
                    yh < 6.0 && yh * 4.0 < jp
                });
                assert!(ok, "not Microsoft YaHei UI: {report:?}");
            }
        }
        eprintln!("{report:?}");
        // YaHei UI has no semibold face: 600 is drawn with its bold
        assert!(ink_diff(&glyph_ink(&g, "骨", Some("Microsoft YaHei UI"), 600, 1.5), &glyph_ink(&g, "骨", Some("Microsoft YaHei UI"), 700, 1.5)) < 1.0);
        // another UI language keeps its locale (the five languages draw as before)
        let e = app_zh("en");
        let _ = g.render_offscreen(e.w as u32, 50, 96.0, &mut |g| { let mut f = Frame::new((-1.0, -1.0)); e.draw(g, &mut f); });
        assert_eq!(g.locale(), "fr-fr");
    }

    #[test]
    fn ime4_the_text_being_composed_shows_at_the_caret_of_the_focused_box() {
        let g = Gfx::new(false).unwrap();
        let draw = |a: &App| { crate::gfx::DRAWN.with(|d| d.borrow_mut().clear()); let mut caret = None; let _ = g.render_offscreen(a.w as u32, a.h as u32, 96.0, &mut |g| { let mut f = Frame::new((-1.0, -1.0)); a.draw(g, &mut f); caret = f.caret; }); (crate::gfx::DRAWN.with(|d| d.borrow().clone()), caret) };
        // the search box: what was typed, then the preedit
        let mut a = app_zh("zh-Hans");
        a.search_focus = true;
        a.query = "会议".into();
        let (_, c0) = draw(&a);
        let k0 = a.base_key(None);
        a.ime.on(crate::ime::ImeEv::Start);
        a.ime.on(crate::ime::ImeEv::Comp { result: None, comp: Some("xia'tian".into()), cursor: Some(8) });
        let (d, c1) = draw(&a);
        assert!(d.iter().any(|s| s == "会议xia'tian"), "{d:?}");
        let (c0, c1) = (c0.expect("a caret"), c1.expect("a caret"));
        assert!(c1.0 > c0.0 + 20.0 && (c1.1 - c0.1).abs() < 0.01, "the caret moves to the end of the preedit: {c0:?} -> {c1:?}");
        assert_ne!(a.base_key(None), k0, "a new preedit redraws the chrome");
        // an empty box shows the preedit instead of its placeholder
        a.query.clear();
        let (d, _) = draw(&a);
        assert!(d.iter().any(|s| s == "xia'tian") && !d.iter().any(|s| s == a.tr.search), "{d:?}");
        // a field of the new event form
        let mut b = app_zh("zh-Hans");
        b.pop = Pop::Create; b.focus = Field::Title; b.form.title = "周会".into();
        b.ime.on(crate::ime::ImeEv::Start);
        b.ime.on(crate::ime::ImeEv::Comp { result: None, comp: Some("shi".into()), cursor: Some(3) });
        let (d, c) = draw(&b);
        assert!(d.iter().any(|s| s == "周会shi") && c.is_some(), "{d:?}");
        // which box the IME types into: a change (or none) drops the composition (main.rs)
        assert_eq!(b.ime_target(), Some(Field::Title));
        b.focus = Field::Location;
        assert_eq!(b.ime_target(), Some(Field::Location));
        b.pop = Pop::None;
        assert_eq!(b.ime_target(), None, "no form open: no text box");
        b.search_focus = true;
        assert_eq!(b.ime_target(), Some(Field::None), "the search box");
        b.capturing_hotkey = true;
        assert_eq!(b.ime_target(), None, "the shortcut field takes keys, not text");
    }

    // ---- 2.0.12: the emoji file and helper (the 2.0.11 review's list)

    pub(super) fn emoji_bmp() -> crate::gfx::EmojiBmp { crate::gfx::EmojiBmp { w: 2, h: 2, base: 1.0, adv: 1.0, px: vec![9; 16] } }
    pub(super) fn emoji_items(keys: &[(OofPrefix, u32)]) -> crate::gfx::EmojiSet { crate::gfx::EmojiSet { scale100: 150, items: keys.iter().map(|k| (*k, emoji_bmp())).collect() } }
    pub(super) fn all_keys() -> Vec<(OofPrefix, u32)> { crate::gfx::EMOJI_SIZES.iter().flat_map(|s| [(OofPrefix::Full, (s * 10.0).round() as u32), (OofPrefix::Palm, (s * 10.0).round() as u32)]).collect() }

    #[test]
    fn emoji1_a_file_must_hold_exactly_the_eight_bitmaps_the_flyout_draws() {
        use crate::gfx::EmojiSet;
        let keys = all_keys();
        assert_eq!(keys.len(), 8);
        assert!(EmojiSet::from_bytes(&emoji_items(&keys).to_bytes(), 150).is_some());
        assert!(EmojiSet::from_bytes(&emoji_items(&[]).to_bytes(), 150).is_none(), "a valid header with no bitmap is refused (and made again)");
        assert!(EmojiSet::from_bytes(&emoji_items(&keys[..7]).to_bytes(), 150).is_none(), "one missing");
        let mut dup = keys.clone(); dup[7] = dup[0];
        assert!(EmojiSet::from_bytes(&emoji_items(&dup).to_bytes(), 150).is_none(), "one twice, one missing");
        let mut odd = keys.clone(); odd[3].1 = 999;
        assert!(EmojiSet::from_bytes(&emoji_items(&odd).to_bytes(), 150).is_none(), "a size the flyout never draws");
    }

    #[test]
    fn emoji2_a_file_larger_than_any_real_one_is_never_read_whole() {
        let dir = std::env::temp_dir().join(format!("fcr-emoji-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("emoji-test.bin");
        std::fs::write(&p, vec![0u8; 4097]).unwrap();
        assert!(crate::gfx::read_capped(&p, 4096).is_none());
        assert_eq!(crate::gfx::read_capped(&p, 4097).map(|b| b.len()), Some(4097));
        assert!(crate::gfx::read_capped(&dir.join("missing.bin"), 4096).is_none());
        let _ = std::fs::remove_dir_all(&dir);
        // the real cap holds the eight bitmaps of the largest scale
        assert!(crate::gfx::EMOJI_FILE_MAX >= 8 * (18 + 512 * 512 * 4) + 12);
    }

    #[test]
    fn emoji3_a_helper_that_failed_is_not_started_again_by_this_process() {
        use std::cell::{Cell, RefCell};
        let runs = Cell::new(0);
        // scale 351: no other test uses it (the memory is per process)
        let read = || None;
        let mut helper = || { runs.set(runs.get() + 1); false };
        assert!(crate::gfx::load_emoji_with(351, &read, &mut helper).is_none());
        assert!(crate::gfx::load_emoji_with(351, &read, &mut helper).is_none());
        assert_eq!(runs.get(), 1, "the failure is remembered for the whole process, not per graphics device");
        // a helper that works: its file is read, and it never runs again
        let file: RefCell<Option<Vec<u8>>> = RefCell::new(None);
        let read = || file.borrow().clone();
        let mut set = emoji_items(&all_keys()); set.scale100 = 352;
        let bytes = set.to_bytes();
        let ok = Cell::new(0);
        let mut helper = || { ok.set(ok.get() + 1); *file.borrow_mut() = Some(bytes.clone()); true };
        assert!(crate::gfx::load_emoji_with(352, &read, &mut helper).is_some());
        assert!(crate::gfx::load_emoji_with(352, &read, &mut helper).is_some());
        assert_eq!(ok.get(), 1);
    }

    #[test]
    fn qps1_pseudo_localised_screens_show_no_string_left_in_the_code() {
        // dev only: every string of the tables in ⟦ ⟧, 40 % longer: what is drawn without the
        // marks was written in the code
        let (drawn, a) = drawn_everywhere(&|| app_zh("qps"));
        assert_eq!(a.tr.lang, "qps");
        let outbound = a.slots().1;
        let mut left: Vec<&String> = drawn.iter().filter(|s| !is_data_or_name(s, &a) && !s.contains('⟦') && **s != outbound && !s.starts_with("Availability (")).collect();
        left.sort(); left.dedup();
        assert!(left.is_empty(), "text written in the code: {left:?}");
        let p = crate::i18n::pseudo("In {} min");
        assert!(p.starts_with('⟦') && p.ends_with('⟧') && p.contains("{}") && p.chars().count() >= 12, "{p}");
        assert_eq!(crate::i18n::tr("qps").x.date_input, "%d/%m/%Y", "a date format is not text");
    }
}

