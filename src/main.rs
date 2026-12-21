#![windows_subsystem = "windows"]
//! FlashCal (Rust, no WebView): Win32 window + DirectComposition + Direct2D.
//!
//! Modes:
//!   FlashCalRs.exe                       tray flyout (Ctrl+Alt+C by default), live Work IQ MCP sync
//!   FlashCalRs.exe --snapshot out.png    offscreen render to PNG (no window), options below
//!   FlashCalRs.exe --bench out.json      real window placed off-screen, measures startup/RAM/frames
//!   FlashCalRs.exe --sync-once out.json  headless Work IQ MCP sync into %LocalAppData%\FlashCal-Rust
//! Options: --theme dark|light  --at "YYYY-MM-DD HH:MM"  --date YYYY-MM-DD  --view agenda
//!          --detail "<title part>"  --slots  --search "<q>"  --solid  --scale 2  --gpu  --cache <file>
//!   FlashCalRs.exe --run-offscreen 30   full app loop off-screen (no tray), quits after 30 s

mod feeds;
mod gfx;
mod i18n;
mod i18n_gen;
mod ics;
mod notify;
mod layout;
mod links;
mod mcp;
mod model;
mod net;
mod palette;
mod png;
mod svg;
mod taskbar;
mod tip;
mod tz;
mod util;
mod ui;
mod update;

use chrono::{Local, NaiveDate, NaiveDateTime, TimeZone};
use gfx::{Gfx, WinTarget, wide};
use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use ui::{Act, App, Frame, View};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const WM_TRAY: u32 = WM_APP + 1;
const WM_MOUSELEAVE_: u32 = 0x02A3;
const WM_SYNC: u32 = WM_APP + 2;
const WM_SHOWREQ: u32 = WM_APP + 3;
/// show request from a second launch (pinned taskbar icon, Start menu) with the click point,
/// like v1.3's "toggle|x|y" pipe message: wParam = x, lParam = y (screen pixels)
const WM_SHOWREQ_AT: u32 = WM_APP + 4;
const ICO: &[u8] = include_bytes!("../assets/flashcal.ico");

enum Ev { ShowReq(Option<(i32, i32)>), Move(f32, f32), Leave, Down(f32, f32), Up(f32, f32), Wheel(f32), Char(u16), Key(u32), Deactivate, Tray(u32), Hotkey, Timer(usize), Sync, Dpi(u32), Theme, Close, TaskbarCreated }

thread_local! {
    static QUEUE: RefCell<Vec<Ev>> = const { RefCell::new(Vec::new()) };
    static HAND: Cell<bool> = const { Cell::new(false) };
    /// the shortcut field is listening: Alt combinations arrive as WM_SYSKEYDOWN
    static CAPTURING: Cell<bool> = const { Cell::new(false) };
}
fn push(e: Ev) { QUEUE.with(|q| q.borrow_mut().push(e)); }

/// "TaskbarCreated": Explorer restarted and the notification area is new
fn taskbar_created_msg() -> u32 {
    static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ID.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}
thread_local! { static DPI_RECT: Cell<Option<RECT>> = const { Cell::new(None) }; }

fn lp_xy(lp: LPARAM) -> (f32, f32) { ((lp.0 & 0xFFFF) as i16 as f32, ((lp.0 >> 16) & 0xFFFF) as i16 as f32) }

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEMOVE => { let (x, y) = lp_xy(lp); push(Ev::Move(x, y)); LRESULT(0) }
            WM_MOUSELEAVE_ => { push(Ev::Leave); LRESULT(0) }
            WM_LBUTTONDOWN => { let (x, y) = lp_xy(lp); push(Ev::Down(x, y)); LRESULT(0) }
            WM_LBUTTONUP => { let (x, y) = lp_xy(lp); push(Ev::Up(x, y)); LRESULT(0) }
            WM_MOUSEWHEEL => { push(Ev::Wheel(((wp.0 >> 16) & 0xFFFF) as i16 as f32)); LRESULT(0) }
            WM_CHAR => { push(Ev::Char(wp.0 as u16)); LRESULT(0) }
            WM_KEYDOWN => { push(Ev::Key(wp.0 as u32)); LRESULT(0) }
            WM_SYSKEYDOWN if CAPTURING.with(|c| c.get()) => { push(Ev::Key(wp.0 as u32)); LRESULT(0) }
            WM_ACTIVATE => { if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE { push(Ev::Deactivate); } LRESULT(0) }
            WM_TRAY => { push(Ev::Tray((lp.0 & 0xFFFF) as u32)); LRESULT(0) }
            WM_HOTKEY => { push(Ev::Hotkey); LRESULT(0) }
            WM_TIMER => { push(Ev::Timer(wp.0)); LRESULT(0) }
            WM_SYNC => { push(Ev::Sync); LRESULT(0) }
            WM_SHOWREQ => { push(Ev::ShowReq(None)); LRESULT(0) }
            WM_SHOWREQ_AT => { push(Ev::ShowReq(Some((wp.0 as isize as i32, lp.0 as i32)))); LRESULT(0) }
            WM_DPICHANGED => {
                // the suggested rect is only valid during the message: kept for the loop
                if lp.0 != 0 { DPI_RECT.with(|c| c.set(Some(*(lp.0 as *const RECT)))); }
                push(Ev::Dpi((wp.0 & 0xFFFF) as u32));
                LRESULT(0)
            }
            WM_SETTINGCHANGE => { push(Ev::Theme); DefWindowProcW(hwnd, msg, wp, lp) }
            m if m == taskbar_created_msg() && m != 0 => { push(Ev::TaskbarCreated); LRESULT(0) }
            WM_SETCURSOR if (lp.0 & 0xFFFF) as u32 == HTCLIENT => {
                let c = if HAND.with(|h| h.get()) { IDC_HAND } else { IDC_ARROW };
                SetCursor(LoadCursorW(None, c).ok());
                LRESULT(1)
            }
            WM_CLOSE => { push(Ev::Close); LRESULT(0) }
            WM_DESTROY => { PostQuitMessage(0); LRESULT(0) }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

struct Opts { backdrop: bool, recovery: Option<String>, switch: Option<String>, dry: bool, selftest: Option<String>, pop: Option<String>, lang: Option<String>, dump: Option<String>, layered_snap: bool, background: bool, cache: Option<String>, run_for: Option<u64>, gpu: bool, snapshot: Option<String>, bench: Option<String>, sync_once: Option<String>, theme: Option<String>, at: Option<String>, date: Option<String>, view: Option<String>, detail: Option<String>, slots: bool, search: Option<String>, solid: bool, scale: f32 }

fn opts() -> Opts {
    let a: Vec<String> = std::env::args().collect();
    let get = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1).cloned());
    Opts {
        background: a.iter().any(|x| x == "--background"),
        layered_snap: a.iter().any(|x| x == "--layered"),
        dump: get("--dump-layout"),
        pop: get("--pop"),
        selftest: get("--selftest"),
        switch: a.iter().find(|x| *x == "--takeover" || *x == "--handback").cloned(),
        dry: a.iter().any(|x| x == "--dry-run"),
        recovery: get("--test-recovery"),
        backdrop: a.iter().any(|x| x == "--backdrop"),
        lang: get("--lang"),
        cache: get("--cache"),
        run_for: get("--run-offscreen").and_then(|v| v.parse().ok()),
        gpu: a.iter().any(|x| x == "--gpu") || std::env::var("FCR_GPU").is_ok(),
        snapshot: get("--snapshot"), bench: get("--bench"), sync_once: get("--sync-once"), theme: get("--theme"), at: get("--at"),
        date: get("--date"), view: get("--view"), detail: get("--detail"), slots: a.iter().any(|x| x == "--slots"), search: get("--search"),
        solid: a.iter().any(|x| x == "--solid"), scale: get("--scale").and_then(|s| s.parse().ok()).unwrap_or(2.0),
    }
}

/// "Ctrl+Alt+Shift+C" -> (modifiers, virtual key)
fn parse_hotkey(s: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let mut m = MOD_NOREPEAT;
    let mut vk = None;
    for part in s.split('+').map(|p| p.trim().to_ascii_lowercase()) {
        match part.as_str() {
            "ctrl" | "control" => m |= MOD_CONTROL,
            "alt" => m |= MOD_ALT,
            "shift" | "maj" => m |= MOD_SHIFT,
            "win" => m |= MOD_WIN,
            k if k.len() == 1 => vk = Some(k.to_ascii_uppercase().as_bytes()[0] as u32),
            k if k.starts_with('f') => vk = k[1..].parse::<u32>().ok().filter(|n| (1..=24).contains(n)).map(|n| 0x70 + n - 1),
            _ => return None,
        }
    }
    vk.map(|v| (m, v))
}

fn system_dark() -> bool {
    let mut v: u32 = 1;
    let mut sz = 4u32;
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as *mut _), Some(&mut sz)) };
    r.is_err() || v == 0
}

fn resolve_dark(pref: &str) -> bool { match pref { "dark" => true, "light" => false, _ => system_dark() } }
/// the theme setting follows Windows live
fn follows_system(pref: &str) -> bool { !matches!(pref, "dark" | "light") }

fn ft_ms(f: FILETIME) -> f64 { ((((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64) as f64) / 10_000.0 }
fn since_process_start_ms() -> f64 {
    unsafe {
        let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        let _ = GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u);
        ft_ms(GetSystemTimePreciseAsFileTime()) - ft_ms(c)
    }
}
fn proc_cpu_ms() -> f64 {
    unsafe {
        let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        let _ = GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u);
        ft_ms(k) + ft_ms(u)
    }
}
fn mem_mb() -> (f64, f64) {
    unsafe {
        let mut pmc = PROCESS_MEMORY_COUNTERS_EX::default();
        pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc as *mut _ as *mut PROCESS_MEMORY_COUNTERS, pmc.cb);
        (pmc.PrivateUsage as f64 / 1048576.0, pmc.WorkingSetSize as f64 / 1048576.0)
    }
}

fn apply_overrides(app: &mut App, o: &Opts) {
    if let Some(at) = &o.at {
        if let Ok(n) = NaiveDateTime::parse_from_str(at, "%Y-%m-%d %H:%M") {
            app.now_override = Local.from_local_datetime(&n).earliest();
            app.sel = n.date();
        }
    }
    if let Some(d) = o.date.as_deref().and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()) { app.sel = d; }
    if o.view.as_deref() == Some("agenda") { app.view = View::Agenda; }
    if let Some(q) = &o.search { app.query = q.clone(); }
    if o.solid { app.mica = false; }
    app.initial_scroll();
    if app.view == View::Agenda || !app.query.is_empty() { app.scroll = 0.0; app.scroll_target = 0.0; }
    if let Some(d) = &o.detail {
        let dl = d.to_lowercase();
        let sel = app.sel;
        app.detail = app.vis.iter().copied().find(|&i| app.cache.events[i].title.to_lowercase().contains(&dl) && layout::on_date(&app.cache.events[i], sel))
            .or_else(|| app.vis.iter().copied().find(|&i| app.cache.events[i].title.to_lowercase().contains(&dl)));
    }
    app.slots_open = o.slots;
    if std::env::var("FCR_SNAP_PENDING").is_ok() { app.link_pending = app.detail.map(|i| app.cache.events[i].id.clone()); }
    match o.pop.as_deref() {
        Some("calendars") => app.pop = ui::Pop::Calendars,
        Some("settings") => app.pop = ui::Pop::Settings,
        Some("month") => { app.pop = ui::Pop::Month; app.month_view = app.sel; }
        Some("create") => { open_create(app); }
        Some("ics") => { open_ics(app); }
        _ => {}
    }
    if let Some(l) = &o.lang { app.st.language = l.clone(); app.tr = i18n::tr(l); }
    if o.backdrop { app.st.backdrop = true; }
}

fn snapshot(path: &str, o: &Opts) {
    let st = model::load_settings();
    let (cache, src) = match &o.cache {
        Some(p) => (std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<model::Cache>(b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&b)).ok()).unwrap_or_default(), "--cache"),
        None => model::load_cache(),
    };
    let mut c = cache;
    c.finalize();
    let dark = resolve_dark(o.theme.as_deref().unwrap_or(&st.theme));
    let mut app = App::new(c, src, st, dark);
    app.no_anim = true;
    app.mica = false;
    apply_overrides(&mut app, o);
    let g = Gfx::new(o.gpu).expect("gfx");
    let (w, h) = ((app.w * o.scale) as u32, (app.h * o.scale) as u32);
    let layered = o.layered_snap;
    let px = g.render_offscreen(w, h, 96.0 * o.scale, &mut |g| {
        let mut f = Frame::new((-1.0, -1.0));
        if !layered { app.draw(g, &mut f); return; }
        // same split as the live window: base layer, then the content surface placed by offset + clip
        let (top, bottom, ch) = app.draw_base(g, &mut f);
        g.clip(0.0, top, app.w, bottom - top);
        let (s0, wh) = ui::App::content_window(ch, bottom - top, app.scroll, None);
        unsafe { g.dc.SetTransform(&windows_numerics::Matrix3x2::translation(0.0, top - (app.scroll - s0))); }
        let mut fc = Frame::new((-1.0, -1.0));
        app.draw_content(g, &mut fc, s0, wh);
        unsafe { g.dc.SetTransform(&windows_numerics::Matrix3x2::identity()); }
        g.unclip();
        if let Some((x, y, tw, th)) = ui::App::thumb(app.w, top, bottom - top, ch, app.scroll) { g.fill_rr(x, y, tw, th, 3.0, app.th().border_strong); }
    }).expect("render");
    png::write(path, w, h, &px).expect("png");
}

fn sync_once(path: &str) {
    let st = model::load_settings();
    let (mut cache, _) = model::load_cache();
    cache.finalize();
    let t0 = Instant::now();
    let r = mcp::resolve_exe(&st).ok_or("workiq:not-found".to_string()).and_then(|exe| {
        let t1 = Instant::now();
        let mut m = mcp::Mcp::start(&exe)?;
        let start_ms = t1.elapsed().as_millis();
        let t2 = Instant::now();
        let fast = mcp::sync(&mut m, &cache, &st, false)?;
        let fast_ms = t2.elapsed().as_millis();
        let t3 = Instant::now();
        let mut full = mcp::sync(&mut m, &fast, &st, true)?;
        let full_ms = t3.elapsed().as_millis();
        let from_outlook = full.events.iter().filter(|e| e.join_url.is_some() && !e.join_found).count();
        // links in locations and invitations, as the app does after a sync (FCR_LINKS_ALL=1:
        // every hinted event of the 42 days, uncapped, to measure the feature)
        let now = chrono::Utc::now().timestamp();
        let mut map = links::load();
        links::apply(&mut full, &map);
        let all = std::env::var("FCR_LINKS_ALL").is_ok();
        let hinted: Vec<String> = full.events.iter().filter(|e| (e.join_url.is_none() || e.join_found) && !e.is_cancelled && !e.calendar_id.as_deref().unwrap_or("").starts_with(ics::ID_PREFIX) && links::hinted(e)).map(|e| e.id.clone()).collect();
        let ids: Vec<String> = if all { full.events.iter().filter(|e| links::needs_body(e)).map(|e| e.id.clone()).collect() } else { links::due(&full, &map, now) };
        let t4 = Instant::now();
        let res = links::lookup(&mut m, &ids, &full, &mut map, now, &mut || false);
        let links_ms = t4.elapsed().as_millis();
        links::apply(&mut full, &map);
        full.finalize();
        links::save(&mut map, &full, now);
        model::save_cache(&full).map_err(|e| e.to_string())?;
        let hev: Vec<&model::Event> = full.events.iter().filter(|e| hinted.contains(&e.id)).collect();
        Ok(serde_json::json!({"ok": true, "mcpStartMs": start_ms, "fastSyncMs": fast_ms, "fullSyncMs": full_ms, "events": full.events.len(), "calendars": full.calendars.len(), "categories": full.categories.len(),
            "withJoin": full.events.iter().filter(|e| e.join_url.is_some()).count(), "withJoinFromOutlook": from_outlook, "withCategory": full.events.iter().filter(|e| !e.categories.is_empty()).count(),
            "linksAll": all, "invitationsRead": res.len(), "invitationLinksFound": res.iter().filter(|x| x.1.is_some()).count(), "linksMs": links_ms,
            "hintedWithoutOutlookLink": hev.len(), "hintedWithJoinNow": hev.iter().filter(|e| e.join_url.is_some()).count(),
            "hintedWithChatNow": hev.iter().filter(|e| e.join_url.as_deref().and_then(ics::teams_chat_link).is_some()).count(),
            "hintedJoinByHost": hev.iter().filter_map(|e| e.join_url.as_deref().and_then(ics::parse_url).map(|u| u.host)).fold(std::collections::BTreeMap::<String, usize>::new(), |mut m, h| { *m.entry(h).or_default() += 1; m })}))
    });
    let out = match r { Ok(v) => v, Err(e) => serde_json::json!({"ok": false, "error": e, "ms": t0.elapsed().as_millis()}) };
    let _ = std::fs::write(path, serde_json::to_vec_pretty(&out).unwrap());
}

fn load_tray_icon() -> Option<HICON> {
    if ICO.len() < 6 { return None; }
    let n = u16::from_le_bytes([ICO[4], ICO[5]]) as usize;
    let want = unsafe { GetSystemMetrics(SM_CXSMICON) } as u32;
    let mut best: Option<(u32, usize, usize)> = None;
    for i in 0..n {
        let e = 6 + i * 16;
        let wv = if ICO[e] == 0 { 256 } else { ICO[e] as u32 };
        let len = u32::from_le_bytes(ICO[e + 8..e + 12].try_into().ok()?) as usize;
        let off = u32::from_le_bytes(ICO[e + 12..e + 16].try_into().ok()?) as usize;
        let score = if wv >= want { wv - want } else { (want - wv) * 4 };
        if best.map(|b| score < b.0).unwrap_or(true) { best = Some((score, off, len)); }
    }
    let (_, off, len) = best?;
    unsafe { CreateIconFromResourceEx(&ICO[off..off + len], true, 0x0003_0000, want as i32, want as i32, LR_DEFAULTCOLOR).ok() }
}

/// Puts text on the clipboard; false when Windows refused (the caller says so)
fn copy_text(hwnd: HWND, s: &str) -> bool {
    unsafe {
        let mut v = wide(s);
        v.push(0);
        if OpenClipboard(Some(hwnd)).is_err() { return false; }
        let _ = EmptyClipboard();
        let mut ok = false;
        if let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, v.len() * 2) {
            let p = GlobalLock(h) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(v.as_ptr(), p, v.len());
                let _ = GlobalUnlock(h);
                // the clipboard owns the memory only once SetClipboardData succeeded
                ok = SetClipboardData(13 /* CF_UNICODETEXT */, Some(HANDLE(h.0))).is_ok();
            }
            if !ok { let _ = GlobalFree(Some(h)); }
        }
        let _ = CloseClipboard();
        ok
    }
}

/// UTF-16 text up to its terminator, never past the end of the block
fn utf16z(units: &[u16]) -> String {
    let n = units.iter().position(|&c| c == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..n])
}

/// Only what FlashCal itself builds or validated may reach ShellExecute: https with a real host
/// and no credentials, or the Teams links FlashCal builds (msteams:/l/meetup-join/...,
/// msteams:/l/chat/...), whose characters stay inside the URL alphabet
fn safe_to_open(u: &str) -> bool {
    let url_chars = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_graphic() && !matches!(c, '"' | '<' | '>' | '\\' | '^' | '`' | '{' | '|' | '}'));
    if let Some(rest) = u.strip_prefix("msteams:/l/") {
        return (rest.starts_with("meetup-join/") || rest.starts_with("chat/")) && url_chars(rest);
    }
    let Some(p) = ics::parse_url(u) else { return false };
    p.scheme == "https" && !p.userinfo && url_chars(u) && p.host.contains('.') && !p.host.starts_with('.') && u.to_ascii_lowercase().starts_with("https://")
}

/// Opens a validated link; false when refused or when Windows could not open it
fn open_url(u: &str) -> bool {
    if !safe_to_open(u) { model::log("[ui] link refused (not a validated https or Teams link)"); return false; }
    let v: Vec<u16> = u.encode_utf16().chain(std::iter::once(0)).collect();
    let r = unsafe { ShellExecuteW(None, w!("open"), PCWSTR(v.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    // ShellExecute returns a value above 32 on success
    let ok = r.0 as isize > 32;
    if !ok { model::log(&format!("[ui] ShellExecute failed ({})", r.0 as isize)); }
    ok
}

struct Gpu { g: Gfx, t: WinTarget }

struct Win {
    /// click point for the next show (tray or pinned-icon launch); None = shortcut corner
    anchor: Option<(i32, i32)>,
    hwnd: HWND,
    dpi: u32,
    gpu: Option<Gpu>,
    want_gpu: bool,
    layered: bool,
    visible: bool,
    hidden_at: Instant,
    /// when a click elsewhere last hid the flyout (bounce guard); None until it happens
    deact_hide: Option<Instant>,
    /// layout of the last frame (day, view, search): its size is only valid for it
    layout_sig: u64,
    /// frames that failed to draw in a row
    fails: u32,
    /// wall clock of the last hide (sleep counts); None until the first hide
    hidden_wall: Option<chrono::DateTime<Local>>,
    last_frame: Instant,
    mouse: (f32, f32),
    hits: Vec<(ui::R, Act)>,
    base_hits: Vec<(ui::R, Act)>,
    content_hits: Vec<(ui::R, Act)>,
    base_key: u64,
    content_key: u64,
    s0: f32,
    win_h: f32,
    top: f32,
    content_h: f32,
    view_h: f32,
    dirty: bool,
    animating: bool,
    immediate_last: bool,
}

impl Win {
    fn new(hwnd: HWND, dpi: u32, want_gpu: bool) -> Win {
        Win { hwnd, dpi, gpu: None, want_gpu, anchor: None, layered: std::env::var("FCR_IMMEDIATE").is_err(), visible: false, hidden_at: Instant::now(), deact_hide: None, layout_sig: 0, fails: 0, hidden_wall: None, last_frame: Instant::now(),
            mouse: (-1.0, -1.0), hits: vec![], base_hits: vec![], content_hits: vec![], base_key: 0, content_key: 0, s0: 0.0, win_h: 0.0, top: 0.0, content_h: 0.0, view_h: 0.0,
            dirty: true, animating: false, immediate_last: false }
    }
    fn px(&self, v: f32) -> u32 { (v * self.dpi as f32 / 96.0).round() as u32 }
    /// Create device, swap chain and composition tree if released.
    fn ensure_gpu(&mut self, app: &App) { self.ensure_gpu_wh(app.w, app.h) }
    fn ensure_gpu_wh(&mut self, w: f32, h: f32) {
        if self.gpu.is_some() { return; }
        let g = Gfx::new(self.want_gpu).expect("gfx");
        let t = g.create_window_target(self.hwnd, self.px(w), self.px(h)).expect("swapchain");
        self.gpu = Some(Gpu { g, t });
        self.base_key = 0;
        self.content_key = 0;
    }
    /// Give everything graphic back (device, swap chain, surfaces, caches). Next open rebuilds it.
    fn release_gpu(&mut self) {
        if let Some(mut gp) = self.gpu.take() {
            gp.g.teardown_target(&mut gp.t);
            let Gpu { g, t } = gp;
            drop(t);
            g.flush_device();
            drop(g);
        }
        self.base_key = 0;
        self.content_key = 0;
        compact_heaps();
    }
}

/// Scroll target kept inside the body; a body not laid out yet (0 high) leaves it alone, so the
/// first frame of a reopen never snaps the current hour back to midnight
fn clamp_target(target: f32, content_h: f32, view_h: f32) -> f32 {
    if content_h <= 0.0 { return target.max(0.0); }
    target.clamp(0.0, (content_h - view_h).max(0.0))
}

/// Places the window for a show and sets its size: the monitor it lands on is chosen first
/// (pinned: the saved place; else the click point or the cursor), its DPI gives the pixel
/// size, and the size never exceeds that monitor's work area (460x760 DIP is 1140 px high at
/// 150 %, more than a 1080p work area). Offscreen runs keep the full size.
fn place(hwnd: HWND, app: &mut App, offscreen: bool, anchor: Option<(i32, i32)>) -> u32 {
    unsafe {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let saved = if app.pinned { app.st.detached_left.zip(app.st.detached_top) } else { None };
        let refp = match (saved, anchor) { (Some((x, y)), _) | (None, Some((x, y))) => POINT { x, y }, _ => pt };
        let mon = MonitorFromPoint(refp, if saved.is_some() { MONITOR_DEFAULTTONEAREST } else { MONITOR_DEFAULTTOPRIMARY });
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(mon, &mut mi);
        let (mut dx, mut dy) = (96u32, 96u32);
        let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let k = dx as f32 / 96.0;
        let want = (app.st.window_width.unwrap_or(460) as f32, app.st.window_height.unwrap_or(760) as f32);
        let (w, h) = ((want.0 * k).round() as i32, (want.1 * k).round() as i32);
        let r = |r: RECT| (r.left, r.top, r.right, r.bottom);
        let gap = (10.0 * k).round() as i32;
        let (x, y, w2, h2) = if offscreen {
            (GetSystemMetrics(SM_XVIRTUALSCREEN) - w - 200, GetSystemMetrics(SM_YVIRTUALSCREEN), w, h)
        } else if let Some((sx, sy)) = saved {
            let (fw, fh) = fit_size((w, h), r(mi.rcWork), 0);
            let (x, y) = clamp_to_work((sx, sy), (fw, fh), r(mi.rcWork));
            (x, y, fw, fh)
        } else {
            place_rect(anchor, r(mi.rcWork), r(mi.rcMonitor), (w, h), gap)
        };
        // the layout follows the pixels actually given (DIPs)
        app.w = if w2 == w { want.0 } else { w2 as f32 / k };
        app.h = if h2 == h { want.1 } else { h2 as f32 / k };
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, w2, h2, SWP_NOACTIVATE);
        dx
    }
}

/// size capped to the work area minus the gap on both sides
fn fit_size((w, h): (i32, i32), (wl, wt, wr, wb): (i32, i32, i32, i32), gap: i32) -> (i32, i32) {
    (w.min((wr - wl - 2 * gap).max(1)), h.min((wb - wt - 2 * gap).max(1)))
}

/// Window rect for a show: position next to the taskbar (size as asked)
fn place_rect(anchor: Option<(i32, i32)>, work: (i32, i32, i32, i32), mon: (i32, i32, i32, i32), size: (i32, i32), gap: i32) -> (i32, i32, i32, i32) {
    let (w, h) = fit_size(size, work, gap);
    let (x, y) = flyout_pos(anchor, work, mon, (w, h), gap);
    (x, y, w, h)
}

/// v1.3 FlyoutWindow.PositionWindow: next to the taskbar on whichever edge it sits, centred on
/// the click point when there is one (tray icon, pinned taskbar icon), else in the corner
/// (shortcut). Then clamped inside the work area with the gap.
fn flyout_pos(anchor: Option<(i32, i32)>, (wl, wt, wr, wb): (i32, i32, i32, i32), (bl, bt, br, _bb): (i32, i32, i32, i32), (w, h): (i32, i32), gap: i32) -> (i32, i32) {
    let (x, y) = if wt > bt {
        (anchor.map(|a| a.0 - w / 2).unwrap_or(wr - w - gap), wt + gap) // taskbar on top
    } else if wl > bl {
        (wl + gap, anchor.map(|a| a.1 - h / 2).unwrap_or(wb - h - gap)) // left
    } else if wr < br {
        (wr - w - gap, anchor.map(|a| a.1 - h / 2).unwrap_or(wb - h - gap)) // right
    } else {
        (anchor.map(|a| a.0 - w / 2).unwrap_or(wr - w - gap), wb - h - gap) // bottom
    };
    (x.clamp(wl + gap, (wl + gap).max(wr - w - gap)), y.clamp(wt + gap, (wt + gap).max(wb - h - gap)))
}

/// v1.3 PositionWindow for a detached window: Math.Clamp(saved, work.Left, max(work.Left, work.Right - width))
fn clamp_to_work((x, y): (i32, i32), (w, h): (i32, i32), (l, t, r, b): (i32, i32, i32, i32)) -> (i32, i32) {
    (x.clamp(l, l.max(r - w)), y.clamp(t, t.max(b - h)))
}

fn window_pos(hwnd: HWND) -> Option<(i32, i32)> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r).ok()?; }
    Some((r.left, r.top))
}

fn apply_backdrop(hwnd: HWND, dark: bool, mica: bool) {
    unsafe {
        let d: i32 = dark as i32;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &d as *const _ as _, 4);
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corner as *const _ as _, 4);
        let bd = if mica { DWMSBT_TRANSIENTWINDOW } else { DWMSBT_NONE };
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, &bd as *const _ as _, 4);
        let m = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &m);
    }
}

fn render(w: &mut Win, app: &mut App) -> f64 {
    let t0 = Instant::now();
    let dt = w.last_frame.elapsed().as_secs_f32().min(0.05);
    w.last_frame = Instant::now();
    // the last frame's size only counts for the same layout (day, view, search)
    let sig = app.layout_sig();
    if sig == w.layout_sig { app.scroll_target = clamp_target(app.scroll_target, w.content_h, w.view_h); }
    let diff = app.scroll_target - app.scroll;
    let scrolling = diff.abs() > 0.3;
    app.scroll = if scrolling { app.scroll + diff * (1.0 - (-dt * 16.0).exp()) } else { app.scroll_target };
    w.ensure_gpu(app);
    let mut gp = w.gpu.take().unwrap();
    let (g, t) = (&gp.g, &mut gp.t);
    let dpi = w.dpi as f32;
    let mut animating = scrolling;
    let mut drawn_ok = true;
    if !w.layered || app.overlay_active() {
        // one immediate pass (sheet, popover, toast are modal and short)
        let mut f = Frame::new(w.mouse);
        drawn_ok &= g.bind_swap(t, dpi).is_ok();
        g.begin();
        app.draw(g, &mut f);
        if g.end().is_err() { g.unbind(); drawn_ok = false; }
        unsafe { drawn_ok &= t.swap.Present(1, DXGI_PRESENT(0)).is_ok(); }
        if !w.immediate_last { g.hide_layers(t); }
        w.immediate_last = true;
        w.hits = f.hits;
        w.content_h = f.content_h;
        w.view_h = f.view_h;
        animating |= f.animating;
        w.base_key = 0;
        w.content_key = 0;
    } else {
        // base: chrome, redrawn only when its key changes
        let bh = w.base_hits.iter().rposition(|(r, _)| r.has(w.mouse.0, w.mouse.1));
        let bk = app.base_key(bh);
        if bk != w.base_key || w.immediate_last {
            let mut f = Frame::new(w.mouse);
            drawn_ok &= g.bind_swap(t, dpi).is_ok();
            g.begin();
            let (top, bottom, ch) = app.draw_base(g, &mut f);
            if g.end().is_err() { g.unbind(); drawn_ok = false; }
            unsafe { drawn_ok &= t.swap.Present(1, DXGI_PRESENT(0)).is_ok(); }
            w.base_hits = f.hits;
            w.top = top;
            w.view_h = bottom - top;
            w.content_h = ch;
            w.base_key = bk;
            animating |= f.animating || app.syncing || app.search_focus;
        }
        // content: drawn once into its surface (a 3-screen window), redrawn on data/hover/minute
        // changes or when scrolling leaves the window
        let (s0, wh) = ui::App::content_window(w.content_h, w.view_h, app.scroll, if w.content_key == 0 { None } else { Some(w.s0) });
        let in_vp = w.mouse.1 >= w.top && w.mouse.1 < w.top + w.view_h;
        let cm = if in_vp { (w.mouse.0, w.mouse.1 - w.top + app.scroll - s0) } else { (-1.0, -1.0) };
        let ch_hover = if s0 == w.s0 { w.content_hits.iter().rposition(|(r, _)| r.has(cm.0, cm.1)) } else { None };
        let ck = app.content_key((ch_hover, (s0 * 4.0) as i64, (wh * 4.0) as i64));
        if ck != w.content_key {
            let mut f = Frame::new(cm);
            let (wp, hp) = ((app.w * dpi / 96.0).round() as u32, (wh * dpi / 96.0).round() as u32);
            drawn_ok &= g.draw_content_surface(t, wp, hp, dpi, &mut |g| { app.draw_content(g, &mut f, s0, wh); }).is_ok();
            w.content_hits = f.hits;
            w.content_key = ck;
            w.s0 = s0;
            w.win_h = wh;
        }
        let th = app.th();
        let thumb = ui::App::thumb(app.w, w.top, w.view_h, w.content_h, app.scroll);
        drawn_ok &= g.set_layers(t, dpi, w.top, w.view_h, app.scroll - w.s0, thumb, th.border_strong).is_ok();
        if !w.immediate_last && scrolling { unsafe { let _ = DwmFlush(); } }
        w.immediate_last = false;
        // hits: chrome + content moved to the screen and clipped to the viewport
        let vp = ui::R { x: 0.0, y: w.top, w: app.w, h: w.view_h };
        let mut hits = w.base_hits.clone();
        for (r, a) in &w.content_hits {
            let s = ui::R { x: r.x, y: r.y + w.top - (app.scroll - w.s0), w: r.w, h: r.h };
            let c = s.clip_to(&vp);
            if c.w > 0.0 && c.h > 0.0 { hits.push((c, a.clone())); }
        }
        w.hits = hits;
    }
    let cpu = t0.elapsed().as_secs_f64() * 1000.0;
    w.gpu = Some(gp);
    w.animating = animating;
    w.dirty = false;
    // now the size of this layout is known: a target past its end is brought back next frame
    w.layout_sig = sig;
    if app.scroll_target > (w.content_h - w.view_h).max(0.0) + 0.5 && w.content_h > 0.0 { w.dirty = true; }
    // a failed draw is not cached as a good frame: the keys go, the next frame redraws, and a
    // device that keeps failing is rebuilt (3 tries, then the next event tries again)
    if !drawn_ok {
        w.base_key = 0; w.content_key = 0;
        w.fails += 1;
        if w.fails <= 3 { w.dirty = true; if w.fails == 3 { w.release_gpu(); } }
        model::log("[ui] frame not drawn (graphics error): retried");
    } else { w.fails = 0; }
    let hand = w.hits.iter().rev().find(|(r, _)| r.has(w.mouse.0, w.mouse.1)).map(|(_, a)| !matches!(a, Act::CloseOverlay | Act::Swallow)).unwrap_or(false);
    HAND.with(|h| h.set(hand));
    cpu
}
use windows::Win32::Graphics::Dxgi::DXGI_PRESENT;

fn show(w: &mut Win, app: &mut App, activate: bool, offscreen: bool) {
    let size0 = (app.w, app.h);
    let dpi = place(w.hwnd, app, offscreen, w.anchor.take());
    if dpi != w.dpi || size0 != (app.w, app.h) {
        w.dpi = dpi;
        if let Some(gp) = w.gpu.as_mut() { gp.g.unbind(); let _ = gp.g.resize(&mut gp.t, (app.w * dpi as f32 / 96.0).round() as u32, (app.h * dpi as f32 / 96.0).round() as u32); }
        w.base_key = 0; w.content_key = 0;
    }
    // offscreen runs (snapshots, benches, self-tests) keep their overrides. A real show: the
    // first one (a --background start may be days old) and a reopen after REOPEN_GRACE_S hidden
    // or a date change come back on today at the current hour; a quick click-away and back keeps
    // everything.
    let hidden = w.hidden_wall.take();
    if offscreen { app.initial_scroll(); }
    else if hidden.is_none() || ui::reopen_is_fresh(hidden, Local::now()) { app.reopen_fresh(); }
    w.last_frame = Instant::now();
    render(w, app);
    unsafe {
        let _ = ShowWindow(w.hwnd, if activate { SW_SHOW } else { SW_SHOWNOACTIVATE });
        if activate { let _ = SetForegroundWindow(w.hwnd); }
    }
    w.visible = true;
}
/// A launch that lands right after a click-away hide is the same click (no bounce)
fn show_is_bounce(w: &Win, from_click: bool) -> bool { !w.visible && from_click && w.deact_hide.map(|t| t.elapsed().as_millis() < 600).unwrap_or(false) }

fn hide(w: &mut Win) {
    unsafe { let _ = ShowWindow(w.hwnd, SW_HIDE); }
    w.visible = false;
    w.hidden_at = Instant::now();
    w.hidden_wall = Some(Local::now());
}
/// Hidden: drop surfaces and caches now (fast reopen), the whole device after 60 s (see timer 5)
fn hide_and_trim(w: &mut Win) {
    hide(w);
    if let Some(gp) = w.gpu.as_mut() { gp.g.drop_layers(&mut gp.t); gp.g.trim(); }
    compact_heaps();
    w.base_key = 0; w.content_key = 0;
}
const RELEASE_AFTER_S: u64 = 60;

/// window class other processes look for (second launch, takeover); sandboxed runs get their own
fn tray_class() -> String { match notify::sandbox() { Some(n) => format!("FlashCalRsSandbox_{n}"), None => "FlashCalRsFlyout".into() } }
/// NUL-terminated UTF-16 for Win32 string arguments (gfx::wide has no terminator)
fn wz(s: &str) -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() }

fn main() {
    let o = opts();
    // diagnostic modes read the settings but never write them (a first-run import included)
    if o.selftest.is_some() || o.bench.is_some() || o.snapshot.is_some() || o.dump.is_some() { model::NO_SAVE.store(true, std::sync::atomic::Ordering::SeqCst); }
    if let Some(out) = o.dump.clone() { dump_layout(&o, &out); return; }
    { let a: Vec<String> = std::env::args().collect(); if let Some(i) = a.iter().position(|x| x == "--ics-dump") { ics_dump(&a[i + 1..]); return; }
      if let Some(i) = a.iter().position(|x| x == "--ics-probe") { ics_probe(&a[i + 1], &a[i + 2]); return; } }
    // the UI thread's apartment, explicit and held for the whole run: toasts (WinRT), WIC and
    // shell links all run on it
    let _com = util::Com::sta();
    if let Some(sw) = o.switch.clone() { switch(&sw == "--takeover", o.dry); return; }
    if let Some(out) = o.recovery.clone() { test_recovery(&out); return; }
    unsafe { let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2); }
    if let Some(p) = o.snapshot.clone() { snapshot(&p, &o); return; }
    if let Some(p) = o.sync_once.clone() { sync_once(&p); return; }
    let bench = o.bench.clone();
    let t_main = since_process_start_ms();
    // single instance (normal mode): a second launch just opens the running flyout
    let _instance = if bench.is_none() && o.run_for.is_none() && o.selftest.is_none() {
        // v1.3's mutex name: 1.3 and 2.0 never run together (the zip-over upgrade, a handback)
        let mx = wz(&format!("Local\\FlashCal_SingleInstance_v1{}", notify::sandbox().map(|n| format!("_sandbox_{n}")).unwrap_or_default()));
        let h = unsafe { CreateMutexW(None, true, PCWSTR(mx.as_ptr())) };
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe {
                let c = wz(&tray_class());
                match FindWindowW(PCWSTR(c.as_ptr()), PCWSTR::null()) {
                    Ok(other) => { let mut pt = POINT::default(); let _ = GetCursorPos(&mut pt); let _ = PostMessageW(Some(other), WM_SHOWREQ_AT, WPARAM(pt.x as isize as usize), LPARAM(pt.y as isize)); }
                    Err(_) => model::log("[ui] another FlashCal (1.3?) holds the single-instance lock: not starting"),
                }
            }
            return;
        }
        h.ok()
    } else { None };

    // the 1 MB cache is parsed on a worker thread while the window and the device are created
    let loader = std::thread::spawn(|| { let (mut c, src) = model::load_cache(); c.finalize(); (c, src) });
    let st = model::load_settings();

    unsafe {
        let hinst: HINSTANCE = GetModuleHandleW(None).unwrap().into();
        // only the real tray instance owns the class other processes look for (show, quit):
        // benches and self-tests use their own, so a takeover never talks to a test window
        let cls_w = wz(&if _instance.is_some() { tray_class() } else { "FlashCalRsOffscreen".to_string() });
        let cls = PCWSTR(cls_w.as_ptr());
        let wc = WNDCLASSEXW { cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(wndproc), hInstance: hinst, lpszClassName: cls, hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() };
        RegisterClassExW(&wc);
        let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
        let hwnd = CreateWindowExW(ex, cls, w!("FlashCal"), WS_POPUP, 0, 0, 460, 760, None, None, Some(hinst), None).unwrap();
        let dark0 = resolve_dark(o.theme.as_deref().unwrap_or(&st.theme));
        apply_backdrop(hwnd, dark0, st.mica && !o.solid);
        let (ww, wh) = (st.window_width.unwrap_or(460) as f32, st.window_height.unwrap_or(760) as f32);
        let mut win = Win::new(hwnd, 96, o.gpu || st.gpu);
        let dpi = {
            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY);
            let (mut dx, mut dy) = (96u32, 96u32);
            let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            dx
        };
        win.dpi = dpi;
        win.ensure_gpu_wh(ww, wh);
        let t_gfx = since_process_start_ms();
        let (cache, src) = loader.join().unwrap();
        let t_data = since_process_start_ms();
        let mut app = App::new(cache, src, st.clone(), dark0);
        app.has_workiq = mcp::resolve_exe(&st).is_some();
        apply_overrides(&mut app, &o);

        if let Some(out) = o.selftest.clone() {
            win.dpi = dpi;
            run_selftest(&mut win, &mut app, &out);
            return;
        }
        if let Some(out) = bench {
            run_bench(&mut win, &mut app, &out, t_main, t_data, t_gfx);
            return;
        }

        // --run-offscreen N: the full app loop (sync worker included) in an off-screen window,
        // without tray icon or hotkey, quitting after N seconds. Used for unattended checks.
        let offscreen = o.run_for.is_some();
        let quit_at = o.run_for.map(|s| Instant::now() + std::time::Duration::from_secs(s));
        // tray + hotkey
        let mut nid = NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1, uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP, uCallbackMessage: WM_TRAY, ..Default::default() };
        if let Some(i) = load_tray_icon() { nid.hIcon = i; }
        let hk = parse_hotkey(&st.rust_hotkey).or(parse_hotkey("Ctrl+Alt+Shift+C")).unwrap();
        let hk_ok = offscreen || RegisterHotKey(Some(hwnd), 1, hk.0, hk.1).is_ok();
        model::log(&format!("[ui] hotkey {} {}", st.rust_hotkey, if hk_ok { "registered" } else { "FAILED (already taken by another app)" }));
        let mut tip_now = String::new();
        set_tip(&mut nid, &app, &mut tip_now, false);
        let mut tray_ok = offscreen || Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
        if !offscreen { if !tray_ok { model::log("[ui] tray icon not added yet: retried every second"); } taskbar::refresh_async(); }
        SetTimer(Some(hwnd), 4, 1000, None);
        SetTimer(Some(hwnd), 1, 30_000, None);
        SetTimer(Some(hwnd), 2, st.sync_interval_minutes.max(1) * 60_000, None);

        let inbox: Arc<Mutex<Vec<mcp::Msg>>> = Arc::new(Mutex::new(vec![]));
        let hw = hwnd.0 as isize;
        let worker = mcp::spawn_worker(st.clone(), app.cache.clone(), inbox.clone(), move || { let _ = PostMessageW(Some(HWND(hw as *mut _)), WM_SYNC, WPARAM(0), LPARAM(0)); });
        // v1.3 scheduling: quick 8-day sync first, a 42-day one only when the last is stale
        let mut startup_sync = true;
        let mut queued: Option<bool> = None;
        request_sync(&mut app, &worker, mcp::Trigger::Startup, &mut queued);

        if !o.background { show(&mut win, &mut app, !offscreen, offscreen); }
        if !hk_ok { let m = if app.tr.fr { "Raccourci déjà pris par une autre app" } else { "Shortcut already used by another app" }; app.toast(m); }
        model::log(&format!("[ui] first frame {:.0}ms after process start (data {:.0}ms, gfx {:.0}ms)", since_process_start_ms(), t_data, t_gfx));
        let mut down: Option<(f32, f32)> = None;
        let mut notified: std::collections::HashSet<String> = std::collections::HashSet::new();
        // v1.3 start: the AUMID key and the start-with-Windows entry follow the settings. The
        // sandboxed packaging test does it too (its registry writes are redirected)
        if !offscreen || notify::sandbox().is_some() {
            notify::register_aumid();
            let ok = notify::apply_autostart(app.st.auto_start);
            model::log(&format!("[ui] start with Windows {} ({})", if app.st.auto_start { "on" } else { "off" }, if ok { "applied" } else { "registry refused" }));
        }
        if !offscreen { SetTimer(Some(hwnd), 6, 30_000, None); }
        let mut msg = MSG::default();
        'outer: loop {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT { break 'outer; }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if app.quit { break 'outer; }
            let evs: Vec<Ev> = QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut()));
            for ev in evs {
                win.dirty = true;
                match ev {
                    Ev::Move(x, y) => {
                        if win.mouse.0 < 0.0 { let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 }; let _ = TrackMouseEvent(&mut tme); }
                        let k = win.dpi as f32 / 96.0; win.mouse = (x / k, y / k);
                    }
                    Ev::Leave => win.mouse = (-1.0, -1.0),
                    Ev::Down(x, y) => {
                        let k = win.dpi as f32 / 96.0;
                        let p = (x / k, y / k);
                        let drag = app.pinned && !offscreen && matches!(win.hits.iter().rev().find(|(r, _)| r.has(p.0, p.1)).map(|(_, a)| a), Some(Act::BeginDrag));
                        if drag {
                            // the modal move loop runs inside SendMessage and returns when the drag ends
                            let _ = ReleaseCapture();
                            let _ = SendMessageW(hwnd, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
                            if let Some((l, t)) = window_pos(hwnd) { app.st.detached_left = Some(l); app.st.detached_top = Some(t); settings_changed(&mut app, &worker); }
                        } else { down = Some(p); }
                    }
                    Ev::Up(x, y) => {
                        let k = win.dpi as f32 / 96.0;
                        let p = (x / k, y / k);
                        if down.take().is_some() {
                            let act = win.hits.iter().rev().find(|(r, _)| r.has(p.0, p.1)).map(|(_, a)| a.clone());
                            if let Some(a) = act { handle(a, &mut app, &mut win, &worker); }
                            if let Some(t) = app.want_sync.take() { request_sync(&mut app, &worker, t, &mut queued); }
                        }
                    }
                    Ev::Wheel(d) => { if app.detail.is_none() && !app.slots_open { app.scroll_target -= d / 120.0 * 100.0; } }
                    Ev::Char(c) => {
                        if app.capturing_hotkey { }
                        else if let (cap, Some(fs)) = (field_cap(app.focus), field_mut(&mut app)) { if c >= 32 { if let Some(ch) = char::from_u32(c as u32) { if fs.chars().count() < cap { fs.push(ch); } } } }
                        else if app.search_focus && c >= 32 { if let Some(ch) = char::from_u32(c as u32) { app.query.push(ch); app.scroll = 0.0; app.scroll_target = 0.0; } }
                    }
                    Ev::Key(vk) => {
                        let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
                        if app.capturing_hotkey {
                            if vk == VK_ESCAPE.0 as u32 { app.capturing_hotkey = false; continue; }
                            let alt = GetKeyState(VK_MENU.0 as i32) < 0;
                            let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
                            let is_key = (0x30..=0x39).contains(&vk) || (0x41..=0x5A).contains(&vk) || (0x70..=0x87).contains(&vk);
                            if is_key && (ctrl || alt) {
                                let name = if (0x70..=0x87).contains(&vk) { format!("F{}", vk - 0x6F) } else { (vk as u8 as char).to_string() };
                                let combo = [(ctrl, "Ctrl"), (alt, "Alt"), (shift, "Shift")].iter().filter(|x| x.0).map(|x| x.1).collect::<Vec<_>>().join("+") + "+" + &name;
                                let ok = combo == app.st.rust_hotkey || rebind_hotkey(hwnd, &combo);
                                if ok { app.st.rust_hotkey = combo.clone(); let _ = model::save_settings(&app.st); app.toast(&i18n::Tr::fill(app.tr.s.shortcut_saved, &combo)); }
                                else { let m = app.tr.s.shortcut_conflict; app.toast(m); }
                                app.capturing_hotkey = false;
                            }
                            continue;
                        }
                        if app.pop == ui::Pop::Ics && app.focus != ui::Field::None {
                            match VIRTUAL_KEY(vk as u16) {
                                VK_BACK => { if let Some(fs) = field_mut(&mut app) { fs.pop(); } continue; }
                                VK_TAB => { app.focus = if app.focus == ui::Field::IcsUrl { ui::Field::IcsName } else { ui::Field::IcsUrl }; continue; }
                                VK_RETURN => { handle(Act::IcsSubmit, &mut app, &mut win, &worker); continue; }
                                _ if ctrl && vk == 'V' as u32 => { paste_into(&mut app, hwnd); continue; }
                                _ => {}
                            }
                        }
                        if app.pop == ui::Pop::Create && app.focus != ui::Field::None {
                            match VIRTUAL_KEY(vk as u16) {
                                VK_BACK => { if let Some(fs) = field_mut(&mut app) { fs.pop(); } continue; }
                                VK_TAB => { use ui::Field::*; app.focus = match app.focus { Title => Start, Start => End, End => Attendees, Attendees => Location, _ => Title }; continue; }
                                VK_RETURN => { submit_create(&mut app, &worker); continue; }
                                VK_UP | VK_DOWN if matches!(app.focus, ui::Field::Start | ui::Field::End) => {
                                    let step: i32 = if vk == VK_UP.0 as u32 { 15 } else { -15 };
                                    if let Some(fs) = field_mut(&mut app) { if let Some(v) = parse_hm(fs) { let n = (v as i32 + step).clamp(0, 23 * 60 + 45) as u32; *fs = format!("{:02}:{:02}", n / 60, n % 60); } }
                                    continue;
                                }
                                _ if ctrl && vk == 'V' as u32 => { paste_into(&mut app, hwnd); continue; }
                                _ => {}
                            }
                        }
                        match VIRTUAL_KEY(vk as u16) {
                            VK_ESCAPE => {
                                if app.menu != 0 { app.menu = 0; }
                                else if app.month_for_create { app.month_for_create = false; app.pop = ui::Pop::Create; }
                                else if app.pop != ui::Pop::None { app.pop = ui::Pop::None; app.focus = ui::Field::None; }
                                else if app.detail.is_some() { app.detail = None; }
                                else if app.slots_open { app.slots_open = false; }
                                else if !app.query.is_empty() { app.query.clear(); app.initial_scroll(); }
                                else if !app.pinned { hide_and_trim(&mut win); }
                            }
                            VK_BACK if app.search_focus => { app.query.pop(); if app.query.is_empty() { app.initial_scroll(); } }
                            VK_LEFT if !app.search_focus => { let d = app.sel - chrono::Duration::days(1); app.select(d); }
                            VK_RIGHT if !app.search_focus => { let d = app.sel + chrono::Duration::days(1); app.select(d); }
                            VK_HOME if !app.search_focus => { let d = app.now().date_naive(); app.select(d); }
                            _ if ctrl && vk == 'F' as u32 => app.search_focus = true,
                            _ if ctrl && vk == 'T' as u32 => { app.dark = !app.dark; apply_backdrop(hwnd, app.dark, app.mica); }
                            _ if ctrl && vk == 'M' as u32 => { app.mica = !app.mica; apply_backdrop(hwnd, app.dark, app.mica); }
                            _ => {}
                        }
                    }
                    Ev::Deactivate => { if !offscreen && !app.pinned && win.visible && app.pop != ui::Pop::Create && app.pop != ui::Pop::Ics { app.detail = None; app.slots_open = false; app.pop = ui::Pop::None; app.menu = 0; app.search_focus = false; app.capturing_hotkey = false; hide_and_trim(&mut win); win.deact_hide = Some(Instant::now()); } }
                    Ev::Tray(m) => {
                        if m == WM_LBUTTONUP {
                            if win.visible { hide_and_trim(&mut win); } else if win.hidden_at.elapsed().as_millis() > 300 {
                                let mut pt = POINT::default(); let _ = GetCursorPos(&mut pt);
                                win.anchor = Some((pt.x, pt.y));
                                remember_anchor(&mut app, (pt.x, pt.y));
                                show(&mut win, &mut app, true, false);
                            }
                        } else if m == WM_RBUTTONUP {
                            let menu = CreatePopupMenu().unwrap();
                            let ql = wide(app.tr.x.quit_tray).into_iter().chain(std::iter::once(0)).collect::<Vec<u16>>();
                            let _ = AppendMenuW(menu, MF_STRING, 1, PCWSTR(ql.as_ptr()));
                            let mut pt = POINT::default();
                            let _ = GetCursorPos(&mut pt);
                            let _ = SetForegroundWindow(hwnd);
                            let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, None, hwnd, None);
                            let _ = DestroyMenu(menu);
                            if cmd.0 == 1 { break 'outer; }
                        }
                    }
                    Ev::ShowReq(at) => {
                        // v1.3 ToggleFlyout: a second click on the pinned icon closes it. Clicking the
                        // taskbar first deactivates (and hides) the flyout, then the new launch
                        // arrives: ignore it when it lands right after that hide (no bounce).
                        if win.visible && !app.pinned { hide_and_trim(&mut win); }
                        else if show_is_bounce(&win, at.is_some()) {}
                        else {
                            if let Some(a) = at { remember_anchor(&mut app, a); }
                            win.anchor = at.or(app.st.last_anchor);
                            show(&mut win, &mut app, true, false);
                            taskbar::refresh_async();
                        }
                    }
                    // the shortcut opens above the pinned icon (read from the
                    // taskbar), else where an icon last opened it, else in the corner
                    Ev::Hotkey => {
                        if win.visible { hide_and_trim(&mut win); }
                        else {
                            win.anchor = taskbar::cached().or(app.st.last_anchor);
                            show(&mut win, &mut app, true, false);
                            taskbar::refresh_async();
                        }
                    }
                    Ev::Timer(id) => {
                        if id == 4 && quit_at.map(|q| Instant::now() > q).unwrap_or(false) { break 'outer; }
                        if id == 4 && !tray_ok { nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP; tray_ok = Shell_NotifyIconW(NIM_ADD, &nid).as_bool(); if tray_ok { model::log("[ui] tray icon added"); } }
                        if id == 4 && !win.visible && win.gpu.is_some() && win.hidden_at.elapsed().as_secs() >= RELEASE_AFTER_S { win.release_gpu(); model::log("[ui] hidden 60 s: graphics released"); }
                        if id == 2 { request_sync(&mut app, &worker, mcp::Trigger::Timer, &mut queued); }
                        if id == 1 { set_tip(&mut nid, &app, &mut tip_now, !offscreen); }
                        if id == 6 { check_reminders(&app, &mut notified, hwnd, &mut nid); }
                        if id == 3 { if !app.search_focus { let _ = KillTimer(Some(hwnd), 3); } }
                    }
                    Ev::Sync => {
                        let msgs: Vec<mcp::Msg> = std::mem::take(&mut *inbox.lock().unwrap());
                        for m in msgs {
                            match m {
                                mcp::Msg::Synced(c, ms, full) => {
                                    model::log(&format!("[ui] applied {} sync: {} events, {}ms", if full { "full" } else { "fast" }, c.events.len(), ms));
                                    app.syncing = false;
                                    app.sync_failed = false;
                                    app.set_cache(*c);
                                    app.source = "FlashCal-Rust";
                                    let after = if std::mem::take(&mut startup_sync) { mcp::plan(mcp::Trigger::AfterStartupSync, &sync_state(&app), chrono::Utc::now().timestamp()) } else { None };
                                    for full in next_syncs(after, queued.take()) { send_sync(&mut app, &worker, full); }
                                    set_tip(&mut nid, &app, &mut tip_now, !offscreen);
                                }
                                mcp::Msg::IcsAdded(r) => {
                                    app.ics.busy = false;
                                    match r {
                                        Ok(b) => { let n = b.1.len(); ics_added(&mut app, *b); settings_changed(&mut app, &worker); let m = if n > 0 { i18n::Tr::fill(app.tr.s.ics_added, n) } else { app.tr.s.ics_added_zero.to_string() }; app.toast(&m); set_tip(&mut nid, &app, &mut tip_now, !offscreen); }
                                        Err(code) => { app.ics.error = Some(app.ics_error_text(&code)); }
                                    }
                                }
                                mcp::Msg::Update(r) => {
                                    app.update_busy = false;
                                    match &r { Ok(u) if u.newer => { let m = i18n::Tr::fill(app.tr.s.update_available, &u.latest); app.toast(&m); } Ok(_) => { let m = app.tr.s.up_to_date; app.toast(m); } Err(_) => { let m = app.tr.s.update_check_failed; app.toast(m); } }
                                    app.update = Some(r);
                                }
                                mcp::Msg::Failed(e) if e == "no-source" => {
                                    app.syncing = false;
                                    app.sync_failed = true;
                                    app.cache.last_error = Some(app.tr.s.no_source_notice.to_string());
                                    startup_sync = false;
                                    queued = None;
                                }
                                mcp::Msg::Failed(e) => {
                                    app.syncing = false;
                                    app.sync_failed = true;
                                    app.cache.last_error = Some(e);
                                    startup_sync = false;
                                    if let Some(full) = queued.take() { send_sync(&mut app, &worker, full); }
                                }
                                mcp::Msg::Created(r) => {
                                    app.form.busy = false;
                                    match r {
                                        Ok(ev) => {
                                            app.cache.events.push(*ev);
                                            app.cache.finalize();
                                            app.refresh_visible();
                                            app.pop = ui::Pop::None;
                                            app.focus = ui::Field::None;
                                            let m = app.tr.s.created_ok; app.toast(m);
                                            request_sync(&mut app, &worker, mcp::Trigger::Manual, &mut queued);
                                        }
                                        Err(_) => { app.form.error = Some(app.tr.x.workiq_failed.into()); }
                                    }
                                }
                                mcp::Msg::Links(found, asked) => {
                                    if !found.is_empty() {
                                        for (id, l) in &found { for e in app.cache.events.iter_mut().filter(|e| &e.id == id) { links::apply_one(e, l.as_deref()); } }
                                        app.refresh_visible();
                                    }
                                    if asked.is_some() && app.link_pending == asked { app.link_pending = None; }
                                }
                                mcp::Msg::RsvpDone(id, verb, r) => {
                                    if r.is_ok() {
                                        if let Some(e) = app.cache.events.iter_mut().find(|e| e.id == id) {
                                            e.response_status = Some(match verb.as_str() { "accept" => "accepted", "decline" => "declined", _ => "tentativelyAccepted" }.into());
                                        }
                                        app.refresh_visible();
                                        let msg = app.tr.rsvp_sent; app.toast(msg);
                                    } else { let m = app.tr.x.workiq_failed; app.toast(m); }
                                }
                            }
                        }
                    }
                    Ev::Dpi(d) => {
                        if let Some(r) = DPI_RECT.with(|c| c.take()) {
                            let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                        }
                        win.dpi = d;
                        let k = d as f32 / 96.0;
                        if let Some(gp) = win.gpu.as_mut() { gp.g.unbind(); let _ = gp.g.resize(&mut gp.t, (app.w * k).round() as u32, (app.h * k).round() as u32); }
                        win.base_key = 0; win.content_key = 0;
                    }
                    Ev::Theme => { if follows_system(&app.st.theme) { let d = system_dark(); if d != app.dark { app.dark = d; apply_backdrop(hwnd, d, app.mica); } } }
                    Ev::Close => break 'outer,
                    Ev::TaskbarCreated => {
                        // Explorer restarted: its notification area has no icon of ours any more
                        if !offscreen {
                            nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
                            tray_ok = Shell_NotifyIconW(NIM_ADD, &nid).as_bool();
                            model::log(&format!("[ui] taskbar re-created: tray icon {}", if tray_ok { "added again" } else { "not added yet" }));
                            taskbar::invalidate();
                            taskbar::refresh_async();
                        }
                    }
                }
            }
            CAPTURING.with(|c| c.set(app.capturing_hotkey));
            if app.search_focus { SetTimer(Some(hwnd), 3, 530, None); }
            if win.visible && (win.dirty || win.animating) { render(&mut win, &mut app); }
            else if QUEUE.with(|q| q.borrow().is_empty()) { let _ = WaitMessage(); }
        }
        let _ = worker.send(mcp::Cmd::Quit);
        if !offscreen { let _ = Shell_NotifyIconW(NIM_DELETE, &nid); }
        if !nid.hIcon.is_invalid() { let _ = DestroyIcon(nid.hIcon); }
        let (pm, _) = mem_mb();
        model::log(&format!("[ui] exit, private {:.1} MB", pm));
        let _ = DestroyWindow(hwnd);
    }
}

/// Tray tooltip, refreshed every 30 s and after each sync (v1.3 TrayTooltipFormatter)
unsafe fn set_tip(nid: &mut NOTIFYICONDATAW, app: &App, cur: &mut String, live: bool) {
    let t = tip::format(&app.cache.events, &layout::enabled_ids(&app.st, &app.cache.calendars), chrono::Utc::now().timestamp(), &Local, &app.tr.lang);
    if t == *cur { return; }
    *cur = t;
    let w = wide(cur);
    let n = w.len().min(127);
    nid.szTip = [0; 128];
    nid.szTip[..n].copy_from_slice(&w[..n]);
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    if live { unsafe { let _ = Shell_NotifyIconW(NIM_MODIFY, nid); } }
}

fn sync_state(app: &App) -> mcp::SyncState {
    mcp::SyncState { last_full: app.cache.last_full_ts(), has_calendars: !app.cache.calendars.is_empty(), full_interval_min: app.st.full_sync_interval_minutes }
}
fn send_sync(app: &mut App, worker: &std::sync::mpsc::Sender<mcp::Cmd>, full: bool) {
    app.syncing = true;
    let _ = worker.send(mcp::Cmd::Sync(full));
}
/// Starts the sync the trigger calls for; while one runs, a full request waits its turn
fn request_sync(app: &mut App, worker: &std::sync::mpsc::Sender<mcp::Cmd>, t: mcp::Trigger, queued: &mut Option<bool>) {
    let Some(full) = mcp::plan(t, &sync_state(app), chrono::Utc::now().timestamp()) else { return };
    if app.syncing { if full || t == mcp::Trigger::CalendarsChanged { *queued = Some(queued.unwrap_or(false) || full); } return; }
    send_sync(app, worker, full);
}

/// Syncs to start once one finished: the startup follow-up and what waited in the queue
fn next_syncs(after_startup: Option<bool>, queued: Option<bool>) -> Vec<bool> {
    match (after_startup, queued) { (None, None) => vec![], (a, q) => vec![a.unwrap_or(false) || q.unwrap_or(false)] }
}

fn handle(a: Act, app: &mut App, win: &mut Win, worker: &std::sync::mpsc::Sender<mcp::Cmd>) {
    if !matches!(a, Act::SearchFocus | Act::SearchClear) { app.search_focus = false; }
    if !matches!(a, Act::Focus(_) | Act::Swallow) && app.pop != ui::Pop::Create { app.focus = ui::Field::None; }
    if !matches!(a, Act::CaptureHotkey | Act::Swallow) { app.capturing_hotkey = false; }
    match a {
        Act::FreeSlots => { app.slots_open = !app.slots_open; app.slots_t0 = Instant::now(); }
        Act::Calendars => toggle_pop(app, ui::Pop::Calendars),
        Act::Settings => { app.st.auto_start = notify::autostart_enabled(); toggle_pop(app, ui::Pop::Settings); }
        Act::DatePicker => { app.month_view = app.sel; app.month_for_create = false; toggle_pop(app, ui::Pop::Month); }
        Act::MonthPrev => { app.month_view = add_months(app.month_view, -1); }
        Act::MonthNext => { app.month_view = add_months(app.month_view, 1); }
        Act::PickDate(d) => {
            if app.month_for_create { app.form.date = d; app.month_for_create = false; app.pop = ui::Pop::Create; }
            else { app.view = View::Day; app.select(d); app.pop = ui::Pop::None; }
        }
        Act::ToggleCal(i) => {
            if let Some(id) = app.cache.calendars.get(i).map(|c| c.id.clone()) {
                let mut ids = layout::enabled_ids(&app.st, &app.cache.calendars);
                ids.retain(|x| x != "default");
                if let Some(p) = ids.iter().position(|x| *x == id) { ids.remove(p); } else { ids.push(id); }
                app.st.enabled_calendar_ids = ids;
                settings_changed(app, worker);
                app.want_sync = Some(mcp::Trigger::CalendarsChanged);
            }
        }
        Act::ToggleDeclined => { app.st.show_declined = !app.st.show_declined; settings_changed(app, worker); }
        Act::AddIcs => open_ics(app),
        Act::IcsColor(k) => { app.ics.color = ics::COLORS[k % ics::COLORS.len()].to_string(); }
        Act::IcsCycle(i) => {
            if let Some(fd) = app.st.ics_feeds.get_mut(i) {
                let k = ics::COLORS.iter().position(|c| *c == fd.color_preset).map(|k| k + 1).unwrap_or(0) % ics::COLORS.len();
                fd.color_preset = ics::COLORS[k].into();
                let (id, col) = (fd.id.clone(), fd.color_preset.clone());
                for c in app.cache.calendars.iter_mut().filter(|c| c.id == id) { c.color_token = Some(col.clone()); }
                for e in app.cache.events.iter_mut().filter(|e| e.calendar_id.as_deref() == Some(id.as_str())) { e.color_preset = Some(col.clone()); }
                settings_changed(app, worker);
            }
        }
        Act::IcsDelete(i) => {
            if i < app.st.ics_feeds.len() {
                let fd = app.st.ics_feeds.remove(i);
                app.st.enabled_calendar_ids.retain(|x| *x != fd.id);
                app.cache.calendars.retain(|c| c.id != fd.id);
                app.cache.events.retain(|e| e.calendar_id.as_deref() != Some(fd.id.as_str()));
                app.cache.feed_errors.remove(&fd.id);
                feeds::forget(&fd.id);
                // the worker drops them from its cache and saves it when it gets the settings
                settings_changed(app, worker);
                app.ics.hosts.retain(|(id, _)| *id != fd.id);
                let m = app.tr.s.ics_removed; app.toast(m);
            }
        }
        Act::IcsSubmit => {
            if app.ics.busy || app.ics.url.trim().is_empty() { return; }
            if ics::normalize_feed_url(&app.ics.url).is_none() { app.ics.error = Some(app.tr.x.ics_bad_url.into()); return; }
            app.ics.busy = true;
            app.ics.error = None;
            let _ = worker.send(mcp::Cmd::AddIcs(app.ics.url.trim().to_string(), app.ics.name.trim().to_string(), app.ics.color.clone()));
        }
        Act::CheckUpdate => { if !app.update_busy { app.update_busy = true; let _ = worker.send(mcp::Cmd::CheckUpdate); } }
        Act::OpenRelease => { if let Some(Ok(u)) = &app.update { if let Some(url) = u.url.as_deref().and_then(update::sanitize_release_url) { let _ = open_url(&url); } } }
        Act::SetTheme(k) => {
            app.st.theme = ["auto", "dark", "light"][k as usize].into();
            app.dark = resolve_dark(&app.st.theme);
            apply_backdrop(win.hwnd, app.dark, app.mica);
            settings_changed(app, worker);
        }
        Act::OpenMenu(k) => { app.menu = if app.menu == k { 0 } else { k }; }
        Act::SetLang(i) => { app.st.language = i18n::LANGS[i].into(); app.tr = i18n::tr(&app.st.language); app.menu = 0; settings_changed(app, worker); }
        Act::SetReminder(m) => { app.st.reminder_lead_minutes = m; app.menu = 0; settings_changed(app, worker); }
        Act::CaptureHotkey => { app.capturing_hotkey = !app.capturing_hotkey; }
        Act::ToggleAutostart => {
            let on = !notify::autostart_enabled();
            if notify::set_autostart(on) { app.st.auto_start = on; settings_changed(app, worker); }
        }
        Act::ToggleMica => { app.mica = !app.mica; app.st.mica = app.mica; apply_backdrop(win.hwnd, app.dark, app.mica); settings_changed(app, worker); }
        Act::Quit => { app.quit = true; }
        Act::Focus(fl) => { app.focus = fl; app.search_focus = false; }
        Act::Dur(m) => {
            if let Some(s0) = parse_hm(&app.form.start) { let e = (s0 + m as u32).min(23 * 60 + 59); app.form.end = format!("{:02}:{:02}", e / 60, e % 60); }
            app.form.all_day = false;
        }
        Act::ToggleAllDay => app.form.all_day = !app.form.all_day,
        Act::ToggleTeams => app.form.teams = !app.form.teams,
        Act::CreateDate => { app.month_view = app.form.date; app.month_for_create = true; app.pop = ui::Pop::Month; app.pop_t0 = Instant::now() - std::time::Duration::from_millis(400); }
        Act::MoreInOutlook => { let _ = open_url("https://outlook.office.com/calendar/deeplink/compose"); }
        Act::Create => submit_create(app, worker),
        Act::Refresh => { app.want_sync = Some(mcp::Trigger::Manual); }
        Act::Pin => {
            // v1.3 setPinned: saved, and the current place becomes the detached position
            app.pinned = !app.pinned;
            app.st.is_pinned = app.pinned;
            if app.pinned { if let Some((l, t)) = window_pos(win.hwnd) { app.st.detached_left = Some(l); app.st.detached_top = Some(t); } }
            settings_changed(app, worker);
        }
        Act::BeginDrag => {}
        Act::SearchFocus => app.search_focus = true,
        Act::SearchClear => { app.query.clear(); app.initial_scroll(); }
        Act::Today => { let d = app.now().date_naive(); app.view = View::Day; app.select(d); }
        Act::ViewDay => { app.view = View::Day; app.initial_scroll(); }
        Act::ViewAgenda => { app.view = View::Agenda; app.scroll = 0.0; app.scroll_target = 0.0; }
        Act::Add => open_create(app),
        Act::WeekPrev => { let d = app.sel - chrono::Duration::days(7); app.select(d); }
        Act::WeekNext => { let d = app.sel + chrono::Duration::days(7); app.select(d); }
        Act::SelectDay(d) => { app.view = View::Day; app.select(d); }
        Act::Open(k) => {
            let Some(i) = app.find(&k) else { return };
            app.slots_open = false; app.detail = Some(i); app.detail_t0 = Instant::now();
            // no link from Outlook: the worker reads the invitation (once, then from links.json)
            let e = &app.cache.events[i];
            if app.has_workiq && e.join_url.is_none() && !e.id.is_empty() && !e.is_cancelled && !e.calendar_id.as_deref().unwrap_or("").starts_with(ics::ID_PREFIX) {
                app.link_pending = Some(e.id.clone());
                let _ = worker.send(mcp::Cmd::FindLink(e.id.clone()));
            }
        }
        Act::Join(k) => {
            let Some(i) = app.find(&k) else { return };
            let ok = links::join_target(&app.cache.events[i]).map(|u| open_url(&u)).unwrap_or(false);
            if !ok { let m = app.tr.x.open_failed; app.toast(m); }
            else if !app.pinned { app.detail = None; hide(win); }
        }
        Act::CloseOverlay => {
            if app.menu != 0 { app.menu = 0; }
            else if app.month_for_create { app.month_for_create = false; app.pop = ui::Pop::Create; }
            else { app.detail = None; app.slots_open = false; app.pop = ui::Pop::None; app.focus = ui::Field::None; app.capturing_hotkey = false; }
        }
        Act::Chat(k) => {
            let Some(i) = app.find(&k) else { return };
            let ok = app.cache.events[i].join_url.as_deref().and_then(ics::teams_chat_link).map(|u| open_url(&u)).unwrap_or(false);
            if !ok { let m = app.tr.x.open_failed; app.toast(m); }
            else if !app.pinned { app.detail = None; hide(win); }
        }
        Act::CopyLink(k) => {
            let Some(i) = app.find(&k) else { return };
            if let Some(u) = app.cache.events[i].join_url.clone() { let m = if copy_text(win.hwnd, &u) { app.tr.link_copied } else { app.tr.x.copy_failed }; app.toast(m); }
        }
        Act::OpenWeb(k) => {
            let Some(i) = app.find(&k) else { return };
            if let Some(u) = app.cache.events[i].web_link.clone() { if !open_url(&u) { let m = app.tr.x.open_failed; app.toast(m); } }
        }
        Act::Rsvp(k, verb) => { let Some(i) = app.find(&k) else { return }; let id = app.cache.events[i].id.clone(); let _ = worker.send(mcp::Cmd::Rsvp(id, verb.to_string())); }
        Act::WorkStart => { app.st.workday_start_hour = if app.st.workday_start_hour >= 10 { 7 } else { app.st.workday_start_hour + 1 }; }
        Act::WorkEnd => { app.st.workday_end_hour = if app.st.workday_end_hour >= 20 { 16 } else { app.st.workday_end_hour + 1 }; }
        Act::SlotDay => app.slot_week = false,
        Act::SlotWeek => app.slot_week = true,
        Act::CopySlots => {
            let text = app.slots_copy_text();
            let ok = copy_text(win.hwnd, &text);
            let m = if ok { app.tr.slots_copied } else { app.tr.x.copy_failed }; app.toast(m);
            if ok { app.slots_open = false; }
        }
        Act::OpenOutlook => { let _ = open_url("https://outlook.office.com/calendar/view/day"); }
        Act::Swallow => {}
        Act::ToggleBackdrop => { app.st.backdrop = !app.st.backdrop; if !app.st.backdrop { if let Some(gp) = win.gpu.as_ref() { gp.g.drop_backdrop(); } } let _ = model::save_settings(&app.st); }
    }
}

/// v1.3 openIcsSheet: empty form, an unused colour, focus on the URL
fn open_ics(app: &mut App) {
    let used: Vec<&str> = app.st.ics_feeds.iter().map(|f| f.color_preset.as_str()).collect();
    let color = ics::COLORS.iter().find(|c| !used.contains(c)).copied().unwrap_or(ics::COLORS[app.st.ics_feeds.len() % ics::COLORS.len()]);
    let hosts = app.st.ics_feeds.iter().map(|f| (f.id.clone(), feeds::feed_url(f).map(|u| ics::host_hint(&u)).unwrap_or_else(|| "ICS".into()))).collect();
    app.ics = ui::IcsForm { url: String::new(), name: String::new(), color: color.into(), busy: false, error: None, hosts };
    toggle_pop(app, ui::Pop::Ics);
    app.pop = ui::Pop::Ics;
    app.focus = ui::Field::IcsUrl;
}

/// a validated feed joins the settings (enabled), the calendar list and the cache
fn ics_added(app: &mut App, (cfg, evs, cal): mcp::IcsAdded) {
    if app.st.enabled_calendar_ids.is_empty() {
        // an empty list means "default calendar only": keep it and add the feed
        app.st.enabled_calendar_ids = layout::enabled_ids(&app.st, &app.cache.calendars).into_iter().filter(|x| x != "default").collect();
    }
    if !app.st.enabled_calendar_ids.contains(&cfg.id) { app.st.enabled_calendar_ids.push(cfg.id.clone()); }
    app.ics.hosts.push((cfg.id.clone(), feeds::feed_url(&cfg).map(|u| ics::host_hint(&u)).unwrap_or_default()));
    app.st.ics_feeds.push(cfg);
    app.cache.calendars.retain(|c| c.id != cal.id);
    app.cache.calendars.push(cal);
    app.cache.events.extend(evs);
    app.cache.finalize();
    app.ics.url.clear();
    app.ics.name.clear();
    app.ics.error = None;
    let used: Vec<String> = app.st.ics_feeds.iter().map(|f| f.color_preset.clone()).collect();
    app.ics.color = ics::COLORS.iter().find(|c| !used.iter().any(|u| u == *c)).copied().unwrap_or("preset4").into();
}

fn toggle_pop(app: &mut App, p: ui::Pop) {
    app.slots_open = false;
    app.detail = None;
    app.menu = 0;
    app.pop = if app.pop == p { ui::Pop::None } else { p };
    app.pop_t0 = Instant::now();
}

fn add_months(d: chrono::NaiveDate, n: i32) -> chrono::NaiveDate {
    use chrono::Datelike;
    let m0 = d.year() * 12 + d.month0() as i32 + n;
    chrono::NaiveDate::from_ymd_opt(m0.div_euclid(12), m0.rem_euclid(12) as u32 + 1, 1).unwrap_or(d)
}

fn parse_hm(s: &str) -> Option<u32> {
    let d: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    let (h, m): (u32, u32) = match d.len() { 1 | 2 => (d.parse().ok()?, 0), 3 => (d[..1].parse().ok()?, d[1..].parse().ok()?), 4 => (d[..2].parse().ok()?, d[2..].parse().ok()?), _ => return None };
    if h < 24 && m < 60 { Some(h * 60 + m) } else { None }
}

/// v1.3 openCreateDrawer: next full hour, 30 minutes, Teams on
fn open_create(app: &mut App) {
    use chrono::Timelike;
    let h = (app.now().hour() + 1).min(22);
    app.form = ui::CreateForm { title: String::new(), date: app.sel, start: format!("{:02}:00", h), end: format!("{:02}:30", h.min(23)), all_day: false, teams: true, attendees: String::new(), location: String::new(), error: None, busy: false };
    toggle_pop(app, ui::Pop::Create);
    app.pop = ui::Pop::Create;
    app.focus = ui::Field::Title;
}

fn submit_create(app: &mut App, worker: &std::sync::mpsc::Sender<mcp::Cmd>) {
    use chrono::TimeZone;
    let f = &app.form;
    let title = f.title.trim().to_string();
    if title.is_empty() || f.busy { return; }
    let (s, e) = if f.all_day {
        let s = chrono::Utc.from_utc_datetime(&f.date.and_hms_opt(0, 0, 0).unwrap());
        (s, s + chrono::Duration::days(1))
    } else {
        let (Some(a), Some(b)) = (parse_hm(&f.start), parse_hm(&f.end)) else { app.form.error = Some(app.tr.s.invalid_range.into()); return; };
        let ls = chrono::Local.from_local_datetime(&f.date.and_hms_opt(a / 60, a % 60, 0).unwrap()).earliest();
        let le = chrono::Local.from_local_datetime(&f.date.and_hms_opt(b / 60, b % 60, 0).unwrap()).earliest();
        match (ls, le) { (Some(x), Some(y)) if y > x => (x.with_timezone(&chrono::Utc), y.with_timezone(&chrono::Utc)), _ => { app.form.error = Some(app.tr.s.invalid_range.into()); return; } }
    };
    let mut body = serde_json::json!({
        "subject": title,
        "start": { "dateTime": s.format("%Y-%m-%dT%H:%M:%S").to_string(), "timeZone": "UTC" },
        "end": { "dateTime": e.format("%Y-%m-%dT%H:%M:%S").to_string(), "timeZone": "UTC" },
        "isAllDay": f.all_day,
    });
    if !f.location.trim().is_empty() { body["location"] = serde_json::json!({ "displayName": f.location.trim() }); }
    if f.teams { body["isOnlineMeeting"] = true.into(); body["onlineMeetingProvider"] = "teamsForBusiness".into(); }
    let att: Vec<serde_json::Value> = f.attendees.split(|c: char| c == ',' || c == ';' || c.is_whitespace()).map(|x| x.trim()).filter(|x| x.contains('@')).map(|a| serde_json::json!({ "emailAddress": { "address": a }, "type": "required" })).collect();
    if !att.is_empty() { body["attendees"] = att.into(); }
    let cal = app.cache.calendars.iter().find(|c| c.is_default).map(|c| c.id.clone()).unwrap_or_else(|| "default".into());
    app.form.error = None;
    app.form.busy = true;
    let _ = worker.send(mcp::Cmd::Create("/me/events".into(), body, cal));
}

fn settings_changed(app: &mut App, worker: &std::sync::mpsc::Sender<mcp::Cmd>) {
    app.refresh_visible();
    let _ = model::save_settings(&app.st);
    let _ = worker.send(mcp::Cmd::Settings(Box::new(app.st.clone())));
}

/// v1.3 ToastReminderService: every 30 s, events starting within the lead time, once each
fn check_reminders(app: &App, notified: &mut std::collections::HashSet<String>, hwnd: HWND, nid: &mut NOTIFYICONDATAW) {
    let lead = app.st.reminder_lead_minutes as i64 * 60;
    if lead <= 0 { return; }
    let now = chrono::Utc::now().timestamp();
    for &i in &app.vis {
        let e = &app.cache.events[i];
        if e.is_cancelled || e.is_all_day || e.is_declined() { continue; }
        let d = e.s - now;
        if d <= 0 || d > lead { continue; }
        if !notified.insert(format!("{}|{}", e.id, e.s)) { continue; }
        let tl = format!("{} - {}", layout::hm(e.start_local()), layout::hm(e.end_local()));
        let sub = match e.location.as_deref().filter(|l| !l.is_empty()) { Some(l) => format!("{tl} | {l}"), None => tl.clone() };
        let url = links::join_target(e).filter(|u| safe_to_open(u));
        let label = match e.join_url.as_deref() {
            Some(u) if u.contains("teams.") => app.tr.s.join_teams,
            Some(u) if u.contains("meet.google") => app.tr.s.join_meet,
            Some(u) if u.contains("zoom.") => app.tr.s.join_zoom,
            Some(u) if u.contains("webex") => app.tr.s.join_webex,
            _ => app.tr.join_short,
        };
        let r = notify::toast(&e.title, &sub, url.as_deref().map(|u| (label, u)));
        model::log(&format!("[reminder] {} in {} min: {}", e.id.chars().take(12).collect::<String>(), d / 60, if r.is_ok() { "toast" } else { "balloon" }));
        if r.is_err() {
            // fallback: tray balloon, like v1.3
            nid.uFlags = NIF_INFO;
            let t = wide(&e.title); let b = wide(&sub);
            nid.szInfoTitle = [0; 64]; nid.szInfo = [0; 256];
            nid.szInfoTitle[..t.len().min(63)].copy_from_slice(&t[..t.len().min(63)]);
            nid.szInfo[..b.len().min(255)].copy_from_slice(&b[..b.len().min(255)]);
            unsafe { let _ = Shell_NotifyIconW(NIM_MODIFY, nid); }
            let _ = hwnd;
        }
    }
    if notified.len() > 400 { notified.clear(); }
}

/// Real window, real swap chain, placed off-screen and shown without activation (no focus
/// taken, nothing appears on the user's screen). Measures what the user would feel.
fn run_bench(win: &mut Win, app: &mut App, out: &str, t_main: f64, t_data: f64, t_gfx: f64) {
    let pump = |ms: u128| {
        let t = Instant::now();
        let mut msg = MSG::default();
        while t.elapsed().as_millis() < ms {
            unsafe { while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() { let _ = TranslateMessage(&msg); DispatchMessageW(&msg); } }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        QUEUE.with(|q| q.borrow_mut().clear());
    };
    show(win, app, false, true);
    unsafe { let _ = DwmFlush(); }
    let t_first = since_process_start_ms();
    // the renderer actually created (a GPU request can fall back to WARP)
    let renderer = win.gpu.as_ref().map(|g| if g.g.warp { "warp" } else { "gpu" }).unwrap_or("none");
    let (priv_first, ws_first) = mem_mb();
    pump(2000);
    let (priv_idle, ws_idle) = mem_mb();
    // hide/show toggles right after use (warm)
    let mut toggles = vec![];
    for _ in 0..15 {
        hide(win);
        std::thread::sleep(std::time::Duration::from_millis(40));
        let t = Instant::now();
        show(win, app, false, true);
        unsafe { let _ = DwmFlush(); }
        toggles.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    // smooth scroll: 240 frames, CPU of the whole process (all threads) per frame
    let scroll_run = |win: &mut Win, app: &mut App| -> (f64, f64, f64) {
        let mut cpu = vec![];
        let cpu0 = proc_cpu_ms();
        let t = Instant::now();
        for i in 0..240 {
            if std::env::var("FCR_BENCH_STATIC").is_err() { app.scroll_target = if (i / 60) % 2 == 0 { 900.0 } else { 300.0 }; }
            win.mouse = (200.0, 400.0);
            cpu.push(render(win, app));
        }
        let s = t.elapsed().as_secs_f64();
        cpu.sort_by(|a, b| a.partial_cmp(b).unwrap());
        ((proc_cpu_ms() - cpu0) / 240.0, 240.0 / s, cpu[120])
    };
    win.layered = false;
    let (imm_cpu, imm_fps, imm_med) = scroll_run(win, app);
    win.layered = true;
    let (lay_cpu, lay_fps, lay_med) = scroll_run(win, app);
    // detail sheet frames
    let first_ev = app.vis.iter().copied().find(|&i| layout::on_date(&app.cache.events[i], app.sel)).or(app.vis.first().copied());
    app.detail = first_ev;
    app.detail_t0 = Instant::now();
    let t_sheet = Instant::now();
    let mut sheet_frames = 0;
    while t_sheet.elapsed().as_millis() < 250 { render(win, app); sheet_frames += 1; }
    app.detail = None;
    render(win, app);
    let (priv_after, ws_after) = mem_mb();
    // hidden, warm (surfaces dropped, device kept)
    hide_and_trim(win);
    pump(3000);
    let (priv_hidden, _) = mem_mb();
    let mut warm_opens = vec![];
    for _ in 0..8 {
        let t = Instant::now();
        show(win, app, false, true);
        unsafe { let _ = DwmFlush(); }
        warm_opens.push(t.elapsed().as_secs_f64() * 1000.0);
        hide_and_trim(win);
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
    // hidden long (graphics released after 60 s in the real app)
    win.release_gpu();
    pump(3000);
    let (priv_released, ws_released) = mem_mb();
    let mut cold_opens = vec![];
    for _ in 0..6 {
        let t = Instant::now();
        show(win, app, false, true);
        unsafe { let _ = DwmFlush(); }
        cold_opens.push(t.elapsed().as_secs_f64() * 1000.0);
        hide(win);
        win.release_gpu();
        std::thread::sleep(std::time::Duration::from_millis(80));
    }
    pump(3000);
    let (priv_cycles, _) = mem_mb();
    let r1 = |x: f64| (x * 10.0).round() / 10.0;
    let r2 = |x: f64| (x * 100.0).round() / 100.0;
    let med = |v: &Vec<f64>| { let mut v = v.clone(); v.sort_by(|a, b| a.partial_cmp(b).unwrap()); v[v.len() / 2] };
    let exe_mb = std::env::current_exe().ok().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len() as f64 / 1048576.0).unwrap_or(0.0);
    let res = serde_json::json!({
        "exeMB": r2(exe_mb),
        "renderer": renderer,
        "dpi": win.dpi,
        "events": app.cache.events.len(),
        "dataSource": app.source,
        "msToMain": r1(t_main),
        "msToGpuReady": r1(t_gfx),
        "msToDataLoaded": r1(t_data),
        "msToFirstFrameComposited": r1(t_first),
        "privateMB_firstFrame": r1(priv_first),
        "privateMB_idle2s": r1(priv_idle),
        "privateMB_afterScrollAndSheet": r1(priv_after),
        "privateMB_hiddenWarm": r1(priv_hidden),
        "privateMB_hiddenReleased": r1(priv_released),
        "privateMB_releasedAfter6OpenCycles": r1(priv_cycles),
        "workingSetMB_firstFrame": r1(ws_first),
        "workingSetMB_idle2s": r1(ws_idle),
        "workingSetMB_after": r1(ws_after),
        "workingSetMB_hiddenReleased": r1(ws_released),
        "toggleShowMs_median": r1(med(&toggles)),
        "openFromHiddenWarmMs_median": r1(med(&warm_opens)),
        "openFromReleasedMs_median": r1(med(&cold_opens)),
        "openFromReleasedMs_all": cold_opens.iter().map(|x| r1(*x)).collect::<Vec<_>>(),
        "scroll_immediate_cpuMsPerFrame_allThreads": r2(imm_cpu),
        "scroll_immediate_fps": r1(imm_fps),
        "scroll_immediate_renderMs_median": r2(imm_med),
        "scroll_layered_cpuMsPerFrame_allThreads": r2(lay_cpu),
        "scroll_layered_fps": r1(lay_fps),
        "scroll_layered_renderMs_median": r2(lay_med),
        "sheetAnimFramesIn250ms": sheet_frames,
    });
    let _ = std::fs::write(out, serde_json::to_vec_pretty(&res).unwrap());
    unsafe { let _ = DestroyWindow(win.hwnd); }
}

/// Parity data for scripts/parity.mjs: the same computations as layout.js (lanes, next
/// meeting, free slots) over every day of the cache, written as JSON.
fn dump_layout(o: &Opts, out: &str) {
    use chrono::{Duration, TimeZone};
    let st = model::load_settings();
    let mut c = match &o.cache {
        Some(p) => std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<model::Cache>(b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&b)).ok()).unwrap_or_default(),
        None => model::load_cache().0,
    };
    c.finalize();
    let vis = layout::visible(&c.events, &st);
    let first = c.events.iter().filter(|e| !e.is_all_day).map(|e| e.s).min().unwrap_or(0);
    let last = c.events.iter().filter(|e| !e.is_all_day).map(|e| e.e).max().unwrap_or(0);
    let d0 = Local.timestamp_opt(first, 0).unwrap().date_naive() - Duration::days(1);
    let d1 = Local.timestamp_opt(last, 0).unwrap().date_naive() + Duration::days(1);
    let mut days = vec![];
    let mut d = d0;
    while d <= d1 {
        let (all_day, placed) = layout::day_layout(&c.events, &vis, d);
        let mut nexts = vec![];
        for &(h, m) in &[(7u32, 58u32), (9, 0), (9, 50), (11, 53), (12, 59), (14, 22), (16, 40), (18, 5)] {
            let now = Local.from_local_datetime(&d.and_hms_opt(h, m, 0).unwrap()).earliest().unwrap();
            let n = layout::next_meeting(&c.events, &vis, now.timestamp());
            nexts.push(serde_json::json!({ "at": format!("{:02}:{:02}", h, m), "id": n.as_ref().map(|n| c.events[n.idx].id.clone()), "live": n.as_ref().map(|n| n.live), "mins": n.as_ref().map(|n| n.mins) }));
        }
        let mut slots = vec![];
        for &(h, m) in &[(8u32, 0u32), (13, 7), (19, 0)] {
            let now = Local.from_local_datetime(&d.and_hms_opt(h, m, 0).unwrap()).earliest().unwrap();
            for lang in ["fr", "en"] {
                let tr = i18n::tr(lang);
                for week in [false, true] {
                    let (n, text) = layout::free_slots(&c.events, &st, d, week, now, &tr);
                    slots.push(serde_json::json!({ "at": format!("{:02}:{:02}", h, m), "lang": lang, "mode": if week { "week" } else { "day" }, "count": n, "text": text }));
                }
            }
        }
        let agenda: Vec<serde_json::Value> = layout::agenda(&c.events, &vis, d).iter().map(|(gd, ids)| serde_json::json!({ "date": gd.format("%Y-%m-%d").to_string(), "ids": ids.iter().map(|&i| c.events[i].id.clone()).collect::<Vec<_>>() })).collect();
        let mut dates = serde_json::Map::new();
        for lang in i18n::LANGS {
            let tr = i18n::tr(lang);
            dates.insert(lang.to_string(), serde_json::json!([tr.date_long(d), tr.date_agenda(d), tr.date_search(d), tr.date_detail(d), tr.month_year(d), tr.date_short(d)]));
        }
        days.push(serde_json::json!({
            "agenda": agenda,
            "dates": dates,
            "date": d.format("%Y-%m-%d").to_string(),
            "allDay": all_day.iter().map(|&i| c.events[i].id.clone()).collect::<Vec<_>>(),
            "placed": placed.iter().map(|p| serde_json::json!({ "id": c.events[p.idx].id, "top": p.top, "height": p.height, "lane": p.lane, "lanes": p.lanes, "span": p.span })).collect::<Vec<_>>(),
            "next": nexts,
            "slots": slots,
        }));
        d += Duration::days(1);
    }
    let searches: Vec<serde_json::Value> = ["copilot", "teams", "a", "dé", "zzzz", "@"].iter().map(|q| serde_json::json!({ "q": q, "groups": layout::search(&c.events, &vis, q).iter().map(|(gd, ids)| serde_json::json!({ "date": gd.format("%Y-%m-%d").to_string(), "ids": ids.iter().map(|&i| c.events[i].id.clone()).collect::<Vec<_>>() })).collect::<Vec<_>>() })).collect();
    let mut titles: Vec<String> = c.events.iter().map(|e| e.title.clone()).collect();
    titles.extend(["bank holiday", "Bank Holiday", "Été", "ete", "Ete", "é", "e", "10:00 sync", "9 sync", "[Hold]", "(Hold)", "_x", "-x", "Zoë", "zoe", "Å", "a b", "ab", "a-b", "🎄 tree", "tree 🎄"].iter().map(|s| s.to_string()));
    titles.sort_by(|a, b| layout::locale_cmp(a, b));
    titles.dedup();
    let res = serde_json::json!({
        "titlesSorted": titles,
        "searches": searches,
        "state": { "enabledCalendarIds": st.enabled_calendar_ids, "showDeclined": st.show_declined, "workdayStartHour": st.workday_start_hour, "workdayEndHour": st.workday_end_hour, "minFreeSlotMinutes": st.min_free_slot_minutes },
        "days": days,
    });
    let _ = std::fs::write(out, serde_json::to_vec_pretty(&res).unwrap());
}

/// characters a field takes (typing and pasting alike)
fn field_cap(f: ui::Field) -> usize { if f == ui::Field::IcsUrl { 4096 } else { 160 } }

fn paste_into(app: &mut App, hwnd: HWND) {
    let cap = field_cap(app.focus);
    if let (Some(t), Some(fs)) = (paste_text(hwnd), field_mut(app)) {
        let room = cap.saturating_sub(fs.chars().count());
        fs.extend(t.trim().chars().filter(|c| !c.is_control()).take(room));
    }
}

fn field_mut(app: &mut App) -> Option<&mut String> {
    if app.pop == ui::Pop::Ics {
        return match app.focus { ui::Field::IcsUrl => Some(&mut app.ics.url), ui::Field::IcsName => Some(&mut app.ics.name), _ => None };
    }
    if app.pop != ui::Pop::Create { return None; }
    match app.focus {
        ui::Field::IcsUrl | ui::Field::IcsName => None,
        ui::Field::Title => Some(&mut app.form.title),
        ui::Field::Start => Some(&mut app.form.start),
        ui::Field::End => Some(&mut app.form.end),
        ui::Field::Attendees => Some(&mut app.form.attendees),
        ui::Field::Location => Some(&mut app.form.location),
        ui::Field::None => None,
    }
}

/// id of the registered global shortcut (1 or 2: a new one is registered beside the old one)
static HOTKEY_ID: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(1);

fn rebind_hotkey(hwnd: HWND, combo: &str) -> bool {
    let Some((m, vk)) = parse_hotkey(combo) else { return false };
    let active = HOTKEY_ID.load(std::sync::atomic::Ordering::SeqCst);
    let r = rebind_ids(active, &mut |id| unsafe { RegisterHotKey(Some(hwnd), id, m, vk).is_ok() }, &mut |id| unsafe { let _ = UnregisterHotKey(Some(hwnd), id); });
    if let Some(id) = r { HOTKEY_ID.store(id, std::sync::atomic::Ordering::SeqCst); }
    model::log(&format!("[ui] hotkey {combo} {}", if r.is_some() { "registered" } else { "FAILED (the previous one stays)" }));
    r.is_some()
}

/// The new combination is registered under the spare id while the old one still works; the
/// old one goes only once the new one is in. Returns the id now active, None when refused
/// (the old shortcut is untouched).
fn rebind_ids(active: i32, register: &mut dyn FnMut(i32) -> bool, unregister: &mut dyn FnMut(i32)) -> Option<i32> {
    let spare = if active == 1 { 2 } else { 1 };
    if !register(spare) { return None; }
    unregister(active);
    Some(spare)
}

fn paste_text(hwnd: HWND) -> Option<String> {
    use windows::Win32::System::DataExchange::*;
    use windows::Win32::System::Memory::*;
    unsafe {
        OpenClipboard(Some(hwnd)).ok()?;
        let h = GetClipboardData(13);
        let out = h.ok().and_then(|h| {
            let hg = windows::Win32::Foundation::HGLOBAL(h.0);
            // bounded by the block size: a clipboard text without its terminator is read to
            // its end, not past it
            let units = GlobalSize(hg) / 2;
            let p = GlobalLock(hg) as *const u16;
            if p.is_null() { return None; }
            let s = utf16z(std::slice::from_raw_parts(p, units.min(1 << 20)));
            let _ = GlobalUnlock(hg);
            Some(s)
        });
        let _ = CloseClipboard();
        out
    }
}

/// Scripted use of every screen in the real off-screen window: all days of two weeks, every
/// event sheet, every popover and menu, the five languages, both themes, the create form,
/// hover sweeps and scrolling, five times over, with private memory after each round.
/// Nothing is sent: the worker channel goes nowhere; settings are restored at the end.
fn run_selftest(win: &mut Win, app: &mut App, out: &str) {
    use chrono::Duration as D;
    model::NO_SAVE.store(true, std::sync::atomic::Ordering::SeqCst);
    let (tx, rx) = std::sync::mpsc::channel::<mcp::Cmd>();
    let mut renders = 0u64;
    let mut acts = 0u64;
    let mut empty_hit_frames = 0u64;
    let mut checks: Vec<(String, bool)> = vec![];
    let frame = |win: &mut Win, app: &mut App, n: usize, renders: &mut u64, empty: &mut u64| {
        for _ in 0..n {
            render(win, app);
            *renders += 1;
            if win.hits.is_empty() { *empty += 1; }
        }
    };
    show(win, app, false, true);
    let t0 = Instant::now();
    let today = app.now().date_naive();
    let mut mem_rounds = vec![];
    let rounds: usize = std::env::var("FCR_ST_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(10);
    let skip = std::env::var("FCR_ST_SKIP").unwrap_or_default();
    let on = |k: &str| !skip.split(',').any(|x| x == k);
    for round in 0..rounds {
        // days, sheets, hover sweep, scroll
        for k in if on("days") { -3..11 } else { 0..0 } {
            let d = today + D::days(k);
            handle(Act::SelectDay(d), app, win, &tx); acts += 1;
            frame(win, app, 2, &mut renders, &mut empty_hit_frames);
            let ids: Vec<usize> = app.vis.iter().copied().filter(|&i| layout::on_date(&app.cache.events[i], d)).collect();
            for i in ids {
                handle(Act::Open(app.ek(i)), app, win, &tx); acts += 1;
                frame(win, app, 3, &mut renders, &mut empty_hit_frames);
                handle(Act::CloseOverlay, app, win, &tx); acts += 1;
            }
            for yy in (0..760).step_by(24) { win.mouse = (180.0, yy as f32); frame(win, app, 1, &mut renders, &mut empty_hit_frames); }
            win.mouse = (-1.0, -1.0);
            for s in [0.0, 600.0, 1200.0, 300.0] { app.scroll_target = s; frame(win, app, 6, &mut renders, &mut empty_hit_frames); }
        }
        // views and search
        if on("views") { for a in [Act::ViewAgenda, Act::ViewDay, Act::WeekNext, Act::WeekPrev, Act::Today] { handle(a, app, win, &tx); acts += 1; frame(win, app, 2, &mut renders, &mut empty_hit_frames); } }
        let qs: &[&str] = if std::env::var("FCR_ST_ASCII").is_ok() { &["copilot", "a", "zzzz", ""] } else { &["copilot", "a", "🎄", "שלום", "zzzz", ""] };
        for q in qs.iter().copied().filter(|_| on("queries")) { app.query = q.into(); frame(win, app, 2, &mut renders, &mut empty_hit_frames); }
        // popovers, menus, every setting (restored below)
        if on("pops") { for a in [Act::FreeSlots, Act::SlotWeek, Act::WorkStart, Act::WorkEnd, Act::SlotDay, Act::CloseOverlay,
                  Act::Calendars, Act::ToggleCal(1), Act::ToggleCal(1), Act::ToggleDeclined, Act::ToggleDeclined, Act::CloseOverlay,
                  Act::Settings, Act::SetTheme(2), Act::SetTheme(1), Act::OpenMenu(1), Act::OpenMenu(2), Act::SetReminder(15), Act::SetReminder(0), Act::CaptureHotkey, Act::CloseOverlay,
                  Act::DatePicker, Act::MonthNext, Act::MonthNext, Act::MonthPrev, Act::PickDate(today), Act::DatePicker, Act::CloseOverlay,
                  Act::ToggleBackdrop, Act::ViewAgenda, Act::ViewDay, Act::SetTheme(2), Act::SetTheme(1), Act::ToggleBackdrop] {
            handle(a, app, win, &tx); acts += 1;
            app.pop_t0 = Instant::now() - std::time::Duration::from_millis(500);
            frame(win, app, 2, &mut renders, &mut empty_hit_frames);
        } }
        for li in if on("langs") { 0..5 } else { 0..0 } {
            handle(Act::SetLang(li), app, win, &tx); acts += 1;
            for v in [Act::ViewDay, Act::ViewAgenda, Act::Settings, Act::CloseOverlay, Act::ViewDay] { handle(v, app, win, &tx); frame(win, app, 2, &mut renders, &mut empty_hit_frames); }
        }
        handle(Act::SetLang(0), app, win, &tx);
        // create form: typing, durations, all day, invalid range, valid submit (goes nowhere)
        if on("create") {
        handle(Act::Add, app, win, &tx); acts += 1;
        app.form.title = "Test FlashCal natif é 🎄".into();
        app.form.attendees = "a@b.c; d@e.f".into();
        app.form.location = "Dublin".into();
        for a in [Act::Dur(60), Act::ToggleAllDay, Act::ToggleAllDay, Act::ToggleTeams, Act::ToggleTeams, Act::CreateDate, Act::MonthNext, Act::PickDate(today + D::days(1))] {
            handle(a, app, win, &tx); acts += 1; frame(win, app, 2, &mut renders, &mut empty_hit_frames);
        }
        app.form.start = "15:00".into(); app.form.end = "14:00".into();
        handle(Act::Create, app, win, &tx); acts += 1;
        if round == 0 { checks.push(("create: end before start is refused".into(), app.form.error.is_some() && !app.form.busy)); }
        app.form.end = "16:30".into();
        handle(Act::Create, app, win, &tx); acts += 1;
        if round == 0 { checks.push(("create: valid form is sent to the worker".into(), app.form.busy && app.form.error.is_none())); }
        frame(win, app, 3, &mut renders, &mut empty_hit_frames);
        app.form.busy = false;
        handle(Act::CloseOverlay, app, win, &tx);
        frame(win, app, 2, &mut renders, &mut empty_hit_frames);
        }
        // hide / show like the hotkey, and a full release
        hide_and_trim(win); show(win, app, false, true); frame(win, app, 2, &mut renders, &mut empty_hit_frames);
        if round == 2 { hide(win); win.release_gpu(); show(win, app, false, true); frame(win, app, 2, &mut renders, &mut empty_hit_frames); }
        // FCR_ST_LEAK_KB: leaks that much per round, to prove the drift check goes red on a leak
        if let Some(kb) = std::env::var("FCR_ST_LEAK_KB").ok().and_then(|v| v.parse::<usize>().ok()) { std::mem::forget(vec![1u8; kb * 1024]); }
        // the sheets sent link requests to this (absent) worker: drop them like a worker would
        let _ = rx.try_iter().count();
        mem_rounds.push((mem_mb().0 * 10.0).round() / 10.0);
    }
    // invariants
    checks.push(("every frame produced clickable areas".into(), empty_hit_frames == 0));
    let first = app.cache.events.iter().position(|e| !e.is_all_day);
    if let Some(i) = first { handle(Act::Open(app.ek(i)), app, win, &tx); frame(win, app, 2, &mut renders, &mut empty_hit_frames); checks.push(("detail sheet exposes its close button".into(), win.hits.iter().any(|(_, a)| matches!(a, Act::CloseOverlay)))); handle(Act::CloseOverlay, app, win, &tx); }
    // 2.0.3: the sheet of an event without a link asks the worker for its invitation link and
    // shows "looking for the link" until the answer; the answer puts the Join button there
    if let Some(i) = app.cache.events.iter().position(|e| e.join_url.is_none() && !e.id.is_empty() && !e.is_cancelled && !e.calendar_id.as_deref().unwrap_or("").starts_with(ics::ID_PREFIX)) {
        let _ = rx.try_iter().count();
        let had = app.has_workiq;
        app.has_workiq = true;
        handle(Act::Open(app.ek(i)), app, win, &tx);
        let id = app.cache.events[i].id.clone();
        let asked = rx.try_iter().any(|c| matches!(c, mcp::Cmd::FindLink(ref x) if *x == id));
        frame(win, app, 2, &mut renders, &mut empty_hit_frames);
        // the sheet's own buttons only (the banner may show Join for a live meeting)
        let key = app.ek(i);
        let no_join = !win.hits.iter().any(|(_, a)| matches!(a, Act::Join(k) if *k == key));
        checks.push(("sheet without a link asks the worker for the invitation link".into(), asked && app.link_pending.as_deref() == Some(id.as_str()) && no_join));
        let saved = app.cache.events[i].clone();
        links::apply_one(&mut app.cache.events[i], Some("https://teams.microsoft.com/meet/2941234567890?p=AbCdEf123XyZ"));
        app.link_pending = None;
        frame(win, app, 2, &mut renders, &mut empty_hit_frames);
        let join = win.hits.iter().any(|(_, a)| matches!(a, Act::Join(k) if *k == key));
        let chat = win.hits.iter().any(|(_, a)| matches!(a, Act::Chat(k) if *k == key));
        checks.push(("a link found in the invitation shows Join, and no Chat without a thread id".into(), join && !chat));
        app.cache.events[i] = saved;
        app.has_workiq = had;
        handle(Act::CloseOverlay, app, win, &tx);
    }
    checks.push(("hotkey parser: Ctrl+Alt+C".into(), parse_hotkey("Ctrl+Alt+C") == Some((MOD_NOREPEAT | MOD_CONTROL | MOD_ALT, 'C' as u32))));
    checks.push(("time parser: 9, 930, 09:30, 2359, 2400".into(), parse_hm("9") == Some(540) && parse_hm("930") == Some(570) && parse_hm("09:30") == Some(570) && parse_hm("2359") == Some(1439) && parse_hm("2400").is_none()));
    checks.push(("month arithmetic across years".into(), add_months(chrono::NaiveDate::from_ymd_opt(2026, 12, 16).unwrap(), 1) == chrono::NaiveDate::from_ymd_opt(2027, 1, 1).unwrap() && add_months(chrono::NaiveDate::from_ymd_opt(2027, 1, 5).unwrap(), -1) == chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()));
    // visible-state drift (Direct2D/WARP caches live with the device) must stay small; the real
    // proof that nothing leaks is the release below, after thousands of frames. The WARP and
    // DirectWrite caches warm up for 7 to 18 rounds depending on the run (measured: every run
    // plateaus at 60-72 MB, 40 rounds included, and the released memory stays at 9-15 MB whatever
    // is skipped), and one sample swings by +-4 MB, so the drift is the least-squares slope of the
    // second half of the run, not two end points
    let n = mem_rounds.len();
    let drift = {
        let from = n / 2;
        let ys = &mem_rounds[from.min(n)..];
        let m = ys.len() as f64;
        if m < 3.0 { 0.0 } else {
            let xm = (m - 1.0) / 2.0;
            let ym = ys.iter().sum::<f64>() / m;
            let (mut sxy, mut sxx) = (0.0, 0.0);
            for (i, y) in ys.iter().enumerate() { let dx = i as f64 - xm; sxy += dx * (y - ym); sxx += dx * dx; }
            sxy / sxx
        }
    };
    // an x64 build run on an ARM64 PC: the x64 emulator keeps its translated code (and WARP's
    // x64 JIT output) in private memory, so the native thresholds do not apply; the values are
    // recorded and the bench floor (clear-only) shows the emulator's own share
    let emu = emulated();
    let tag = if emu { " [x64 emulated on ARM64: recorded, not judged]" } else { "" };
    // The same build measured 0.12 to 0.64 MB per round over six 40-round runs (WARP cache warm-up
    // sometimes runs past the midpoint), so 0.4 was a coin toss. A real leak is caught by the
    // release check below (it keeps everything the process leaked): with FCR_ST_LEAK_KB=600 over
    // 40 rounds it reads 35.2 MB (red) and this slope 1.04 (red at the 1.0 bar).
    checks.push((format!("drift while visible, second half of the run < 1.0 MB per round ({:.2}, {n} rounds){tag}", drift), drift < 1.0 || emu));
    hide_and_trim(win);
    let t = Instant::now();
    let mut msg = MSG::default();
    while t.elapsed().as_millis() < 2000 { unsafe { while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() { let _ = TranslateMessage(&msg); DispatchMessageW(&msg); } } std::thread::sleep(std::time::Duration::from_millis(20)); }
    let after_hide = (mem_mb().0 * 10.0).round() / 10.0;
    win.release_gpu();
    let t = Instant::now();
    while t.elapsed().as_millis() < 3000 { unsafe { while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() { let _ = TranslateMessage(&msg); DispatchMessageW(&msg); } } std::thread::sleep(std::time::Duration::from_millis(20)); }
    let after_release = (mem_mb().0 * 10.0).round() / 10.0;
    checks.push((format!("memory returns after release (< 20 MB, nothing leaked){tag}"), after_release < 20.0 || emu));
    // Hidden but not yet released (WARP device and its caches still alive): the same build reads
    // 42 to 54 MB from run to run (17 Dec, four 40-round runs of the previous commit and this
    // one), against 70 to 80 MB visible. 45 sat on that noise; the leak verdict is the release.
    checks.push((format!("memory after hide (< 60 MB){tag}"), after_hide < 60.0 || emu));
    let before_toast = mem_mb().0;
    let toast_check = notify::check();
    model::log(&format!("[selftest] toast check: {toast_check:?}"));
    checks.push(("toast XML and notifier build (nothing shown)".into(), toast_check.is_ok()));
    let toast_cost = ((mem_mb().0 - before_toast) * 10.0).round() / 10.0;
    let ok = checks.iter().all(|c| c.1);
    let res = serde_json::json!({
        "ok": ok,
        "emulatedX64OnArm64": emu,
        "seconds": (t0.elapsed().as_secs_f64() * 10.0).round() / 10.0,
        "renders": renders,
        "actions": acts,
        "privateMB_afterEachRound": mem_rounds,
        "privateMB_afterHide": after_hide,
        "privateMB_afterRelease": after_release,
        "privateMB_costOfToastStack": toast_cost,
        "checks": checks.iter().map(|(k, v)| serde_json::json!({ "check": k, "pass": v })).collect::<Vec<_>>(),
    });
    let _ = std::fs::write(out, serde_json::to_vec_pretty(&res).unwrap());
    unsafe { let _ = DestroyWindow(win.hwnd); }
}

/// Give freed heap pages back to Windows (WARP and Direct2D free a lot when the device goes)
/// true for an x64 build running under the x64 emulator of an ARM64 PC
fn emulated() -> bool {
    if !cfg!(target_arch = "x86_64") { return false; }
    let (mut pm, mut nm) = (windows::Win32::System::SystemInformation::IMAGE_FILE_MACHINE::default(), windows::Win32::System::SystemInformation::IMAGE_FILE_MACHINE::default());
    unsafe { IsWow64Process2(GetCurrentProcess(), &mut pm, Some(&mut nm)).is_ok() && nm == windows::Win32::System::SystemInformation::IMAGE_FILE_MACHINE_ARM64 }
}

/// Compacts the process's default heap only: the other heaps belong to WARP, UI Automation or
/// the system and can be destroyed on another thread between enumeration and use
fn compact_heaps() {
    use windows::Win32::System::Memory::{GetProcessHeap, HeapCompact, HEAP_FLAGS};
    unsafe { if let Ok(h) = GetProcessHeap() { let _ = HeapCompact(h, HEAP_FLAGS(0)); } }
}

/// --takeover: FlashCal 2 replaces v1.3 on a PC where 1.3 stays installed (the public upgrade is
/// the zip over the 1.3 folder instead). --handback undoes it. --dry-run prints the plan only.
/// Never touches v1.3 files: only its Run value and its two shortcuts (saved first, put back
/// by --handback) and its running process.
fn switch(takeover: bool, dry: bool) {
    let own = model::own_dir();
    let hb = own.join("handback.json");
    let hb_dir = own.join("handback");
    let app_dir = own.join("app");
    let installed = app_dir.join("FlashCal.exe");
    let sandboxed = notify::sandbox().is_some();
    let appdata = std::env::var("APPDATA").map(std::path::PathBuf::from).unwrap_or_default();
    // (live shortcut, saved v1.3 original)
    let links = [
        (appdata.join("Microsoft\\Windows\\Start Menu\\Programs\\FlashCal.lnk"), hb_dir.join("FlashCal.lnk")),
        (appdata.join("Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\TaskBar\\FlashCal.lnk"), hb_dir.join("FlashCal-taskbar.lnk")),
    ];
    let own_l = own.to_string_lossy().to_lowercase();
    let points_to_us = |v: &str| v.to_lowercase().contains(&own_l);
    let v13_run = notify::run_value("FlashCal").filter(|v| !points_to_us(v));
    let mut plan: Vec<String> = vec![];
    if takeover {
        plan.push(format!("save v1.3 start-with-Windows entry ({}) to handback.json", if v13_run.is_some() { "present" } else if hb.exists() { "already saved" } else { "absent" }));
        for (l, bk) in &links { plan.push(format!("save {} shortcut ({})", l.file_name().unwrap().to_string_lossy(), if bk.exists() { "already saved" } else if l.exists() { "present" } else { "absent" })); }
        plan.push("stop FlashCal.exe (v1.3) and its workiq child".into());
        plan.push(format!("install this exe to {}", installed.display()));
        plan.push("settings: shortcut and reminders as in v1.3, start with Windows on".into());
        plan.push("start-with-Windows entry \"FlashCal\" -> FlashCal 2 (preview entry \"FlashCal Native\" removed)".into());
        plan.push("Start menu and pinned taskbar shortcuts -> FlashCal 2".into());
        plan.push("restart FlashCal 2 in the background".into());
    } else {
        plan.push("restore v1.3 start-with-Windows entry \"FlashCal\" from handback.json".into());
        plan.push("put back the v1.3 Start menu and pinned taskbar shortcuts".into());
        plan.push("settings: shortcut Ctrl+Alt+Shift+C, reminders off, start with Windows off".into());
        plan.push("stop FlashCal 2, start v1.3 in the background".into());
    }
    if dry { println!("{}", serde_json::to_string_pretty(&serde_json::json!({ "takeover": takeover, "plan": plan })).unwrap()); return; }
    // the running FlashCal 2 is asked to quit, then waited for (its exe must be unlocked before the
    // copy below), and stopped if it is still there after 5 s; only processes from our app folder
    let quit_own = || {
        unsafe { let c = wz(&tray_class()); if let Ok(h) = FindWindowW(PCWSTR(c.as_ptr()), PCWSTR::null()) { let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)); } }
        if sandboxed { std::thread::sleep(std::time::Duration::from_millis(300)); return; }
        let t = Instant::now();
        while !own_app_pids().is_empty() && t.elapsed().as_secs() < 5 { std::thread::sleep(std::time::Duration::from_millis(100)); }
        let left = own_app_pids();
        if !left.is_empty() { model::log(&format!("[switch] {} FlashCal 2 process(es) still running after 5 s: stopped", left.len())); kill_pids_and_workiq(&left); std::thread::sleep(std::time::Duration::from_millis(300)); }
    };
    let mut st = model::load_settings();
    // stops before any change, with a message and exit code 1
    let stop = |why: String| -> ! { model::log(&format!("[switch] {} stopped: {why}", if takeover { "takeover" } else { "handback" })); eprintln!("{} stopped: {why}", if takeover { "takeover" } else { "handback" }); std::process::exit(1) };
    if takeover {
        if let Err(e) = std::fs::create_dir_all(&app_dir).and_then(|_| std::fs::create_dir_all(&hb_dir)) { stop(format!("cannot create the app folder ({})", e.kind())); }
        // the recovery record first: a second takeover must not lose the v1.3 entry saved by
        // the first one; the v1.3 exe is kept too (a 1.3 without autostart is restarted as well)
        if v13_run.is_some() || !hb.exists() {
            let v13_exe = links.iter().find_map(|(l, _)| lnk_target(l)).filter(|t| !points_to_us(t));
            if let Err(e) = std::fs::write(&hb, serde_json::to_vec_pretty(&serde_json::json!({ "v13Run": v13_run, "v13Exe": v13_exe })).unwrap()) { stop(format!("cannot save handback.json ({})", e.kind())); }
        }
        if read_handback(std::fs::read(&hb).ok()).is_err() { stop("handback.json is not readable after writing it".into()); }
        for (l, bk) in &links {
            if l.exists() && !bk.exists() && !lnk_target(l).map(|t| points_to_us(&t)).unwrap_or(false) {
                if let Err(e) = std::fs::copy(l, bk) { stop(format!("cannot save the {} shortcut ({})", l.file_name().unwrap().to_string_lossy(), e.kind())); }
            }
        }
        quit_own();
        if let Ok(me) = std::env::current_exe() {
            if me != installed {
                let want = std::fs::metadata(&me).map(|m| m.len()).unwrap_or(0);
                match std::fs::copy(&me, &installed) {
                    Ok(n) if n == want && want > 0 => {}
                    r => {
                        // nothing else changes: v1.3 keeps running, the installed FlashCal 2 and its entries stay as they were
                        let why = match r { Err(e) => format!("{}", e.kind()), Ok(n) => format!("copied {n} of {want} bytes") };
                        if !sandboxed && installed.exists() { let _ = std::process::Command::new(&installed).arg("--background").spawn(); }
                        stop(format!("could not install the exe to {} ({why})", installed.display()));
                    }
                }
            }
        }
        // only now, with FlashCal 2 in place, does v1.3 stop
        if sandboxed { model::log("[switch] sandbox: v1.3 process left alone"); } else { kill_by_name("FlashCal.exe"); }
        let legacy: serde_json::Value = std::fs::read(model::legacy_dir().join("settings.json")).ok().and_then(|b| serde_json::from_slice(b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&b)).ok()).unwrap_or_default();
        let from13 = model::import_v13(&legacy);
        st.rust_hotkey = from13.rust_hotkey;
        st.reminder_lead_minutes = legacy.get("reminderLeadMinutes").and_then(|v| v.as_u64()).unwrap_or(10) as u32;
        st.auto_start = true;
        let _ = model::save_settings(&st);
        notify::set_run_value(notify::PREVIEW_RUN_VALUE, None);
        notify::set_run_value(notify::OWN_RUN_VALUE, Some(&format!("\"{}\" --background", installed.display())));
        for (l, _) in &links { if l.exists() { let ok = set_lnk(l, &installed); model::log(&format!("[switch] shortcut {} -> FlashCal 2: {}", l.file_name().unwrap().to_string_lossy(), if ok { "ok" } else { "failed" })); } }
        if !sandboxed { let _ = std::process::Command::new(&installed).arg("--background").spawn(); }
        model::log("[switch] takeover done");
    } else {
        // no valid recovery record: nothing is changed (no entry deleted, nothing stopped)
        let v13 = match read_handback(std::fs::read(&hb).ok()) { Ok(v) => v, Err(e) => stop(e) };
        let v13_exe: Option<String> = std::fs::read(&hb).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).and_then(|v| v.get("v13Exe").and_then(|x| x.as_str()).map(String::from));
        let mut failed: Vec<String> = vec![];
        st.rust_hotkey = "Ctrl+Alt+Shift+C".into();
        st.reminder_lead_minutes = 0;
        st.auto_start = false;
        let _ = model::save_settings(&st);
        quit_own();
        notify::set_run_value(notify::PREVIEW_RUN_VALUE, None);
        notify::set_run_value(notify::OWN_RUN_VALUE, v13.as_deref());
        for (l, bk) in &links {
            if bk.exists() {
                let ok = std::fs::copy(bk, l).is_ok();
                model::log(&format!("[switch] shortcut {} back to v1.3: {}", l.file_name().unwrap().to_string_lossy(), if ok { "ok" } else { "failed" }));
                if !ok { failed.push(format!("shortcut {}", l.file_name().unwrap().to_string_lossy())); }
            }
        }
        // v1.3 restarts from its autostart command, else from its saved exe
        let exe = v13.as_deref().map(|v| v.split('"').nth(1).map(|s| s.to_string()).unwrap_or(v.to_string())).or(v13_exe);
        if let (Some(exe), false) = (exe, sandboxed) {
            if std::process::Command::new(&exe).arg("--background").spawn().is_err() { failed.push("start of FlashCal 1.3".into()); }
        }
        if !failed.is_empty() {
            model::log(&format!("[switch] handback incomplete: {}", failed.join(", ")));
            eprintln!("handback incomplete: {}", failed.join(", "));
            std::process::exit(1);
        }
        model::log("[switch] handback done");
    }
}

/// handback.json -> the v1.3 start-with-Windows command (None: it had none)
fn read_handback(bytes: Option<Vec<u8>>) -> Result<Option<String>, String> {
    let b = bytes.ok_or("handback.json missing (no takeover to undo)")?;
    let saved: serde_json::Value = serde_json::from_slice(b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&b)).map_err(|_| "handback.json unreadable".to_string())?;
    match saved.get("v13Run") {
        Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::String(s)) if !s.trim().is_empty() => Ok(Some(s.clone())),
        _ => Err("handback.json has no valid v13Run entry".into()),
    }
}

/// target of a .lnk (IShellLinkW)
fn lnk_target(path: &std::path::Path) -> Option<String> {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;
    let _com = util::Com::sta();
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let pf: IPersistFile = windows::core::Interface::cast(&l).ok()?;
        let p = wz(&path.to_string_lossy());
        pf.Load(PCWSTR(p.as_ptr()), STGM_READ).ok()?;
        let mut buf = [0u16; 1024];
        l.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        Some(String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(0)]))
    }
}

/// point an existing .lnk at `exe` (working folder and icon too), keeping its name and place
fn set_lnk(path: &std::path::Path, exe: &std::path::Path) -> bool {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;
    let _com = util::Com::sta();
    unsafe {
        let Ok(l) = CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER) else { return false };
        let Ok(pf) = windows::core::Interface::cast::<IPersistFile>(&l) else { return false };
        let p = wz(&path.to_string_lossy());
        if pf.Load(PCWSTR(p.as_ptr()), STGM_READWRITE).is_err() { return false; }
        let e = wz(&exe.to_string_lossy());
        let d = wz(&exe.parent().map(|x| x.to_string_lossy().to_string()).unwrap_or_default());
        let _ = l.SetPath(PCWSTR(e.as_ptr()));
        let _ = l.SetWorkingDirectory(PCWSTR(d.as_ptr()));
        let _ = l.SetIconLocation(PCWSTR(e.as_ptr()), 0);
        pf.Save(PCWSTR(p.as_ptr()), true).is_ok()
    }
}

/// FlashCal 2 is also named FlashCal.exe: never kill a process running from our own folder
fn is_ours(pid: u32) -> bool {
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
        let _ = windows::Win32::Foundation::CloseHandle(h);
        if !ok { return false; }
        let p = String::from_utf16_lossy(&buf[..n as usize]).to_lowercase();
        p.starts_with(&model::own_dir().to_string_lossy().to_lowercase())
    }
}

fn kill_by_name(name: &str) {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return };
        let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut targets = vec![];
        let mut all = vec![];
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                let n = String::from_utf16_lossy(&pe.szExeFile[..pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(0)]);
                all.push((pe.th32ProcessID, pe.th32ParentProcessID, n.to_ascii_lowercase()));
                if n.eq_ignore_ascii_case(name) && pe.th32ProcessID != std::process::id() && !is_ours(pe.th32ProcessID) { targets.push(pe.th32ProcessID); }
                if Process32NextW(snap, &mut pe).is_err() { break; }
            }
        }
        let _ = windows::Win32::Foundation::CloseHandle(snap);
        // the v1.3 workiq child goes with it
        let kids: Vec<u32> = all.iter().filter(|(_, ppid, n)| targets.contains(ppid) && n == "workiq.exe").map(|x| x.0).collect();
        for pid in targets.iter().chain(kids.iter()) {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, *pid) { let _ = TerminateProcess(h, 0); let _ = windows::Win32::Foundation::CloseHandle(h); }
        }
    }
}

/// FlashCal 2 processes started from our own app folder, this one excluded
fn own_app_pids() -> Vec<u32> {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    let mut out = vec![];
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                let n = String::from_utf16_lossy(&pe.szExeFile[..pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(0)]);
                if n.eq_ignore_ascii_case("FlashCal.exe") && pe.th32ProcessID != std::process::id() && is_ours(pe.th32ProcessID) { out.push(pe.th32ProcessID); }
                if Process32NextW(snap, &mut pe).is_err() { break; }
            }
        }
        let _ = windows::Win32::Foundation::CloseHandle(snap);
    }
    out
}

/// stop these processes and their workiq children
fn kill_pids_and_workiq(pids: &[u32]) {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    unsafe {
        let mut kids = vec![];
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            if Process32FirstW(snap, &mut pe).is_ok() {
                loop {
                    let n = String::from_utf16_lossy(&pe.szExeFile[..pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(0)]);
                    if pids.contains(&pe.th32ParentProcessID) && n.eq_ignore_ascii_case("workiq.exe") { kids.push(pe.th32ProcessID); }
                    if Process32NextW(snap, &mut pe).is_err() { break; }
                }
            }
            let _ = windows::Win32::Foundation::CloseHandle(snap);
        }
        for pid in pids.iter().chain(kids.iter()) {
            if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, *pid) { let _ = TerminateProcess(h, 0); let _ = windows::Win32::Foundation::CloseHandle(h); }
        }
    }
}

/// Real worker, real workiq: sync, kill the workiq child behind its back, sync again.
/// The worker must restart the child by itself and deliver fresh data.
fn test_recovery(out: &str) {
    use std::sync::{Arc, Mutex};
    let st = model::load_settings();
    let (mut c, _) = model::load_cache();
    c.finalize();
    let inbox: Arc<Mutex<Vec<mcp::Msg>>> = Arc::new(Mutex::new(vec![]));
    let worker = mcp::spawn_worker(st, c, inbox.clone(), || {});
    let wait = |inbox: &Arc<Mutex<Vec<mcp::Msg>>>| -> (String, u128) {
        let t = Instant::now();
        loop {
            if let Some(m) = inbox.lock().unwrap().pop() {
                return match m { mcp::Msg::Synced(c, ms, _) => (format!("ok {} events", c.events.len()), ms), mcp::Msg::Failed(e) => (format!("failed: {e}"), 0), _ => ("other".into(), 0) };
            }
            if t.elapsed().as_secs() > 90 { return ("timeout".into(), 0); }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    };
    let _ = worker.send(mcp::Cmd::Sync(false));
    let first = wait(&inbox);
    let pid1 = mcp::LAST_CHILD_PID.load(std::sync::atomic::Ordering::SeqCst);
    unsafe {
        use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
        if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid1) { let _ = TerminateProcess(h, 1); let _ = windows::Win32::Foundation::CloseHandle(h); }
    }
    std::thread::sleep(std::time::Duration::from_millis(500));
    let _ = worker.send(mcp::Cmd::Sync(false));
    let second = wait(&inbox);
    let pid2 = mcp::LAST_CHILD_PID.load(std::sync::atomic::Ordering::SeqCst);
    let _ = worker.send(mcp::Cmd::Quit);
    let res = serde_json::json!({
        "firstSync": first.0, "firstMs": first.1, "killedPid": pid1,
        "afterKill": second.0, "afterKillMs": second.1, "newPid": pid2,
        "pass": first.0.starts_with("ok") && second.0.starts_with("ok") && pid1 != pid2,
    });
    let _ = std::fs::write(out, serde_json::to_vec_pretty(&res).unwrap());
}

/// --ics-dump <dir> <out.json> <start> <end>: the ICS port on test feeds, same JSON shape as
/// the v1.3 parity harness (scripts/ics_parity.py compares both)
fn ics_dump(a: &[String]) {
    let (dir, out) = (&a[0], &a[1]);
    let ts = |s: &str| chrono::DateTime::parse_from_rfc3339(s).map(|d| d.timestamp()).unwrap_or(0);
    let (start, end) = (ts(&a[2]), ts(&a[3]));
    let mut files: Vec<_> = std::fs::read_dir(dir).map(|r| r.filter_map(|e| e.ok()).map(|e| e.path()).collect()).unwrap_or_default();
    files.sort();
    let mut feeds = serde_json::Map::new();
    for f in files {
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        let t0 = Instant::now();
        let text = std::fs::read(&f).map(|b| String::from_utf8_lossy(&b).to_string()).unwrap_or_default();
        let v = match ics::parse(&text) {
            Ok(feed) => {
                let mut evs = ics::expand(&feed, "ics:test", "preset4", start, end);
                evs.sort_by(|x, y| (x.s, x.e, &x.id).cmp(&(y.s, y.e, &y.id)));
                serde_json::json!({ "name": ics::calendar_name(&feed), "ms": t0.elapsed().as_millis() as u64, "events": evs })
            }
            Err(e) => serde_json::json!({ "error": e, "ms": t0.elapsed().as_millis() as u64 }),
        };
        feeds.insert(name, v);
    }
    let urls: Vec<serde_json::Value> = std::fs::read_to_string(std::path::Path::new(dir).join("..").join("urls.txt")).unwrap_or_default().lines().map(|u| {
        let m = ics::extract_meeting_url(&[Some(u)]);
        serde_json::json!({ "input": u, "feed": ics::normalize_feed_url(u), "meeting": m, "web": ics::sanitize_https_url(u), "teams": m.as_deref().and_then(ics::teams_deep_link) })
    }).collect();
    let _ = std::fs::write(out, serde_json::to_vec_pretty(&serde_json::json!({ "feeds": feeds, "urls": urls })).unwrap());
}

/// --ics-probe <url> <out.json>: real download through WinHTTP, twice (the second one must be
/// answered from the ETag / Last-Modified cache when the server supports it). Nothing saved.
fn ics_probe(url: &str, out: &str) {
    let t0 = Instant::now();
    let mut h = net::WinHttp::new().expect("winhttp");
    let first = feeds::download(&mut h, url, None, None);
    let ms1 = t0.elapsed().as_millis();
    let (n, name, etag, lm, size) = match &first {
        Ok(feeds::Got::Fresh(t, e, l)) => {
            let f = ics::parse(t).ok();
            let (a, b) = feeds::window();
            (f.as_ref().map(|f| ics::expand(f, "ics:probe", "preset4", a, b).len()).unwrap_or(0), f.as_ref().and_then(ics::calendar_name), e.clone(), l.clone(), t.len())
        }
        _ => (0, None, None, None, 0),
    };
    let t1 = Instant::now();
    let second = if etag.is_some() || lm.is_some() { Some(feeds::download(&mut h, url, etag.as_deref(), lm.as_deref())) } else { None };
    let res = serde_json::json!({
        "host": ics::host_hint(&ics::normalize_feed_url(url).unwrap_or_default()), "ok": first.is_ok(), "error": first.as_ref().err(), "ms": ms1, "bytes": size,
        "eventsInWindow": n, "name": name, "etag": etag.is_some(), "lastModified": lm.is_some(),
        "secondRequest": second.map(|r| match r { Ok(feeds::Got::NotModified) => "304 not modified".to_string(), Ok(_) => "200 full".to_string(), Err(e) => e }), "secondMs": t1.elapsed().as_millis(),
    });
    let _ = std::fs::write(out, serde_json::to_vec_pretty(&res).unwrap());
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detached_window_stays_on_its_monitor_like_v13() {
        let work = (0, 0, 1920, 1040);
        assert_eq!(clamp_to_work((1200, 300), (460, 760), work), (1200, 280), "bottom edge pulled up into the work area");
        assert_eq!(clamp_to_work((-50, -40), (460, 760), work), (0, 0));
        assert_eq!(clamp_to_work((3000, 100), (460, 760), work), (1460, 100));
        // second monitor on the left, window larger than the work area: stays at its left/top
        assert_eq!(clamp_to_work((-1500, 10), (2000, 2000), (-1920, 0, 0, 1040)), (-1920, 0));
    }
}

#[cfg(test)]
mod place_tests {
    use super::flyout_pos;
    // 1920x1080 monitor, 48 px taskbar; flyout 690x1140 would not fit, use 460x700
    const WH: (i32, i32) = (460, 700);
    #[test]
    fn bottom_taskbar_click_centres_on_the_click_like_v13() {
        let work = (0, 0, 1920, 1032); let mon = (0, 0, 1920, 1080);
        assert_eq!(flyout_pos(Some((800, 1060)), work, mon, WH, 10), (800 - 230, 1032 - 700 - 10));
        // shortcut: corner
        assert_eq!(flyout_pos(None, work, mon, WH, 10), (1920 - 460 - 10, 1032 - 700 - 10));
        // click near the left edge: clamped inside the work area
        assert_eq!(flyout_pos(Some((30, 1060)), work, mon, WH, 10), (10, 322));
    }
    #[test]
    fn top_left_right_taskbars() {
        let mon = (0, 0, 1920, 1080);
        assert_eq!(flyout_pos(Some((900, 20)), (0, 48, 1920, 1080), mon, WH, 10), (900 - 230, 58));
        assert_eq!(flyout_pos(Some((20, 500)), (48, 0, 1920, 1080), mon, WH, 10), (58, 150));
        assert_eq!(flyout_pos(Some((1900, 500)), (0, 0, 1872, 1080), mon, WH, 10), (1872 - 460 - 10, 150));
    }
}

/// Persisted, so the shortcut keeps opening above the icon after a restart. Saved only when the
/// point moves by more than a few pixels (each click lands slightly differently).
fn remember_anchor(app: &mut App, a: (i32, i32)) {
    let moved = app.st.last_anchor.map(|(x, y)| (x - a.0).abs() > 24 || (y - a.1).abs() > 24).unwrap_or(true);
    if moved { app.st.last_anchor = Some(a); let _ = model::save_settings(&app.st); }
}

#[cfg(test)]
mod taskbar_live {
    #[test]
    #[ignore]
    fn finds_the_pinned_icon_on_this_pc() {
        let p = crate::taskbar::find(crate::notify::AUMID);
        eprintln!("pinned icon at {p:?}");
        assert!(p.is_some());
    }
}

#[cfg(test)]
mod fixes_204 {
    use super::*;

    fn ev(id: &str, start: &str) -> model::Event {
        let mut e = model::Event { id: id.into(), title: format!("T {id}"), start_utc: start.into(), end_utc: start.replace("T10", "T11"), ..Default::default() };
        e.finalize();
        e
    }
    fn app_with(ids: &[(&str, &str)]) -> App {
        let mut c = model::Cache::default();
        c.events = ids.iter().map(|(i, s)| ev(i, s)).collect();
        App::new(c, "test", model::Settings::default(), true)
    }

    #[test]
    fn bug21_a_sync_between_draw_and_click_never_hits_another_meeting() {
        let mut app = app_with(&[("A", "2026-12-16T10:00:00Z"), ("B", "2026-12-16T10:00:00Z")]);
        let mut win = Win::new(HWND::default(), 96, false);
        let (tx, rx) = std::sync::mpsc::channel::<mcp::Cmd>();
        // the RSVP button was drawn for A (index 0); then a sync reorders the cache
        let act = Act::Rsvp(app.ek(0), "accept");
        let mut c = app.cache.clone();
        c.events.reverse();
        app.set_cache(c);
        handle(act, &mut app, &mut win, &tx);
        match rx.try_recv() { Ok(mcp::Cmd::Rsvp(id, _)) => assert_eq!(id, "A", "the click goes to the meeting it was drawn for"), _ => panic!("no RSVP sent") }
        // the meeting left the cache: nothing is sent
        let act = Act::Rsvp(app.ek(0), "accept");
        app.set_cache(model::Cache::default());
        handle(act, &mut app, &mut win, &tx);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn bug24_unknown_layout_does_not_clamp_the_scroll_to_midnight() {
        assert_eq!(clamp_target(780.0, 0.0, 0.0), 780.0, "first frame: size not known yet");
        assert_eq!(clamp_target(780.0, 1464.0, 500.0), 780.0);
        assert_eq!(clamp_target(2000.0, 1464.0, 500.0), 964.0);
    }

    #[test]
    fn clipboard_text_is_read_inside_its_block() {
        assert_eq!(utf16z(&[0x41, 0x42, 0, 0x43]), "AB");
        assert_eq!(utf16z(&[0x41, 0x42]), "AB", "no terminator: read to the end of the block, not past it");
        assert_eq!(utf16z(&[]), "");
    }

    #[test]
    fn hotkey_rebind_keeps_the_old_shortcut_until_the_new_one_works() {
        let mut registered = vec![1];
        let r = rebind_ids(1, &mut |_id| false, &mut |id| registered.retain(|x| *x != id));
        assert_eq!(r, None);
        assert_eq!(registered, vec![1], "a refused combination never loses the working one");
        let mut registered = vec![1];
        let r = rebind_ids(1, &mut |_id| true, &mut |id| registered.retain(|x| *x != id));
        assert!(r.is_some());
    }

    #[test]
    fn auto_theme_follows_windows_whatever_its_spelling() {
        assert!(follows_system("system") && follows_system("auto") && !follows_system("dark") && !follows_system("light"));
    }

    #[test]
    fn a_launch_just_after_startup_is_not_a_bounce() {
        let w = Win::new(HWND::default(), 96, false);
        assert!(!show_is_bounce(&w, true), "never hidden by a click: the pinned-icon launch must open");
    }

    #[test]
    fn explorer_restart_and_dpi_change_reach_the_loop() {
        QUEUE.with(|q| q.borrow_mut().clear());
        let id = taskbar_created_msg();
        assert_ne!(id, 0);
        let _ = wndproc(HWND::default(), id, WPARAM(0), LPARAM(0));
        assert!(QUEUE.with(|q| !q.borrow().is_empty()), "TaskbarCreated queued (the tray icon is added again)");
        QUEUE.with(|q| q.borrow_mut().clear());
        let r = RECT { left: 10, top: 20, right: 700, bottom: 1160 };
        let _ = wndproc(HWND::default(), WM_DPICHANGED, WPARAM(144 | (144 << 16)), LPARAM(&r as *const RECT as isize));
        assert_eq!(DPI_RECT.with(|c| c.get()).map(|r| (r.left, r.top, r.right, r.bottom)), Some((10, 20, 700, 1160)), "the suggested rect is kept");
    }

    #[test]
    fn default_window_fits_1080p_at_150_percent() {
        // 1920x1080 at 150 %, 72 px taskbar: work area 1008 px high; default 460x760 DIP = 690x1140 px
        let (x, y, w, h) = place_rect(None, (0, 0, 1920, 1008), (0, 0, 1920, 1080), (690, 1140), 15);
        assert!(y >= 15 && y + h <= 1008 - 15 + 1, "inside the work area: y {y} h {h}");
        assert!(x >= 0 && x + w <= 1920);
    }

    #[test]
    fn handback_refuses_without_a_valid_recovery_record() {
        assert!(read_handback(None).is_err(), "missing");
        assert!(read_handback(Some(b"{ not json".to_vec())).is_err(), "corrupt");
        assert!(read_handback(Some(b"{}".to_vec())).is_err(), "no v13Run key");
        assert_eq!(read_handback(Some(br#"{"v13Run": null}"#.to_vec())), Ok(None));
        assert_eq!(read_handback(Some(br#"{"v13Run": "\"C:\\x\\FlashCal.exe\""}"#.to_vec())).unwrap().as_deref(), Some("\"C:\\x\\FlashCal.exe\""));
    }

    #[test]
    fn one_sync_at_a_time_after_startup() {
        assert!(next_syncs(Some(true), Some(false)).len() <= 1, "startup full sync and a queued request: one sync");
        assert_eq!(next_syncs(Some(true), Some(false)), vec![true]);
        assert_eq!(next_syncs(None, Some(true)), vec![true]);
        assert!(next_syncs(None, None).is_empty());
    }

    #[test]
    fn shortcut_helpers_leave_the_com_apartment_as_they_found_it() {
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
        let ok = std::thread::spawn(|| {
            let _ = lnk_target(std::path::Path::new("C:\\no\\such\\file.lnk"));
            // balanced: this thread can still choose its own apartment
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if hr.is_ok() { unsafe { CoUninitialize() }; }
            hr.is_ok()
        }).join().unwrap();
        assert!(ok, "lnk_target left an STA apartment open on the thread");
    }

    #[test]
    fn only_validated_links_reach_shellexecute() {
        for u in ["file:///C:/Windows/System32/calc.exe", "javascript:alert(1)", "https://user@evil.example/x", "msteams:@evil.example/x", "ms-settings:", "https://", "http://example.org/x", "msteams:/l/chat/19:a@thread.v2/conversations\" & calc"] {
            assert!(!safe_to_open(u), "{u}");
        }
        for u in ["https://teams.microsoft.com/l/meetup-join/19%3ameeting_x%40thread.v2/0", "msteams:/l/meetup-join/19%3ameeting_x%40thread.v2/0?context=%7b%7d", "msteams:/l/chat/19:meeting_x@thread.v2/conversations", "https://outlook.office.com/calendar/view/day", "https://aka.ms/EventJoin"] {
            assert!(safe_to_open(u), "{u}");
        }
    }
}
