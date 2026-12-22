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
/// a launch that waited for the first instance to start: open (never close) at the point
const WM_SHOWREQ_OPEN: u32 = WM_APP + 5;
/// window property of a first instance that finished starting (see launch_request)
const READY_PROP: PCWSTR = w!("FlashCalReady");
const ICO: &[u8] = include_bytes!("../assets/flashcal.ico");

enum Ev { ShowReq(Option<(i32, i32)>, bool), Move(f32, f32), Leave, Down(f32, f32), Up(f32, f32), Wheel(f32), Char(u16), Key(u32, u32), Deactivate, Tray(u32), Hotkey(i32), Timer(usize), Sync, Dpi(u32, Option<RECT>), Theme, Close, TaskbarCreated }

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

/// Modifiers held when the key message being handled was sent (GetKeyState follows the
/// message queue): Alt 1, Ctrl 2, Shift 4, Win 8, read here, not after the queue was drained
fn key_mods() -> u32 {
    let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
    (down(VK_MENU) as u32) | (down(VK_CONTROL) as u32) << 1 | (down(VK_SHIFT) as u32) << 2 | ((down(VK_LWIN) || down(VK_RWIN)) as u32) << 3
}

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
            WM_KEYDOWN => { push(Ev::Key(wp.0 as u32, key_mods())); LRESULT(0) }
            WM_SYSKEYDOWN if CAPTURING.with(|c| c.get()) => { push(Ev::Key(wp.0 as u32, key_mods())); LRESULT(0) }
            WM_ACTIVATE => { if (wp.0 & 0xFFFF) as u32 == WA_INACTIVE { push(Ev::Deactivate); } LRESULT(0) }
            WM_TRAY => { push(Ev::Tray((lp.0 & 0xFFFF) as u32)); LRESULT(0) }
            WM_HOTKEY => { push(Ev::Hotkey(wp.0 as i32)); LRESULT(0) }
            WM_TIMER => { push(Ev::Timer(wp.0)); LRESULT(0) }
            WM_SYNC => { push(Ev::Sync); LRESULT(0) }
            WM_SHOWREQ => { push(Ev::ShowReq(None, true)); LRESULT(0) }
            WM_SHOWREQ_AT => { push(Ev::ShowReq(Some((wp.0 as isize as i32, lp.0 as i32)), true)); LRESULT(0) }
            WM_SHOWREQ_OPEN => { push(Ev::ShowReq(Some((wp.0 as isize as i32, lp.0 as i32)), false)); LRESULT(0) }
            WM_DPICHANGED => {
                // the suggested rect is only valid during the message: each event carries its own
                let r = if lp.0 != 0 { Some(*(lp.0 as *const RECT)) } else { None };
                push(Ev::Dpi((wp.0 & 0xFFFF) as u32, r));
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

/// "Ctrl+Alt+Shift+C" -> (modifiers, virtual key), through the one strict chord parser
fn parse_hotkey(s: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let (m, vk, _) = model::parse_chord(s)?;
    Some((MOD_NOREPEAT | HOT_KEY_MODIFIERS(m), vk))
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
    // a fixture or a cache from before 2.0.5 has no known dates: a picture of a day (--at) is
    // drawn as if its calendars had been synced around that day
    if c.coverage.is_empty() {
        let d = o.at.as_deref().and_then(|a| NaiveDateTime::parse_from_str(a, "%Y-%m-%d %H:%M").ok()).map(|n| n.date()).unwrap_or_else(|| Local::now().date_naive());
        let ids: Vec<String> = c.calendars.iter().map(|x| x.id.clone()).chain(c.events.iter().filter_map(|e| e.calendar_id.clone())).collect();
        for id in ids { c.add_coverage(&id, d - chrono::Duration::days(7), d + chrono::Duration::days(35)); }
    }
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
    /// a swap chain size not applied yet (a failed resize is retried before each frame)
    resize_pending: Option<(u32, u32)>,
    /// the last layered frame's targets (None after an immediate frame: `hits` then)
    layered_hits: Option<LayeredHits>,
}

impl Win {
    fn new(hwnd: HWND, dpi: u32, want_gpu: bool) -> Win {
        Win { hwnd, dpi, gpu: None, want_gpu, anchor: None, layered: std::env::var("FCR_IMMEDIATE").is_err(), visible: false, hidden_at: Instant::now(), deact_hide: None, layout_sig: 0, fails: 0, hidden_wall: None, last_frame: Instant::now(),
            mouse: (-1.0, -1.0), hits: vec![], base_hits: vec![], content_hits: vec![], base_key: 0, content_key: 0, s0: 0.0, win_h: 0.0, top: 0.0, content_h: 0.0, view_h: 0.0,
            dirty: true, animating: false, immediate_last: false, resize_pending: None, layered_hits: None }
    }
    fn px(&self, v: f32) -> u32 { (v * self.dpi as f32 / 96.0).round() as u32 }
    /// Create device, swap chain and composition tree if released.
    fn ensure_gpu(&mut self, app: &App) { self.ensure_gpu_wh(app.w, app.h) }
    fn ensure_gpu_wh(&mut self, w: f32, h: f32) {
        if self.gpu.is_some() { return; }
        let g = Gfx::new(self.want_gpu).expect("gfx");
        let t = g.create_window_target(self.hwnd, self.px(w), self.px(h)).expect("swapchain");
        self.gpu = Some(Gpu { g, t });
        // a new swap chain has the size of now: an older pending resize is void
        self.resize_pending = None;
        self.base_key = 0;
        self.content_key = 0;
    }
    /// Give everything graphic back (device, swap chain, surfaces, caches). Next open rebuilds it.
    fn release_gpu(&mut self) {
        // the last frame's targets (event ids) go with the device; the next frame rebuilds them
        self.hits = vec![]; self.base_hits = vec![]; self.content_hits = vec![]; self.layered_hits = None;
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

/// WM_DPICHANGED: the suggested rect (l, t, r, b) cut to the work area and kept inside it;
/// returns the window rect (x, y, w, h) and the layout size in DIPs actually given
fn dpi_geometry((l, t, r, b): (i32, i32, i32, i32), dpi: u32, want: (f32, f32), work: (i32, i32, i32, i32)) -> ((i32, i32, i32, i32), (f32, f32)) {
    let k = dpi.max(1) as f32 / 96.0;
    let (rw, rh) = (r - l, b - t);
    let (w, h) = fit_size((rw, rh), work, 0);
    let (x, y) = clamp_to_work((l, t), (w, h), work);
    ((x, y, w, h), (layout_len(w, k, want.0), layout_len(h, k, want.1)))
}

/// Layout length (DIP) of `px` physical pixels at scale `k`: the window's real size, or the
/// setting when that is the same size rounded (no drift of a fraction at each change)
fn layout_len(px: i32, k: f32, want: f32) -> f32 { let v = px as f32 / k; if (v - want).abs() < 1.0 { want } else { v } }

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
    let mut drawn_ok = resize_step(&mut w.resize_pending, &mut |pw, ph| g.resize(t, pw, ph).is_ok());
    if !w.layered || app.overlay_active() {
        // one immediate pass (sheet, popover, toast are modal and short)
        let mut f = Frame::new(w.mouse);
        drawn_ok &= g.bind_swap(t, dpi).is_ok();
        g.begin();
        app.draw(g, &mut f);
        if g.end().is_err() { g.unbind(); drawn_ok = false; }
        unsafe { drawn_ok &= t.swap.Present(1, DXGI_PRESENT(0)).is_ok(); }
        drawn_ok &= hide_step(&mut w.immediate_last, &mut || g.hide_layers(t).is_ok());
        w.hits = f.hits;
        w.layered_hits = None;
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
        let cm = content_mouse(w.mouse, dpi, w.top, w.view_h, app.scroll - s0).unwrap_or((-1.0, -1.0));
        let ch_hover = if s0 == w.s0 { w.content_hits.iter().rposition(|(r, _)| r.has(cm.0, cm.1)) } else { None };
        let ck = app.content_key((ch_hover, (s0 * 4.0) as i64, (wh * 4.0) as i64, app.content_scroll_key()));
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
        let mut hits = w.base_hits.clone();
        hits.extend(layered_content_hits(&w.content_hits, dpi, w.top, w.view_h, app.scroll - w.s0, app.w));
        w.hits = hits;
        w.layered_hits = Some(LayeredHits { content: w.content_hits.clone(), base: w.base_hits.clone(), dpi, top: w.top, view_h: w.view_h, rel: app.scroll - w.s0, w: app.w });
    }
    let cpu = t0.elapsed().as_secs_f64() * 1000.0;
    w.gpu = Some(gp);
    w.animating = animating;
    w.dirty = false;
    // now the size of this layout is known: a target past its end is brought back next frame
    w.layout_sig = sig;
    if app.scroll_target > (w.content_h - w.view_h).max(0.0) + 0.5 && w.content_h > 0.0 { w.dirty = true; }
    settle_frame(w, drawn_ok);
    let hand = w.hits.iter().rev().find(|(r, _)| r.has(w.mouse.0, w.mouse.1)).map(|(_, a)| !matches!(a, Act::CloseOverlay | Act::Swallow)).unwrap_or(false);
    HAND.with(|h| h.set(hand));
    cpu
}
use windows::Win32::Graphics::Dxgi::DXGI_PRESENT;

/// A resize that failed leaves the swap chain at its old size: it stays pending, is tried again
/// before each frame, and every frame until it works counts as failed
fn resize_step(pending: &mut Option<(u32, u32)>, resize: &mut dyn FnMut(u32, u32) -> bool) -> bool {
    let Some((w, h)) = *pending else { return true };
    let ok = resize(w, h);
    if ok { *pending = None; }
    ok
}
/// The layers are hidden once before the first immediate frame; a failed hide fails the frame
/// and is tried again (the old layers would cover the new controls)
fn hide_step(immediate_last: &mut bool, hide: &mut dyn FnMut() -> bool) -> bool {
    if *immediate_last { return true; }
    *immediate_last = hide();
    *immediate_last
}

/// After a frame: a failed draw is not cached as a good frame (the keys go, the next frame
/// redraws, a device that keeps failing is rebuilt after 3 tries) and its hits are dropped, so a
/// click never lands on a button the screen does not show (2.0.5)
fn settle_frame(w: &mut Win, drawn_ok: bool) {
    if !drawn_ok {
        w.base_key = 0; w.content_key = 0;
        w.hits.clear(); w.base_hits.clear(); w.content_hits.clear(); w.layered_hits = None;
        w.fails += 1;
        if w.fails <= 3 { w.dirty = true; if w.fails == 3 { w.release_gpu(); } }
        model::log("[ui] frame not drawn (graphics error): retried");
    } else { w.fails = 0; }
}

fn show(w: &mut Win, app: &mut App, activate: bool, offscreen: bool) {
    let size0 = (app.w, app.h);
    let dpi = place(w.hwnd, app, offscreen, w.anchor.take());
    if dpi != w.dpi || size0 != (app.w, app.h) {
        w.dpi = dpi;
        if let Some(gp) = w.gpu.as_mut() { gp.g.unbind(); w.resize_pending = Some(((app.w * dpi as f32 / 96.0).round() as u32, (app.h * dpi as f32 / 96.0).round() as u32)); }
        w.base_key = 0; w.content_key = 0;
    }
    // offscreen runs (snapshots, benches, self-tests) keep their overrides. A real show: the
    // first one (a --background start may be days old) and a reopen after REOPEN_GRACE_S hidden
    // or a date change come back on today at the current hour; a quick click-away and back keeps
    // everything.
    let hidden = w.hidden_wall.take();
    if offscreen { app.initial_scroll(); }
    else if fresh_on_show(w.visible, hidden, Local::now()) { app.reopen_fresh(); }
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
                // the click point of this launch, before any wait
                let mut pt = POINT::default();
                let _ = GetCursorPos(&mut pt);
                // the first instance may still be starting (lock taken, window not made yet):
                // its window is waited for, so this launch is not dropped; a launch that waited
                // only opens the flyout (the first instance may show it already)
                let ready = |h: HWND| !GetPropW(h, READY_PROP).is_invalid();
                match launch_request(|| FindWindowW(PCWSTR(c.as_ptr()), PCWSTR::null()).ok(), ready, 60, std::time::Duration::from_millis(50)) {
                    Some((other, msg)) => {
                        if PostMessageW(Some(other), msg, WPARAM(pt.x as isize as usize), LPARAM(pt.y as isize)).is_err() { model::log("[ui] could not reach the running FlashCal"); }
                    }
                    None => model::log("[ui] another FlashCal (1.3?) holds the single-instance lock: not starting"),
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
        // a feed deleted just before the last exit is not shown, and the worker saves the file
        let (cache, reconciled) = model::startup_cache(cache, &st, !model::SETTINGS_READ_ONLY.load(std::sync::atomic::Ordering::SeqCst));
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
        // the settings hold a valid chord (model::sane): the one we register is the one shown
        let mut owned: Option<Owned> = None;
        if !offscreen { owned = rebind(None, &st.rust_hotkey, &mut |id| parse_hotkey(&st.rust_hotkey).map(|(m, vk)| RegisterHotKey(Some(hwnd), id, m, vk).is_ok()).unwrap_or(false), &mut |_| true); }
        let hk_ok = offscreen || owned.is_some();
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
        if reconciled { let _ = worker.send(mcp::Cmd::Settings(Box::new(app.st.clone()))); }
        // v1.3 scheduling: quick 8-day sync first, a 42-day one only when the last is stale
        let mut startup_sync = true;
        let mut queued: Option<bool> = None;
        request_sync(&mut app, &worker, mcp::Trigger::Startup, &mut queued);

        if !o.background { show(&mut win, &mut app, !offscreen, offscreen); }
        // started: a later launch toggles the flyout (one before this only opens it)
        if _instance.is_some() { let _ = SetPropW(hwnd, READY_PROP, Some(HANDLE(1 as *mut _))); }
        if !hk_ok { let m = app.tr.s.shortcut_conflict; app.toast(m); }
        model::log(&format!("[ui] first frame {:.0}ms after process start (data {:.0}ms, gfx {:.0}ms)", since_process_start_ms(), t_data, t_gfx));
        let mut down: Option<Option<Act>> = None;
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
                        } else { down = Some(win_hit(&win, p)); }
                    }
                    Ev::Up(x, y) => {
                        let k = win.dpi as f32 / 96.0;
                        let p = (x / k, y / k);
                        // the action pressed is the action done, and only if the release still
                        // lands on the same one: a redraw in between (a sync) cannot swap it
                        if let Some(pressed) = down.take() {
                            if let Some(a) = released(pressed, win_hit(&win, p)) { handle(a, &mut app, &mut win, &worker); }
                            if let Some(t) = app.want_sync.take() { request_sync(&mut app, &worker, t, &mut queued); }
                        }
                    }
                    Ev::Wheel(d) => {
                        if app.pop == ui::Pop::Ics { ics_wheel(&mut app, d); }
                        else if app.detail.is_none() && !app.slots_open { app.scroll_target -= d / 120.0 * 100.0; }
                    }
                    Ev::Char(c) => {
                        if app.capturing_hotkey { }
                        else if let (cap, Some(fs)) = (field_cap(app.focus), field_mut(&mut app)) { if c >= 32 { if let Some(ch) = char::from_u32(c as u32) { if fs.chars().count() < cap { fs.push(ch); } } } }
                        else if app.search_focus && c >= 32 { if let Some(ch) = char::from_u32(c as u32) { app.query.push(ch); app.scroll = 0.0; app.scroll_target = 0.0; } }
                    }
                    Ev::Key(vk, mods) => {
                        let ctrl = mods & 2 != 0;
                        if app.capturing_hotkey {
                            if vk == VK_ESCAPE.0 as u32 { app.capturing_hotkey = false; continue; }
                            if let Some(combo) = capture_chord(vk, mods) {
                                match rebind_hotkey(hwnd, &mut owned, &combo) {
                                    true => {
                                        app.st.rust_hotkey = combo.clone();
                                        if let Err(e) = model::save_settings(&app.st) { model::log(&format!("[ui] shortcut not saved: {:?}", e.kind())); }
                                        app.toast(&i18n::Tr::fill(app.tr.s.shortcut_saved, &combo));
                                    }
                                    false => { let m = app.tr.s.shortcut_conflict; app.toast(m); }
                                }
                                app.capturing_hotkey = false;
                            }
                            continue;
                        }
                        if app.pop == ui::Pop::Ics && app.focus != ui::Field::None {
                            match VIRTUAL_KEY(vk as u16) {
                                VK_BACK => { if let Some(fs) = field_mut(&mut app) { fs.pop(); } continue; }
                                VK_TAB => { ics_tab(&mut app); continue; }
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
                                else if back_to_create_form(&mut app) {}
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
                    Ev::Deactivate => { down = None; if !offscreen && !app.pinned && win.visible && app.pop != ui::Pop::Create && app.pop != ui::Pop::Ics { app.detail = None; app.slots_open = false; app.pop = ui::Pop::None; app.menu = 0; app.search_focus = false; app.capturing_hotkey = false; hide_and_trim(&mut win); win.deact_hide = Some(Instant::now()); } }
                    Ev::Tray(m) => {
                        if m == WM_LBUTTONUP {
                            // the bounce guard of a click-away hide only, as for a pinned launch: a
                            // first click right after start or a shortcut hide is not ignored
                            if win.visible { hide_and_trim(&mut win); } else if !show_is_bounce(&win, true) {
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
                    Ev::ShowReq(at, toggle) => {
                        // v1.3 ToggleFlyout: a second click on the pinned icon closes it. Clicking the
                        // taskbar first deactivates (and hides) the flyout, then the new launch
                        // arrives: ignore it when it lands right after that hide (no bounce).
                        match show_req_action(win.visible, app.pinned, toggle, show_is_bounce(&win, at.is_some())) {
                            ReqDo::Hide => hide_and_trim(&mut win),
                            ReqDo::Nothing => {}
                            ReqDo::Show => {
                                if let Some(a) = at { remember_anchor(&mut app, a); }
                                win.anchor = at.or(app.st.last_anchor);
                                show(&mut win, &mut app, true, false);
                                taskbar::refresh_async();
                            }
                        }
                    }
                    // the shortcut opens above the pinned icon (read from the
                    // taskbar), else where an icon last opened it, else in the corner
                    Ev::Hotkey(id) if !hotkey_is_ours(owned.as_ref(), id) => {}
                    Ev::Hotkey(_) => {
                        if win.visible { hide_and_trim(&mut win); }
                        else {
                            win.anchor = taskbar::cached().or(app.st.last_anchor);
                            show(&mut win, &mut app, true, false);
                            taskbar::refresh_async();
                        }
                    }
                    Ev::Timer(id) => {
                        if id == 4 && quit_at.map(|q| Instant::now() > q).unwrap_or(false) { break 'outer; }
                        // a lost wake: the answers waiting in the inbox are read anyway
                        if id == 4 && !inbox.lock().unwrap().is_empty() { push(Ev::Sync); }
                        if id == 4 && app.busy_watchdog(Instant::now()) { let m = app.tr.x.workiq_failed; app.toast(m); }
                        if id == 4 && !tray_ok { nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP; tray_ok = Shell_NotifyIconW(NIM_ADD, &nid).as_bool(); if tray_ok { model::log("[ui] tray icon added"); } }
                        if id == 4 && !win.visible && win.gpu.is_some() && win.hidden_at.elapsed().as_secs() >= RELEASE_AFTER_S { win.release_gpu(); model::log("[ui] hidden 60 s: graphics released"); }
                        if id == 2 { request_sync(&mut app, &worker, mcp::Trigger::Timer, &mut queued); }
                        if id == 1 { set_tip(&mut nid, &app, &mut tip_now, !offscreen); }
                        if id == 6 { check_reminders(&app, &mut notified, hwnd, &mut nid); }
                        if id == 3 { if !app.search_focus { let _ = KillTimer(Some(hwnd), 3); } }
                    }
                    Ev::Sync => {
                        let msgs: Vec<mcp::Msg> = std::mem::take(&mut *inbox.lock().unwrap());
                        // the tooltip follows every answer, a failed sync included
                        let any = !msgs.is_empty();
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
                                mcp::Msg::IcsAdded(r, session) => {
                                    if on_ics_added(&mut app, r, session, &worker) { set_tip(&mut nid, &app, &mut tip_now, !offscreen); }
                                }
                                mcp::Msg::Update(r) => {
                                    app.update_busy = false;
                                    match &r { Ok(u) if u.newer => { let m = i18n::Tr::fill(app.tr.s.update_available, &u.latest); app.toast(&m); } Ok(_) => { let m = app.tr.s.up_to_date; app.toast(m); } Err(_) => { let m = app.tr.s.update_check_failed; app.toast(m); } }
                                    app.update = Some(r);
                                }
                                mcp::Msg::Failed(e) if e == "no-source" => {
                                    app.syncing = false;
                                    app.sync_failed = true;
                                    // a code, shown in the language of the moment (error_bar_text)
                                    app.cache.last_error = Some("no-source".into());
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
                                mcp::Msg::Created(r, session) => {
                                    if on_created(&mut app, r, session) { request_sync(&mut app, &worker, mcp::Trigger::Manual, &mut queued); }
                                }
                                mcp::Msg::Links(found, asked) => {
                                    if !found.is_empty() {
                                        for (id, l) in &found { for e in app.cache.events.iter_mut().filter(|e| &e.id == id) { links::apply_one(e, l.as_deref()); } }
                                        app.refresh_visible();
                                    }
                                    if asked.is_some() && app.link_pending == asked { app.link_pending = None; }
                                }
                                mcp::Msg::RsvpDone(id, verb, r) => on_rsvp_done(&mut app, &worker, &mut queued, &id, &verb, r),
                            }
                        }
                        if any { set_tip(&mut nid, &app, &mut tip_now, !offscreen); }
                    }
                    Ev::Dpi(d, rect) => {
                        win.dpi = d;
                        let k = d as f32 / 96.0;
                        // Windows' suggestion, cut to the work area of the monitor it lands on; the
                        // layout and the swap chain follow the size actually given
                        if let Some(r) = rect {
                            let mon = MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST);
                            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
                            let _ = GetMonitorInfoW(mon, &mut mi);
                            let wk = mi.rcWork;
                            let want = (app.st.window_width.unwrap_or(460) as f32, app.st.window_height.unwrap_or(760) as f32);
                            let ((x, y, w, h), (lw, lh)) = dpi_geometry((r.left, r.top, r.right, r.bottom), d, want, (wk.left, wk.top, wk.right, wk.bottom));
                            let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
                            app.w = lw; app.h = lh;
                            if app.pinned { app.st.detached_left = Some(x); app.st.detached_top = Some(y); settings_changed(&mut app, &worker); }
                        }
                        let mut cr = RECT::default();
                        let (pw, ph) = if GetClientRect(hwnd, &mut cr).is_ok() && cr.right > 0 && cr.bottom > 0 {
                            // the layout follows the client area the window really got
                            app.w = layout_len(cr.right, k, app.w); app.h = layout_len(cr.bottom, k, app.h);
                            (cr.right as u32, cr.bottom as u32)
                        } else { ((app.w * k).round() as u32, (app.h * k).round() as u32) };
                        if let Some(gp) = win.gpu.as_mut() { gp.g.unbind(); win.resize_pending = Some((pw, ph)); }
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
        // the shortcut is released explicitly (window teardown would too, but a failure is logged)
        if let Some(o) = owned.take() { release_all(&o, &mut |id| UnregisterHotKey(Some(hwnd), id).is_ok()); }
        if !offscreen { let _ = Shell_NotifyIconW(NIM_DELETE, &nid); }
        // the worker gets the last settings (sent at each change, in order) and saves; a sync in
        // flight is not waited for beyond 1 s: the next start brings the cache in line
        let (atx, arx) = std::sync::mpsc::channel();
        let _ = worker.send(mcp::Cmd::Quit(Some(atx)));
        if arx.recv_timeout(std::time::Duration::from_secs(1)).is_err() { model::log("[ui] exit without the sync thread's ack (busy): next start reconciles"); }
        if !nid.hIcon.is_invalid() { let _ = DestroyIcon(nid.hIcon); }
        let (pm, _) = mem_mb();
        model::log(&format!("[ui] exit, private {:.1} MB", pm));
        let _ = RemovePropW(hwnd, READY_PROP);
        let _ = DestroyWindow(hwnd);
    }
}

/// `f` until it gives something, at most `tries` times with a pause in between
fn find_retry<T>(mut f: impl FnMut() -> Option<T>, tries: u32, pause: std::time::Duration) -> Option<T> {
    for k in 0..tries.max(1) {
        if let Some(x) = f() { return Some(x); }
        if k + 1 < tries { std::thread::sleep(pause); }
    }
    None
}

/// Does a show start a fresh visit (today, the current hour, no search)? The first show and a
/// reopen after a real absence do; a flyout shown again while visible (a launch moving it, a
/// pinned one) keeps everything
fn fresh_on_show(was_visible: bool, hidden: Option<chrono::DateTime<Local>>, now: chrono::DateTime<Local>) -> bool {
    !was_visible && (hidden.is_none() || ui::reopen_is_fresh(hidden, now))
}

/// The window of the first instance and the request a second launch sends it: a toggle (a
/// second click closes the flyout) only when the first instance was ready when this launch
/// first looked; else it was still starting and may show its flyout now, so the request only
/// opens. Ready = its window says so (READY_PROP, set once started), never how many looks the
/// window took. A first instance that never says ready still gets the open request.
fn launch_request<T: Copy>(mut find: impl FnMut() -> Option<T>, mut ready: impl FnMut(T) -> bool, tries: u32, pause: std::time::Duration) -> Option<(T, u32)> {
    let mut first = true;
    let mut found_first = false;
    let w = find_retry(|| { let r = find(); found_first = first && r.is_some(); first = false; r }, tries, pause)?;
    let ready_now = found_first && ready(w);
    if !ready_now { let _ = find_retry(|| ready(w).then_some(()), tries, pause); }
    Some((w, if ready_now { WM_SHOWREQ_AT } else { WM_SHOWREQ_OPEN }))
}

/// What a show request does. `toggle`: a launch or tray click on a running flyout (a second
/// click closes it). A launch that had to wait for the first instance to start only opens:
/// the first instance may already show its flyout, and must not hide it, only move it to the
/// launch point.
#[derive(Debug, PartialEq)]
enum ReqDo { Hide, Show, Nothing }
fn show_req_action(visible: bool, pinned: bool, toggle: bool, bounce: bool) -> ReqDo {
    // open only, on a visible flyout: shown again at this launch's point (moved, never hidden)
    if visible && !pinned { if toggle { ReqDo::Hide } else { ReqDo::Show } } else if bounce { ReqDo::Nothing } else { ReqDo::Show }
}

/// The action under a point of the window: a layered frame maps the point into its content
/// like the hover does; an immediate frame tests its hits
fn win_hit(w: &Win, p: (f32, f32)) -> Option<Act> { match &w.layered_hits { Some(l) => layered_hit(l, p), None => hit_at(&w.hits, p) } }

/// The action under a point (the topmost hit)
fn hit_at(hits: &[(ui::R, Act)], p: (f32, f32)) -> Option<Act> { hits.iter().rev().find(|(r, _)| r.has(p.0, p.1)).map(|(_, a)| a.clone()) }
/// The action to run on release: the one pressed, if the release lands on the same one
fn released(pressed: Option<Act>, now: Option<Act>) -> Option<Act> { match (pressed, now) { (Some(a), Some(b)) if a == b => Some(a), _ => None } }

/// Tray tooltip, refreshed every 30 s and after each sync (v1.3 TrayTooltipFormatter)
unsafe fn set_tip(nid: &mut NOTIFYICONDATAW, app: &App, cur: &mut String, live: bool) {
    let t = tip::format(&app.cache.events, &layout::enabled_ids(&app.st, &app.cache.calendars), chrono::Utc::now().timestamp(), &Local, &app.tr.lang);
    let t = tip::with_trust(t, &app.tr.lang, (!app.tip_trusted()).then_some(app.tr.x.sync_incomplete));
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
    // a sync thread that stopped can never answer: nothing waits for it (2.0.5)
    if worker.send(mcp::Cmd::Sync(full)).is_ok() { app.syncing = true; app.sent(0); }
    else { app.syncing = false; app.sync_failed = true; app.cache.last_error = Some("workiq:stopped".into()); model::log("[ui] sync thread gone: sync not started"); }
}
/// Starts the sync the trigger calls for; while one runs, a full request waits its turn
fn request_sync(app: &mut App, worker: &std::sync::mpsc::Sender<mcp::Cmd>, t: mcp::Trigger, queued: &mut Option<bool>) {
    let Some(full) = mcp::plan(t, &sync_state(app), chrono::Utc::now().timestamp()) else { return };
    // a sync that started before an answer was sent may not show it: one more waits its turn
    if app.syncing { if full || t == mcp::Trigger::CalendarsChanged || t == mcp::Trigger::Rsvp { *queued = Some(queued.unwrap_or(false) || full); } return; }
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
        Act::ToggleCal(id) => {
            if app.cache.calendars.iter().any(|c| c.id == id) {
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
        Act::IcsCycle(fid) => {
            if let Some(fd) = app.st.ics_feeds.iter_mut().find(|f| f.id == fid) {
                let k = ics::COLORS.iter().position(|c| *c == fd.color_preset).map(|k| k + 1).unwrap_or(0) % ics::COLORS.len();
                fd.color_preset = ics::COLORS[k].into();
                let (id, col) = (fd.id.clone(), fd.color_preset.clone());
                for c in app.cache.calendars.iter_mut().filter(|c| c.id == id) { c.color_token = Some(col.clone()); }
                for e in app.cache.events.iter_mut().filter(|e| e.calendar_id.as_deref() == Some(id.as_str())) { e.color_preset = Some(col.clone()); }
                settings_changed(app, worker);
            }
        }
        Act::IcsDelete(fid) => {
            if let Some(i) = app.st.ics_feeds.iter().position(|f| f.id == fid) {
                let mut next = app.st.clone();
                let fd = next.ics_feeds.remove(i);
                next.enabled_calendar_ids.retain(|x| *x != fd.id);
                // saved first: a feed the file still has would come back at the next start, so
                // nothing is removed when the save fails
                if let Err(e) = model::save_settings(&next) { model::log(&format!("[ui] feed not removed, settings not saved: {:?}", e.kind())); let m = app.tr.x.save_failed; app.toast(m); return; }
                app.st = next;
                app.cache.calendars.retain(|c| c.id != fd.id);
                app.cache.events.retain(|e| e.calendar_id.as_deref() != Some(fd.id.as_str()));
                app.cache.feed_errors.remove(&fd.id);
                app.cache.coverage.remove(&fd.id);
                // the worker drops them from its cache, saves it and removes the stored copy
                // when it gets the settings (one writer of the ICS folder)
                settings_changed(app, worker);
                app.ics.hosts.retain(|(id, _)| *id != fd.id);
                let m = app.tr.s.ics_removed; app.toast(m);
            }
        }
        Act::IcsSubmit => {
            if app.ics.busy || app.ics.url.trim().is_empty() { return; }
            if ics::normalize_feed_url(&app.ics.url).is_none() { app.ics.error = Some(app.tr.x.ics_bad_url.into()); return; }
            app.ics.error = None;
            app.ics.busy = worker.send(mcp::Cmd::AddIcs(app.ics.url.trim().to_string(), app.ics.name.trim().to_string(), app.ics.color.clone(), app.ics.session)).is_ok();
            if app.ics.busy { app.sent(2); } else { app.ics.error = Some(app.ics_error_text("net")); }
        }
        Act::CheckUpdate => {
            if !app.update_busy {
                app.update_busy = worker.send(mcp::Cmd::CheckUpdate).is_ok();
                if app.update_busy { app.sent(3); } else { let m = app.tr.s.update_check_failed; app.toast(m); }
            }
        }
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
        Act::Quit => { app.quit = true; }
        Act::Focus(fl) => { app.focus = fl; app.search_focus = false; app.ics_reveal_focus(); }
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
                let id = e.id.clone();
                app.link_pending = worker.send(mcp::Cmd::FindLink(id.clone())).is_ok().then_some(id);
            }
        }
        Act::Join(k) => {
            let Some(i) = app.find_exact(&k) else { return };
            let ok = links::join_target(&app.cache.events[i]).map(|u| open_url(&u)).unwrap_or(false);
            if !ok { let m = app.tr.x.open_failed; app.toast(m); }
            else if !app.pinned { app.detail = None; hide(win); }
        }
        Act::CloseOverlay => {
            if app.menu != 0 { app.menu = 0; }
            else if back_to_create_form(app) {}
            else { app.detail = None; app.slots_open = false; app.pop = ui::Pop::None; app.focus = ui::Field::None; app.capturing_hotkey = false; }
        }
        Act::Chat(k) => {
            let Some(i) = app.find_exact(&k) else { return };
            let ok = app.cache.events[i].join_url.as_deref().and_then(ics::teams_chat_link).map(|u| open_url(&u)).unwrap_or(false);
            if !ok { let m = app.tr.x.open_failed; app.toast(m); }
            else if !app.pinned { app.detail = None; hide(win); }
        }
        Act::CopyLink(k) => {
            let Some(i) = app.find(&k) else { return };
            // the link the Join button would open (checked), never a raw cached one
            if let Some(u) = links::join_target(&app.cache.events[i]) { let m = if copy_text(win.hwnd, &u) { app.tr.link_copied } else { app.tr.x.copy_failed }; app.toast(m); }
        }
        Act::OpenWeb(k) => {
            let Some(i) = app.find(&k) else { return };
            if let Some(u) = app.cache.events[i].web_link.clone() { if !open_url(&u) { let m = app.tr.x.open_failed; app.toast(m); } }
        }
        Act::Rsvp(k, verb) => {
            let Some(i) = app.find_exact(&k).filter(|&i| ui::can_rsvp(&app.cache.events[i])) else { return };
            let id = app.cache.events[i].id.clone();
            if worker.send(mcp::Cmd::Rsvp(id, verb.to_string())).is_err() { let m = app.tr.x.workiq_failed; app.toast(m); }
        }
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
    app.form_seq += 1;
    app.ics = ui::IcsForm { url: String::new(), name: String::new(), color: color.into(), busy: false, error: None, hosts, scroll: 0.0, session: app.form_seq };
    toggle_pop(app, ui::Pop::Ics);
    app.pop = ui::Pop::Ics;
    app.focus = ui::Field::IcsUrl;
    app.ics_reveal_focus();
}

/// Tab in the feeds sheet: the URL and the name take turns
fn ics_tab(app: &mut App) {
    app.focus = if app.focus == ui::Field::IcsUrl { ui::Field::IcsName } else { ui::Field::IcsUrl };
    app.ics_reveal_focus();
}

/// Escape or a click outside the Create form's own date picker goes back to the form
fn back_to_create_form(app: &mut App) -> bool {
    if !app.month_for_create || app.pop != ui::Pop::Month { return false; }
    app.month_for_create = false;
    app.pop = ui::Pop::Create;
    true
}

/// The answer to a create request: the event joins the calendar whatever happened to the form
/// since; the form (busy, error, closing) is touched only when it is still the one that asked.
/// Returns true when an event was created.
fn on_created(app: &mut App, r: Result<Box<model::Event>, String>, session: u64) -> bool {
    // the form's own date picker is part of the form
    let current = app.form.session == session && (app.pop == ui::Pop::Create || (app.pop == ui::Pop::Month && app.month_for_create));
    // answered: its picker, even hidden by a lost focus, never brings the form back
    if app.form.session == session { app.form.busy = false; app.month_for_create = false; }
    match r {
        Ok(ev) => {
            app.cache.events.push(*ev);
            app.cache.finalize();
            app.refresh_visible();
            if current { app.pop = ui::Pop::None; app.month_for_create = false; app.focus = ui::Field::None; }
            let m = app.tr.s.created_ok; app.toast(m);
            true
        }
        Err(_) => {
            if current { app.pop = ui::Pop::Create; app.month_for_create = false; app.form.error = Some(app.tr.x.workiq_failed.into()); } else { let m = app.tr.x.workiq_failed; app.toast(m); }
            false
        }
    }
}

/// The answer to an RSVP: the meeting shows the answer at once, and one fast sync brings what
/// Outlook changed with it (queued behind a sync that is running)
fn on_rsvp_done(app: &mut App, worker: &std::sync::mpsc::Sender<mcp::Cmd>, queued: &mut Option<bool>, id: &str, verb: &str, r: Result<(), String>) {
    if r.is_ok() {
        if let Some(e) = app.cache.events.iter_mut().find(|e| e.id == id) {
            e.response_status = Some(match verb { "accept" => "accepted", "decline" => "declined", _ => "tentativelyAccepted" }.into());
        }
        app.refresh_visible();
        let msg = app.tr.rsvp_sent; app.toast(msg);
        request_sync(app, worker, mcp::Trigger::Rsvp, queued);
    } else { let m = app.tr.x.workiq_failed; app.toast(m); }
}

/// The answer to an add-feed request: a validated feed joins the settings and the cache in any
/// case; the form fields are reset only when the form is still the one that asked
fn on_ics_added(app: &mut App, r: Result<Box<mcp::IcsAdded>, String>, session: u64, worker: &std::sync::mpsc::Sender<mcp::Cmd>) -> bool {
    let current = app.ics.session == session;
    if current { app.ics.busy = false; }
    match r {
        Ok(b) => {
            let n = b.1.len();
            ics_added(app, *b);
            if current {
                app.ics.url.clear();
                app.ics.name.clear();
                app.ics.error = None;
                let used: Vec<String> = app.st.ics_feeds.iter().map(|f| f.color_preset.clone()).collect();
                app.ics.color = ics::COLORS.iter().find(|c| !used.iter().any(|u| u == *c)).copied().unwrap_or("preset4").into();
            }
            let saved = settings_changed(app, worker);
            let m = if !saved { app.tr.x.save_failed.to_string() } else if n > 0 { i18n::Tr::fill(app.tr.s.ics_added, n) } else { app.tr.s.ics_added_zero.to_string() };
            app.toast(&m);
            true
        }
        Err(code) => { if current { app.ics.error = Some(app.ics_error_text(&code)); app.ics_reveal_focus(); } false }
    }
}

/// a validated feed joins the settings (enabled), the calendar list and the cache
fn ics_added(app: &mut App, (cfg, evs, cal, days): mcp::IcsAdded) {
    if app.st.enabled_calendar_ids.is_empty() {
        // an empty list means "default calendar only": keep it and add the feed
        app.st.enabled_calendar_ids = layout::enabled_ids(&app.st, &app.cache.calendars).into_iter().filter(|x| x != "default").collect();
    }
    if !app.st.enabled_calendar_ids.contains(&cfg.id) { app.st.enabled_calendar_ids.push(cfg.id.clone()); }
    app.ics.hosts.push((cfg.id.clone(), feeds::feed_url(&cfg).map(|u| ics::host_hint(&u)).unwrap_or_default()));
    app.st.ics_feeds.push(cfg);
    app.cache.calendars.retain(|c| c.id != cal.id);
    // the feed was just read: the dates it vouches for are known, and a "no source" state is over
    feeds::note_added(&mut app.cache, &cal.id, days);
    app.cache.calendars.push(cal);
    app.cache.events.extend(evs);
    app.cache.finalize();
    if app.cache.last_error.as_deref() == Some("no-source") { app.cache.last_error = None; app.sync_failed = false; }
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
    app.form_seq += 1;
    app.form = ui::CreateForm { title: String::new(), date: app.sel, start: format!("{:02}:00", h), end: format!("{:02}:30", h.min(23)), all_day: false, teams: true, attendees: String::new(), location: String::new(), error: None, busy: false, session: app.form_seq };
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
    app.form.busy = worker.send(mcp::Cmd::Create("/me/events".into(), body, cal, app.form.session)).is_ok();
    if app.form.busy { app.sent(1); } else { app.form.error = Some(app.tr.x.workiq_failed.into()); }
}

/// The wheel over the feeds sheet scrolls its list, one row per notch
fn ics_wheel(app: &mut App, d: f32) {
    let m = app.ics_scroll_max();
    app.ics.scroll = (app.ics.scroll.min(m) - d / 120.0 * 46.0).clamp(0.0, m);
}

/// The content layer's targets where DirectComposition shows them (see Gfx::set_layers)
fn layered_content_hits(content: &[(ui::R, Act)], dpi: f32, top: f32, view_h: f32, rel: f32, w: f32) -> Vec<(ui::R, Act)> {
    let k = dpi / 96.0;
    let (tp, hp, op) = gfx::layer_px(dpi, top, view_h, rel);
    let vp = ui::R { x: 0.0, y: tp / k, w, h: hp / k };
    content_hits_on_screen(content, (tp - op) / k, &vp)
}

/// The mouse in the content layer's coordinates (None outside the viewport)
fn content_mouse(m: (f32, f32), dpi: f32, top: f32, view_h: f32, rel: f32) -> Option<(f32, f32)> {
    let k = dpi / 96.0;
    let (tp, hp, op) = gfx::layer_px(dpi, top, view_h, rel);
    if m.1 >= tp / k && m.1 < (tp + hp) / k { Some((m.0, m.1 - (tp - op) / k)) } else { None }
}

/// What a layered frame's clicks are tested against: the content targets shown whole (in the
/// content layer's coordinates) and the layer geometry of that frame, so a click is mapped
/// into the content exactly like the hover highlight is (content_mouse), never the reverse
#[derive(Clone, Default)]
struct LayeredHits { content: Vec<(ui::R, Act)>, base: Vec<(ui::R, Act)>, dpi: f32, top: f32, view_h: f32, rel: f32, w: f32 }

/// The action a layered frame has under the screen point `p`
fn layered_hit(l: &LayeredHits, p: (f32, f32)) -> Option<Act> {
    if let Some(cm) = content_mouse(p, l.dpi, l.top, l.view_h, l.rel) {
        // only the targets the screen shows whole (the same rule as the projected hits)
        let k = l.dpi / 96.0;
        let (tp, hp, op) = gfx::layer_px(l.dpi, l.top, l.view_h, l.rel);
        let vp = ui::R { x: 0.0, y: tp / k, w: l.w, h: hp / k };
        let dy = (tp - op) / k;
        let shown = |r: &ui::R, a: &Act| { let s = ui::R { x: r.x, y: r.y + dy, w: r.w, h: r.h }; let c = s.clip_to(&vp); c.w > 0.0 && c.h > 0.0 && !ui::cut_off_button(a, &s, &c) };
        if let Some((_, a)) = l.content.iter().rev().find(|(r, a)| r.has(cm.0, cm.1) && shown(r, a)) { return Some(a.clone()); }
    }
    hit_at(&l.base, p)
}

/// The content layer's targets moved to the screen and clipped to the viewport
fn content_hits_on_screen(content: &[(ui::R, Act)], dy: f32, vp: &ui::R) -> Vec<(ui::R, Act)> {
    let mut hits = vec![];
    for (r, a) in content {
        let s = ui::R { x: r.x, y: r.y + dy, w: r.w, h: r.h };
        let c = s.clip_to(vp);
        if c.w > 0.0 && c.h > 0.0 && !ui::cut_off_button(a, &s, &c) { hits.push((c, a.clone())); }
    }
    hits
}

/// Returns whether settings.json was written (the worker gets the settings in any case)
fn settings_changed(app: &mut App, worker: &std::sync::mpsc::Sender<mcp::Cmd>) -> bool {
    app.refresh_visible();
    let saved = model::save_settings(&app.st).map_err(|e| model::log(&format!("[ui] settings not saved: {:?}", e.kind()))).is_ok();
    let _ = worker.send(mcp::Cmd::Settings(Box::new(app.st.clone())));
    saved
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

/// id of the registered global shortcut (1 or 2 in turn: a new one is registered beside the old
/// one; a higher one while an old release failed)
/// The shortcut this window owns: its RegisterHotKey id and its chord
#[derive(Clone, Debug, PartialEq, Default)]
struct Owned { id: i32, chord: String, /** ids whose release failed: retried, never reused */ stale: Vec<i32> }

fn rebind_hotkey(hwnd: HWND, owned: &mut Option<Owned>, combo: &str) -> bool {
    let Some((m, vk)) = parse_hotkey(combo) else { return false };
    let r = rebind(owned.as_ref(), combo, &mut |id| unsafe { RegisterHotKey(Some(hwnd), id, m, vk).is_ok() }, &mut |id| unsafe { UnregisterHotKey(Some(hwnd), id).is_ok() });
    model::log(&format!("[ui] hotkey {combo} {}", if r.is_some() { "registered" } else { "FAILED (the previous one stays)" }));
    if let Some(o) = r { *owned = Some(o); true } else { false }
}

/// Make `chord` the active shortcut. The new one is registered under the spare id while the
/// old one still works, and the old one goes only once the new one is in; the same chord is
/// skipped only when this window really owns it (a failed start registration is retried).
/// Some(binding now owned), None when refused (the old binding is untouched).
fn rebind(owned: Option<&Owned>, chord: &str, register: &mut dyn FnMut(i32) -> bool, unregister: &mut dyn FnMut(i32) -> bool) -> Option<Owned> {
    let canon = model::parse_chord(chord)?.2;
    if let Some(o) = owned { if o.chord == canon { return Some(o.clone()); } }
    // never an id that may still hold a chord: one whose release failed keeps its old chord
    // registered, and RegisterHotKey on that id would add to it
    let taken = |id: i32| owned.map(|o| o.id == id || o.stale.contains(&id)).unwrap_or(false);
    let spare = (1..).find(|id| !taken(*id)).unwrap_or(1);
    if !register(spare) { return None; }
    // the old shortcut and any stuck before: released now, or kept tracked for the next try
    let mut stale = vec![];
    if let Some(o) = owned { for id in std::iter::once(o.id).chain(o.stale.iter().copied()) { if !unregister(id) { stale.push(id); } } }
    if !stale.is_empty() { model::log("[ui] previous hotkey not released"); }
    Some(Owned { id: spare, chord: canon, stale })
}

/// The shortcut typed in the shortcut field: `vk` and the modifiers held when it was pressed
/// (bits as in model::parse_chord: Alt 1, Ctrl 2, Shift 4, Win 8), read by the same strict
/// parser as the settings file (Ctrl or Alt and one key)
fn capture_chord(vk: u32, mods: u32) -> Option<String> {
    let is_key = (0x30..=0x39).contains(&vk) || (0x41..=0x5A).contains(&vk) || (0x70..=0x87).contains(&vk);
    if !is_key { return None; }
    let name = if (0x70..=0x87).contains(&vk) { format!("F{}", vk - 0x6F) } else { (vk as u8 as char).to_string() };
    let typed = [(2, "Ctrl"), (1, "Alt"), (4, "Shift"), (8, "Win")].iter().filter(|x| mods & x.0 != 0).map(|x| x.1).collect::<Vec<_>>().join("+") + "+" + &name;
    model::parse_chord(&typed).map(|x| x.2)
}

/// Quitting: the owned shortcut and every one whose release failed before
fn release_all(o: &Owned, unregister: &mut dyn FnMut(i32) -> bool) {
    for id in std::iter::once(o.id).chain(o.stale.iter().copied()) { if !unregister(id) { model::log("[ui] hotkey release failed"); } }
}

/// A WM_HOTKEY of an id this window does not own (any more) is ignored
fn hotkey_is_ours(owned: Option<&Owned>, id: i32) -> bool { owned.map(|o| o.id == id).unwrap_or(false) }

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
        let cal1 = app.cache.calendars.get(1).map(|c| c.id.clone()).unwrap_or_default();
        if on("pops") { for a in [Act::FreeSlots, Act::SlotWeek, Act::WorkStart, Act::WorkEnd, Act::SlotDay, Act::CloseOverlay,
                  Act::Calendars, Act::ToggleCal(cal1.clone()), Act::ToggleCal(cal1.clone()), Act::ToggleDeclined, Act::ToggleDeclined, Act::CloseOverlay,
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
    let v13_read = notify::run_value_checked("FlashCal");
    let v13_run = v13_read.clone().ok().flatten().filter(|v| !points_to_us(v));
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
    // stops before any change, with a message and exit code 1
    let stop = |why: String| -> ! { model::log(&format!("[switch] {} stopped: {why}", if takeover { "takeover" } else { "handback" })); eprintln!("{} stopped: {why}", if takeover { "takeover" } else { "handback" }); std::process::exit(1) };
    if takeover {
        if let Err(e) = std::fs::create_dir_all(&app_dir).and_then(|_| std::fs::create_dir_all(&hb_dir)) { stop(format!("cannot create the app folder ({})", e.kind())); }
        // the recovery record first: a second takeover must not lose the v1.3 entry saved by
        // the first one; the v1.3 exe is kept too (a 1.3 without autostart is restarted as well)
        // a start entry that cannot be read is not "absent": nothing changes
        if let Err(e) = &v13_read { stop(e.clone()); }
        let own_run = match notify::run_value_checked(notify::OWN_RUN_VALUE) { Ok(v) => v.map(|v| points_to_us(&v)).unwrap_or(false), Err(e) => stop(e) };
        if !hb.exists() && v13_run.is_none() && own_run { stop("FlashCal 2 is installed but its handback.json is missing: nothing changed".into()); }
        if may_write_record(v13_run.is_some(), hb.exists(), own_run) {
            let v13_exe = legacy_exe(links.iter().map(|(l, _)| lnk_target(l)), |t| points_to_us(t));
            let record = serde_json::to_vec_pretty(&serde_json::json!({ "v13Run": v13_run, "v13Exe": v13_exe })).unwrap();
            // never a record a handback cannot use (no 1.3 exe to restart): nothing changes
            if let Err(e) = takeover_record_check(Some(record.clone())) { stop(format!("{e}: no FlashCal 1.3 start entry or shortcut found")); }
            if let Err(e) = std::fs::write(&hb, record) { stop(format!("cannot save handback.json ({})", e.kind())); }
        }
        if let Err(e) = takeover_record_check(std::fs::read(&hb).ok()) { stop(format!("handback.json cannot undo this takeover ({e})")); }
        for (l, bk) in &links {
            if l.exists() && !bk.exists() && !lnk_target(l).map(|t| points_to_us(&t)).unwrap_or(false) {
                if let Err(e) = std::fs::copy(l, bk) { stop(format!("cannot save the {} shortcut ({})", l.file_name().unwrap().to_string_lossy(), e.kind())); }
            }
        }
        let me = std::env::current_exe().unwrap_or_else(|e| stop(format!("cannot locate this exe ({})", e.kind())));
        quit_own();
        if me != installed {
            // staged next to the target and swapped in by rename: a failed copy leaves the
            // installed exe as it was
            let want = std::fs::metadata(&me).map(|m| m.len()).unwrap_or(0);
            let staged = staging_path(&installed, std::process::id());
            let r = std::fs::copy(&me, &staged).map_err(|e| format!("{}", e.kind())).and_then(|n| if n == want && want > 0 { Ok(()) } else { Err(format!("copied {n} of {want} bytes")) }).and_then(|_| std::fs::rename(&staged, &installed).map_err(|e| format!("{}", e.kind())));
            if let Err(why) = r {
                // nothing else changes: v1.3 keeps running, the installed FlashCal 2 and its entries stay as they were
                let _ = std::fs::remove_file(&staged);
                if !sandboxed && installed.exists() { let _ = std::process::Command::new(&installed).arg("--background").spawn(); }
                stop(format!("could not install the exe to {} ({why})", installed.display()));
            }
        }
        // only now, with FlashCal 2 in place, does v1.3 stop (and is waited for: the new one
        // shares its single-instance name)
        if sandboxed { model::log("[switch] sandbox: v1.3 process left alone"); }
        else if let Err(e) = kill_by_name("FlashCal.exe") { stop(format!("FlashCal 1.3 could not be stopped ({e}): start entries and shortcuts unchanged")); }
        let mut st = model::load_settings();
        let mut failed: Vec<String> = vec![];
        let legacy: serde_json::Value = std::fs::read(model::legacy_dir().join("settings.json")).ok().and_then(|b| serde_json::from_slice(b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&b)).ok()).unwrap_or_default();
        let from13 = model::import_v13(&legacy);
        st.rust_hotkey = from13.rust_hotkey;
        st.reminder_lead_minutes = legacy.get("reminderLeadMinutes").and_then(|v| v.as_u64()).unwrap_or(10) as u32;
        st.auto_start = true;
        if model::save_settings(&st).is_err() { failed.push("settings".into()); }
        if !notify::set_run_value(notify::PREVIEW_RUN_VALUE, None) { failed.push("preview start entry".into()); }
        if !notify::set_run_value(notify::OWN_RUN_VALUE, Some(&format!("\"{}\" --background", installed.display()))) { failed.push("start-with-Windows entry".into()); }
        for (l, _) in &links { if l.exists() { let ok = set_lnk(l, &installed); model::log(&format!("[switch] shortcut {} -> FlashCal 2: {}", l.file_name().unwrap().to_string_lossy(), if ok { "ok" } else { "failed" })); if !ok { failed.push(format!("shortcut {}", l.file_name().unwrap().to_string_lossy())); } } }
        if !sandboxed && std::process::Command::new(&installed).arg("--background").spawn().is_err() { failed.push("start of FlashCal 2".into()); }
        if !failed.is_empty() {
            model::log(&format!("[switch] takeover incomplete: {}", failed.join(", ")));
            eprintln!("takeover incomplete: {}", failed.join(", "));
            std::process::exit(1);
        }
        model::log("[switch] takeover done");
    } else {
        // no valid recovery record: nothing is changed (no entry deleted, nothing stopped)
        // checked before anything changes (settings included): a usable record, an exe that
        // exists, and a saved copy of every shortcut that now points to FlashCal 2
        let h = match read_handback(std::fs::read(&hb).ok()) { Ok(v) => v, Err(e) => stop(e) };
        let exe = match handback_exe(&h) { Ok(x) => x, Err(e) => stop(e) };
        if !sandboxed && !std::path::Path::new(&exe).is_file() { stop(format!("FlashCal 1.3 not found at {exe}")); }
        for (l, bk) in &links {
            if l.exists() && !bk.exists() && lnk_target(l).map(|t| points_to_us(&t)).unwrap_or(false) { stop(format!("no saved v1.3 copy of the {} shortcut", l.file_name().unwrap().to_string_lossy())); }
        }
        let mut st = model::load_settings();
        let mut failed: Vec<String> = vec![];
        st.rust_hotkey = "Ctrl+Alt+Shift+C".into();
        st.reminder_lead_minutes = 0;
        st.auto_start = false;
        if model::save_settings(&st).is_err() { failed.push("settings".into()); }
        quit_own();
        if !notify::set_run_value(notify::PREVIEW_RUN_VALUE, None) { failed.push("preview start entry".into()); }
        if !notify::set_run_value(notify::OWN_RUN_VALUE, h.run.as_deref()) { failed.push("start-with-Windows entry".into()); }
        for (l, bk) in &links {
            if bk.exists() {
                let ok = std::fs::copy(bk, l).is_ok();
                model::log(&format!("[switch] shortcut {} back to v1.3: {}", l.file_name().unwrap().to_string_lossy(), if ok { "ok" } else { "failed" }));
                if !ok { failed.push(format!("shortcut {}", l.file_name().unwrap().to_string_lossy())); }
            }
        }
        // v1.3 restarts from its autostart command's exe, else from its saved exe
        if !sandboxed && std::process::Command::new(&exe).arg("--background").spawn().is_err() { failed.push("start of FlashCal 1.3".into()); }
        if !failed.is_empty() {
            model::log(&format!("[switch] handback incomplete: {}", failed.join(", ")));
            eprintln!("handback incomplete: {}", failed.join(", "));
            std::process::exit(1);
        }
        model::log("[switch] handback done");
    }
}

/// The recovery record of a takeover: v1.3's start-with-Windows command (None: it had none) and
/// the exe that restarts it (from that command, else the saved `v13Exe`)
#[derive(Debug)]
struct Handback { run: Option<String>, exe: Option<String> }

/// handback.json, parsed once (with or without a BOM) and checked field by field: a wrong type
/// is a broken record, never "absent"
fn read_handback(bytes: Option<Vec<u8>>) -> Result<Handback, String> {
    let b = bytes.ok_or("handback.json missing (no takeover to undo)")?;
    let saved: serde_json::Value = serde_json::from_slice(b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&b)).map_err(|_| "handback.json unreadable".to_string())?;
    let run = match saved.get("v13Run") {
        Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(s)) if !s.trim().is_empty() => Some(s.clone()),
        _ => return Err("handback.json has no valid v13Run entry".into()),
    };
    let saved_exe = match saved.get("v13Exe") {
        None | Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::String(s)) if !s.trim().is_empty() => Some(s.clone()),
        _ => return Err("handback.json has an invalid v13Exe entry".into()),
    };
    Ok(Handback { exe: run.as_deref().and_then(command_exe).or(saved_exe), run })
}

/// The program of a command line (CommandLineToArgvW's rule for the first argument): inside
/// quotes when it starts with one, else up to the first space or tab. A quoted argument after
/// an unquoted exe is not the exe.
fn command_exe(cmd: &str) -> Option<String> {
    let c = cmd.trim_start();
    let exe = match c.strip_prefix('"') { Some(q) => q.split('"').next().unwrap_or(q), None => c.split([' ', '\t']).next().unwrap_or(c) };
    Some(exe.to_string()).filter(|e| !e.trim().is_empty())
}

/// Where a takeover copies the new exe before the rename: one file per run (process id), so a
/// second takeover at the same time never swaps in or deletes this one's copy
fn staging_path(installed: &std::path::Path, pid: u32) -> std::path::PathBuf { installed.with_extension(format!("exe.new-{pid}")) }

/// Before a takeover changes anything: its recovery record must be one a handback can use
fn takeover_record_check(bytes: Option<Vec<u8>>) -> Result<(), String> { read_handback(bytes).and_then(|h| handback_exe(&h)).map(|_| ()) }

/// The exe a handback restarts; without one the handback changes nothing
fn handback_exe(h: &Handback) -> Result<String, String> {
    h.exe.clone().ok_or_else(|| "handback.json names no FlashCal 1.3 exe to restart".to_string())
}

/// A takeover writes the recovery record when v1.3's autostart entry is there to save, or on a
/// first takeover (no record, and no start entry of ours). A record lost after a takeover is not
/// replaced by an empty one: the takeover stops.
fn may_write_record(v13_run: bool, hb_exists: bool, own_run: bool) -> bool { v13_run || (!hb_exists && !own_run) }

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
        // every setter checked: a shortcut half pointed at FlashCal 2 is not saved as done
        if l.SetPath(PCWSTR(e.as_ptr())).is_err() || l.SetWorkingDirectory(PCWSTR(d.as_ptr())).is_err() || l.SetIconLocation(PCWSTR(e.as_ptr()), 0).is_err() { return false; }
        pf.Save(PCWSTR(p.as_ptr()), true).is_ok()
    }
}

/// Whether a process path is in our own folder (a whole folder of the path, case ignored);
/// None when the path could not be read
fn path_is_ours(path: Option<&str>, own: &str) -> Option<bool> {
    let own = own.trim_end_matches(['\\', '/']).to_lowercase() + "\\";
    path.map(|p| p.replace('/', "\\").to_lowercase().starts_with(&own))
}

/// FlashCal 2 is also named FlashCal.exe: never kill a process running from our own folder
/// None when the process path cannot be read (then it is neither stopped as 1.3 nor as ours)
fn is_ours(pid: u32) -> Option<bool> {
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
    let path = unsafe {
        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok().and_then(|h| {
            let mut buf = [0u16; 1024];
            let mut n = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut n).is_ok();
            let _ = windows::Win32::Foundation::CloseHandle(h);
            ok.then(|| String::from_utf16_lossy(&buf[..n as usize]))
        })
    };
    path_is_ours(path.as_deref(), &model::own_dir().to_string_lossy())
}

/// A process to stop: a pid that no longer exists is gone (ERROR_INVALID_PARAMETER); a child's
/// handle must still be its `image` (a reused pid is someone else's process: left alone)
fn open_to_stop(pid: u32, image: Option<&str>) -> Opened<windows::Win32::Foundation::HANDLE> {
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE};
    match unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        Ok(h) if image.is_none_or(|n| image_is(h, n)) => Opened::Handle(h),
        Ok(h) => { let _ = unsafe { windows::Win32::Foundation::CloseHandle(h) }; Opened::Gone }
        Err(e) if e.code() == windows::Win32::Foundation::ERROR_INVALID_PARAMETER.to_hresult() => Opened::Gone,
        Err(_) => Opened::Denied,
    }
}

/// Is the process behind `h` the image `name` (file name, any case)?
fn image_is(h: windows::Win32::Foundation::HANDLE, name: &str) -> bool {
    use windows::Win32::System::Threading::{QueryFullProcessImageNameW, PROCESS_NAME_WIN32};
    let mut buf = [0u16; 1024];
    let mut n = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut n).is_ok() };
    ok && String::from_utf16_lossy(&buf[..n as usize]).rsplit('\\').next().is_some_and(|f| f.eq_ignore_ascii_case(name))
}

/// Stop every `name` process that is not ours (v1.3) and its workiq child, each one waited for.
/// Err when one could not be identified, opened or seen to exit: the switch then stops.
fn kill_by_name(name: &str) -> Result<(), String> {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    use windows::Win32::System::Threading::{TerminateProcess, WaitForSingleObject};
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).map_err(|_| "process list not readable".to_string())?;
        let mut pe = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut targets = vec![];
        let mut all = vec![];
        let mut unknown = 0;
        if Process32FirstW(snap, &mut pe).is_ok() {
            loop {
                let n = String::from_utf16_lossy(&pe.szExeFile[..pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(0)]);
                all.push((pe.th32ProcessID, pe.th32ParentProcessID, n.to_ascii_lowercase()));
                if n.eq_ignore_ascii_case(name) && pe.th32ProcessID != std::process::id() {
                    match is_ours(pe.th32ProcessID) { Some(false) => targets.push(pe.th32ProcessID), Some(true) => {}, None => unknown += 1 }
                }
                if Process32NextW(snap, &mut pe).is_err() { break; }
            }
        }
        let _ = windows::Win32::Foundation::CloseHandle(snap);
        if unknown > 0 { return Err(format!("{unknown} {name} process(es) of unknown origin")); }
        // the v1.3 workiq child goes with it
        let kids: Vec<u32> = all.iter().filter(|(_, ppid, n)| targets.contains(ppid) && n == "workiq.exe").map(|x| x.0).collect();
        let mut open = |pid: u32| open_to_stop(pid, kids.contains(&pid).then_some("workiq.exe"));
        // stopped and waited for (5 s at most): the replacement shares its single-instance name
        stop_all(&targets, &kids, &mut open, &mut |h| { let _ = TerminateProcess(h, 0); WaitForSingleObject(h, 5000) == windows::Win32::Foundation::WAIT_OBJECT_0 }, &mut |h| { let _ = windows::Win32::Foundation::CloseHandle(h); })
    }
}

/// The FlashCal 1.3 exe a handback restarts: the first shortcut target that is not ours (the
/// Start menu one may already point to FlashCal 2 while the pinned one is still 1.3)
fn legacy_exe(mut targets: impl Iterator<Item = Option<String>>, ours: impl Fn(&str) -> bool) -> Option<String> {
    targets.find_map(|x| x.filter(|t| !ours(t)))
}

/// a process opened to be stopped: its handle, gone (exited), or not openable
#[derive(Clone, Copy, Debug)]
enum Opened<H> { Handle(H), Gone, Denied }
/// Stop `targets` (v1.3), then their `kids` (workiq). The children are opened first: once its
/// parent is stopped a child may exit by itself, and its handle still shows that exit. A
/// process gone before it was opened is stopped; one that cannot be opened (access denied) or
/// is not seen to exit in time is not, and the switch stops (fail closed).
fn stop_all<H: Copy>(targets: &[u32], kids: &[u32], open: &mut dyn FnMut(u32) -> Opened<H>, stop_wait: &mut dyn FnMut(H) -> bool, close: &mut dyn FnMut(H)) -> Result<(), String> {
    let mut left = 0;
    let kid_h: Vec<Opened<H>> = kids.iter().map(|p| open(*p)).collect();
    for o in targets.iter().map(|p| open(*p)).collect::<Vec<_>>().into_iter().chain(kid_h) {
        match o {
            Opened::Handle(h) => { if !stop_wait(h) { left += 1; } close(h); }
            Opened::Gone => {}
            Opened::Denied => left += 1,
        }
    }
    if left > 0 { return Err(format!("{left} process(es) still running")); }
    Ok(())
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
                if n.eq_ignore_ascii_case("FlashCal.exe") && pe.th32ProcessID != std::process::id() && is_ours(pe.th32ProcessID) == Some(true) { out.push(pe.th32ProcessID); }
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
    let _ = worker.send(mcp::Cmd::Quit(None));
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
        // invitations (the answer buttons are only drawn for those, 2.0.5 list)
        for e in app.cache.events.iter_mut() { e.response_status = Some("notResponded".into()); }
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
        let old = Owned { id: 1, chord: "Ctrl+Alt+C".into(), ..Default::default() };
        let mut registered = vec![1];
        let r = rebind(Some(&old), "Ctrl+Alt+K", &mut |_id| false, &mut |id| { registered.retain(|x| *x != id); true });
        assert_eq!(r, None);
        assert_eq!(registered, vec![1], "a refused combination never loses the working one");
        let registered = std::cell::RefCell::new(vec![1]);
        let r = rebind(Some(&old), "Ctrl+Alt+K", &mut |id| { registered.borrow_mut().push(id); true }, &mut |id| { registered.borrow_mut().retain(|x| *x != id); true });
        assert_eq!(r, Some(Owned { id: 2, chord: "Ctrl+Alt+K".into(), ..Default::default() }));
        assert_eq!(*registered.borrow(), vec![2]);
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
        let got = QUEUE.with(|q| q.borrow().iter().find_map(|e| if let Ev::Dpi(_, Some(r)) = e { Some((r.left, r.top, r.right, r.bottom)) } else { None }));
        assert_eq!(got, Some((10, 20, 700, 1160)), "the suggested rect is kept");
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
        let h = read_handback(Some(br#"{"v13Run": "\"C:\\x\\FlashCal.exe\" --background"}"#.to_vec())).unwrap();
        assert_eq!((h.run.as_deref(), h.exe.as_deref()), (Some("\"C:\\x\\FlashCal.exe\" --background"), Some("C:\\x\\FlashCal.exe")));
    }

    #[test]
    fn tek2_the_recovery_record_is_read_once_and_must_name_an_exe() {
        // a 1.3 without autostart: its exe comes from the record, BOM or not
        let mut b = vec![0xEF, 0xBB, 0xBF];
        b.extend_from_slice(br#"{"v13Run": null, "v13Exe": "C:\\x\\FlashCal.exe"}"#);
        let h = read_handback(Some(b)).unwrap();
        assert_eq!((h.run, h.exe.as_deref()), (None, Some("C:\\x\\FlashCal.exe")));
        // a wrong-typed exe is a broken record, not "no exe"
        assert!(read_handback(Some(br#"{"v13Run": null, "v13Exe": 42}"#.to_vec())).is_err());
        // nothing to restart: the record is valid, the handback must refuse it (handback_exe)
        let h = read_handback(Some(br#"{"v13Run": null}"#.to_vec())).unwrap();
        assert!(handback_exe(&h).is_err());
        // a takeover may write a record only when 1.3's entry is there, or when no 2.0 install
        // exists yet; an install whose record was lost is not a first takeover
        assert!(may_write_record(true, true, true));
        assert!(may_write_record(false, false, false));
        assert!(!may_write_record(false, false, true), "a lost record is never replaced by an empty one");
        assert!(!may_write_record(false, true, false), "an existing record is kept");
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

#[cfg(test)]
mod fixes_205 {
    use super::*;

    #[test]
    fn tek2_the_same_chord_is_skipped_only_when_we_own_it() {
        // startup registration failed (another app had it): retrying the same chord registers it
        let mut calls = 0;
        let r = rebind(None, "Ctrl+Alt+C", &mut |_| { calls += 1; false }, &mut |_| true);
        assert_eq!((r, calls), (None, 1), "no 'Shortcut updated' without owning it");
        let mut calls = 0;
        let r = rebind(None, "Ctrl+Alt+C", &mut |_| { calls += 1; true }, &mut |_| true);
        assert_eq!((r, calls), (Some(Owned { id: 1, chord: "Ctrl+Alt+C".into(), ..Default::default() }), 1));
        // owned: nothing to do
        let o = Owned { id: 2, chord: "Ctrl+Alt+C".into(), ..Default::default() };
        let r = rebind(Some(&o), "Ctrl+Alt+C", &mut |_| panic!("no registration"), &mut |_| panic!("no release"));
        assert_eq!(r, Some(o.clone()));
        // a WM_HOTKEY of another id is not ours
        assert!(hotkey_is_ours(Some(&o), 2) && !hotkey_is_ours(Some(&o), 1) && !hotkey_is_ours(None, 1));
        // a bare key never reaches RegisterHotKey
        let r = rebind(None, "A", &mut |_| panic!("bare key registered"), &mut |_| true);
        assert_eq!(r, None);
    }

    #[test]
    fn tek2_each_dpi_change_keeps_its_own_rect_and_fits_the_work_area() {
        // two WM_DPICHANGED before the loop runs: each event carries its own suggestion
        let r1 = RECT { left: 10, top: 0, right: 700, bottom: 1140 };
        let r2 = RECT { left: 30, top: 0, right: 950, bottom: 1520 };
        let _ = QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut()));
        wndproc(HWND::default(), WM_DPICHANGED, WPARAM(144 | (144 << 16)), LPARAM(&r1 as *const RECT as isize));
        wndproc(HWND::default(), WM_DPICHANGED, WPARAM(192 | (192 << 16)), LPARAM(&r2 as *const RECT as isize));
        let evs = QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut()));
        let got: Vec<(u32, i32)> = evs.iter().filter_map(|e| if let Ev::Dpi(d, Some(r)) = e { Some((*d, r.left)) } else { None }).collect();
        assert_eq!(got, vec![(144, 10), (192, 30)]);
        // 460x760 DIP at 200 % is 920x1520 px: on a 1920x1040 work area it is cut to the work
        // area, the layout gets the DIPs actually given, the position stays inside
        let ((x, y, w, h), (lw, lh)) = dpi_geometry((30, 0, 950, 1520), 192, (460.0, 760.0), (0, 0, 1920, 1040));
        assert_eq!((w, h), (920, 1040));
        assert!((lw - 460.0).abs() < 0.01 && (lh - 520.0).abs() < 0.01, "{lw}x{lh}");
        assert!(x >= 0 && y >= 0 && x + w <= 1920 && y + h <= 1040);
        // a suggestion that fits is used as is
        assert_eq!(dpi_geometry((100, 50, 790, 1190), 144, (460.0, 760.0), (0, 0, 2560, 1400)), ((100, 50, 690, 1140), (460.0, 760.0)));
    }

    pub(super) fn ev205(id: &str, start: &str) -> model::Event {
        let mut e = model::Event { id: id.into(), title: format!("T {id}"), start_utc: start.into(), end_utc: start.replace("T10", "T11"), response_status: Some("none".into()), ..Default::default() };
        e.finalize();
        e
    }
    pub(super) fn app205(ids: &[(&str, &str)]) -> App {
        let mut c = model::Cache::default();
        c.events = ids.iter().map(|(i, s)| ev205(i, s)).collect();
        let mut a = App::new(c, "test", model::Settings::default(), true);
        a.no_anim = true;
        a
    }
    pub(super) fn hits_of(app: &App) -> Vec<(ui::R, Act)> {
        let g = Gfx::new(false).expect("gfx");
        let mut hits = vec![];
        let _ = g.render_offscreen(app.w as u32, app.h as u32, 96.0, &mut |g| { let mut f = Frame::new((-1.0, -1.0)); app.draw(g, &mut f); hits = f.hits.clone(); });
        hits
    }

    #[test]
    fn tek2_a_cancelled_meeting_takes_no_action() {
        let mut app = app205(&[("A", "2026-12-16T10:00:00Z")]);
        let mut win = Win::new(HWND::default(), 96, false);
        let (tx, rx) = std::sync::mpsc::channel::<mcp::Cmd>();
        app.detail = Some(0);
        let act = Act::Rsvp(app.ek(0), "accept");
        let mut c = app.cache.clone();
        c.events[0].is_cancelled = true;
        app.set_cache(c);
        assert!(app.detail.is_none(), "the sheet of a meeting that was cancelled closes");
        handle(act, &mut app, &mut win, &tx);
        assert!(rx.try_recv().is_err(), "no answer is sent to a cancelled meeting");
    }

    #[test]
    fn tek2_a_stopped_worker_never_leaves_the_ui_busy() {
        let mut app = app205(&[]);
        let mut win = Win::new(HWND::default(), 96, false);
        let (tx, rx) = std::sync::mpsc::channel::<mcp::Cmd>();
        drop(rx);
        send_sync(&mut app, &tx, false);
        assert!(!app.syncing, "sync not started");
        open_create(&mut app);
        app.form.title = "x".into();
        submit_create(&mut app, &tx);
        assert!(!app.form.busy && app.form.error.is_some());
        open_ics(&mut app);
        app.ics.url = "https://calendar.example/x.ics".into();
        handle(Act::IcsSubmit, &mut app, &mut win, &tx);
        assert!(!app.ics.busy && app.ics.error.is_some());
        handle(Act::CheckUpdate, &mut app, &mut win, &tx);
        assert!(!app.update_busy);
    }

    #[test]
    fn tek2_feeds_below_the_visible_list_cannot_be_deleted() {
        let mut app = app205(&[]);
        for k in 0..6 { app.st.ics_feeds.push(model::IcsFeed { id: format!("ics:f{k}"), name: format!("Feed {k}"), color_preset: "preset4".into(), enabled: true, ..Default::default() }); }
        open_ics(&mut app);
        let dels: Vec<ui::R> = hits_of(&app).into_iter().filter(|(_, a)| matches!(a, Act::IcsDelete(..))).map(|x| x.0).collect();
        assert!(dels.len() <= 4, "only the rows the list shows have a delete button: {}", dels.len());
        assert!(dels.iter().all(|r| r.h >= 20.0), "no sliver of a hidden row stays clickable");
    }

    #[test]
    fn tek2_the_press_is_the_action_and_needs_the_same_release() {
        let r = ui::R { x: 0.0, y: 0.0, w: 10.0, h: 10.0 };
        let a = Act::Join(ui::EvKey("123".into(), 1));
        let b = Act::Join(ui::EvKey("456".into(), 1));
        // pressed on A's Join, a sync redrew B's Join under the same point: nothing happens
        assert_eq!(released(hit_at(&[(r, a.clone())], (5.0, 5.0)), hit_at(&[(r, b)], (5.0, 5.0))), None);
        assert_eq!(released(hit_at(&[(r, a.clone())], (5.0, 5.0)), hit_at(&[(r, a.clone())], (6.0, 6.0))), Some(a));
        assert_eq!(released(None, None), None);
    }

    #[test]
    fn tek2_calendar_toggles_and_feed_buttons_name_their_target() {
        let mut app = app205(&[]);
        let cal = |id: &str| model::Calendar { id: id.into(), name: id.to_uppercase(), ..Default::default() };
        app.cache.calendars = vec![cal("a"), cal("b")];
        app.st.enabled_calendar_ids = vec!["a".into()];
        app.pop = ui::Pop::Calendars;
        let tb = hits_of(&app).into_iter().map(|x| x.1).find(|a| *a == Act::ToggleCal("b".into())).expect("B's toggle drawn");
        let mut win = Win::new(HWND::default(), 96, false);
        let (tx, _rx) = std::sync::mpsc::channel::<mcp::Cmd>();
        let mut c = app.cache.clone();
        c.calendars.reverse();
        app.set_cache(c);
        handle(tb, &mut app, &mut win, &tx);
        assert!(app.st.enabled_calendar_ids.contains(&"b".to_string()) && app.st.enabled_calendar_ids.contains(&"a".to_string()), "{:?}", app.st.enabled_calendar_ids);
        // a calendar that left: nothing
        handle(Act::ToggleCal("gone".into()), &mut app, &mut win, &tx);
        assert_eq!(app.st.enabled_calendar_ids.len(), 2);
    }

    #[test]
    fn tek2_a_late_answer_never_closes_a_newer_form() {
        let mut app = app205(&[]);
        let (tx, _rx) = std::sync::mpsc::channel::<mcp::Cmd>();
        open_create(&mut app);
        app.form.title = "first".into();
        submit_create(&mut app, &tx);
        let first = app.form.session;
        // closed while busy, a new form opened and typed in
        app.pop = ui::Pop::None;
        open_create(&mut app);
        app.form.title = "second draft".into();
        let ev = Box::new(ev205("new", "2026-12-16T10:00:00Z"));
        assert!(on_created(&mut app, Ok(ev), first));
        assert!(app.pop == ui::Pop::Create && app.form.title == "second draft" && !app.form.busy, "the newer form stays open");
        assert!(app.cache.events.iter().any(|e| e.id == "new"), "the event is in the calendar anyway");
        // the ICS twin
        open_ics(&mut app);
        let old = app.ics.session;
        open_ics(&mut app);
        app.ics.url = "https://calendar.example/mine.ics".into();
        assert!(!on_ics_added(&mut app, Err("net:a.example".into()), old, &tx));
        assert!(app.ics.error.is_none() && app.ics.url == "https://calendar.example/mine.ics");
    }

    #[test]
    fn tek2_a_failed_frame_publishes_no_clickable_target() {
        let mut w = Win::new(HWND::default(), 96, false);
        let r = ui::R { x: 0.0, y: 0.0, w: 50.0, h: 50.0 };
        w.hits = vec![(r, Act::Today)]; w.base_hits = w.hits.clone(); w.content_hits = w.hits.clone();
        w.base_key = 7; w.content_key = 9;
        settle_frame(&mut w, false);
        assert!(w.hits.is_empty() && w.base_hits.is_empty() && w.content_hits.is_empty() && w.base_key == 0 && w.dirty);
        w.hits = vec![(r, Act::Today)];
        settle_frame(&mut w, true);
        assert_eq!(w.hits.len(), 1);
        assert_eq!(w.fails, 0);
    }

    #[test]
    fn tek2_the_no_events_message_stays_in_place() {
        // an empty day: the content layer is redrawn when it scrolls (the message is drawn at the
        // top of the visible part); a day with events is moved, not redrawn
        let mut app = app205(&[]);
        app.sel = chrono::NaiveDate::from_ymd_opt(2026, 12, 20).unwrap();
        app.refresh_visible();
        app.scroll = 0.0;
        let k0 = app.content_scroll_key();
        app.scroll = 300.0;
        assert_ne!(app.content_scroll_key(), k0);
        let mut busy = app205(&[("A", "2026-12-20T10:00:00Z")]);
        busy.sel = chrono::NaiveDate::from_ymd_opt(2026, 12, 20).unwrap();
        busy.refresh_visible();
        busy.scroll = 0.0;
        let k0 = busy.content_scroll_key();
        busy.scroll = 300.0;
        assert_eq!(busy.content_scroll_key(), k0);
    }

    #[test]
    fn tek2_sheet_buttons_below_the_sheet_are_not_clickable() {
        let mut e = ev205("A", "2026-12-16T10:00:00Z");
        e.join_url = Some("https://teams.microsoft.com/l/meetup-join/19%3ameeting_abc%40thread.v2/0".into());
        e.response_status = Some("notResponded".into());
        e.location = Some("Room ".repeat(60));
        e.attendees = (0..20).map(|k| model::Attendee { name: Some(format!("Person {k}")), ..Default::default() }).collect();
        let mut app = app205(&[]);
        app.cache.events = vec![e];
        app.h = 330.0;
        app.detail = Some(0);
        app.detail_t0 = Instant::now() - std::time::Duration::from_secs(2);
        let hits = hits_of(&app);
        let sheet_bottom = app.h - 8.0;
        // the sheet's own targets: everything drawn after its background
        let from = hits.iter().rposition(|(_, a)| *a == Act::Swallow).expect("sheet drawn");
        let bad: Vec<(f32, Act)> = hits[from..].iter().filter(|(r, a)| !matches!(a, Act::CloseOverlay | Act::Swallow) && r.y + r.h > sheet_bottom + 0.5).map(|(r, a)| (r.y + r.h, a.clone())).collect();
        assert!(bad.is_empty(), "{bad:?}");
    }

    #[test]
    fn tek2_a_second_launch_waits_for_the_first_window() {
        let mut n = 0;
        assert_eq!(find_retry(|| { n += 1; (n >= 3).then_some(7) }, 60, std::time::Duration::from_millis(1)), Some(7), "found on the third look");
        let mut m = 0;
        assert_eq!(find_retry(|| { m += 1; None::<u8> }, 5, std::time::Duration::from_millis(1)), None);
        assert_eq!(m, 5, "bounded");
    }
}

#[cfg(test)]
mod fixes_205_r3 {
    use super::*;
    #[allow(unused_imports)]
    use super::fixes_205::{app205, ev205, hits_of};

    fn feed(id: &str) -> model::IcsFeed { model::IcsFeed { id: id.into(), name: id.into(), color_preset: "preset4".into(), enabled: true, protected_url: Some("opaque".into()), ..Default::default() } }

    #[test]
    fn r3_an_added_feed_cut_by_a_work_limit_is_too_complex_and_unknown() {
        let mut app = app205(&[]);
        // a working morning, local time: after the working day, today has no free slot to offer
        let t = chrono::Local.from_local_datetime(&chrono::NaiveDate::from_ymd_opt(2026, 12, 22).unwrap().and_hms_opt(8, 0, 0).unwrap()).earliest().unwrap();
        app.now_override = Some(t);
        app.sel = t.date_naive();
        let (tx, _rx) = std::sync::mpsc::channel::<mcp::Cmd>();
        open_ics(&mut app);
        let session = app.ics.session;
        let f = feed("ics:cut111112222");
        let cal = feeds::calendar_of(&f);
        assert!(on_ics_added(&mut app, Ok(Box::new((f, vec![], cal, None))), session, &tx));
        let today = app.now().date_naive();
        assert!(!app.cache.is_covered("ics:cut111112222", today), "no date known");
        assert_eq!(app.cache.feed_errors.get("ics:cut111112222").map(String::as_str), Some("too-complex"));
        assert!(app.uncovered_slot_date().is_some(), "free slots are not offered");
    }

    #[test]
    fn r3_a_feed_is_removed_only_once_the_settings_are_saved() {
        let mut app = app205(&[]);
        let mut win = Win::new(HWND::default(), 96, false);
        let (tx, rx) = std::sync::mpsc::channel::<mcp::Cmd>();
        let f = feed("ics:del111112222");
        app.st.ics_feeds = vec![f.clone()];
        app.cache.calendars.push(feeds::calendar_of(&f));
        let failed = app.tr.x.save_failed;
        model::TEST_READ_ONLY.with(|x| x.set(true));
        handle(Act::IcsDelete(f.id.clone()), &mut app, &mut win, &tx);
        model::TEST_READ_ONLY.with(|x| x.set(false));
        assert_eq!(app.st.ics_feeds.len(), 1, "the file still has the feed: it stays");
        assert!(app.cache.calendars.iter().any(|c| c.id == f.id));
        assert!(rx.try_recv().is_err(), "the worker is told nothing");
        assert_eq!(app.toast.as_ref().map(|t| t.0.as_str()), Some(failed));
        // an added feed works now, but the toast says it was not saved
        open_ics(&mut app);
        let session = app.ics.session;
        let g = feed("ics:add111112222");
        let cal = feeds::calendar_of(&g);
        model::TEST_READ_ONLY.with(|x| x.set(true));
        assert!(on_ics_added(&mut app, Ok(Box::new((g, vec![], cal, None))), session, &tx));
        model::TEST_READ_ONLY.with(|x| x.set(false));
        assert_eq!(app.toast.as_ref().map(|t| t.0.as_str()), Some(failed));
    }

    #[test]
    fn r3_a_scrolled_feed_list_shows_only_whole_buttons() {
        let mut app = app205(&[]);
        app.st.ics_feeds = (0..6).map(|k| feed(&format!("ics:f{k}"))).collect();
        open_ics(&mut app);
        for step in 0..=60 {
            // wheel steps of 40 (a third of a notch) land between rows
            app.ics.scroll = step as f32 * 40.0 / 120.0 * 46.0;
            for (r, a) in hits_of(&app) {
                let whole = match a { Act::IcsDelete(_) => r.h > 27.99, Act::IcsCycle(_) => r.h > 19.99, _ => true };
                assert!(whole, "scroll {}: {a:?} at {}..{}", app.ics.scroll, r.y, r.y + r.h);
            }
        }
    }

    #[test]
    fn r3_a_short_sheet_shows_only_whole_answer_buttons() {
        let mut e = ev205("A", "2026-12-16T10:00:00Z");
        e.response_status = Some("notResponded".into());
        e.location = Some("Room ".repeat(120));
        let mut app = app205(&[]);
        app.cache.events = vec![e];
        app.detail = Some(0);
        app.detail_t0 = Instant::now() - std::time::Duration::from_secs(2);
        for h in (250..620).step_by(3) {
            app.h = h as f32;
            for (r, a) in hits_of(&app) {
                if matches!(a, Act::Rsvp(..)) { assert!(r.h > 27.99, "height {h}: {a:?} {}..{}", r.y, r.y + r.h); }
            }
        }
    }

    #[test]
    fn r3_a_create_answered_while_its_date_picker_is_open_closes_both() {
        let mut app = app205(&[]);
        let mut win = Win::new(HWND::default(), 96, false);
        let (tx, rx) = std::sync::mpsc::channel::<mcp::Cmd>();
        open_create(&mut app);
        app.form.title = "once".into();
        submit_create(&mut app, &tx);
        let s = app.form.session;
        handle(Act::CreateDate, &mut app, &mut win, &tx);
        assert!(app.month_for_create && app.pop == ui::Pop::Month);
        assert!(on_created(&mut app, Ok(Box::new(ev205("created", "2026-12-16T10:00:00Z"))), s));
        assert!(app.pop == ui::Pop::None && !app.month_for_create, "the form and its date picker close");
        handle(Act::CloseOverlay, &mut app, &mut win, &tx);
        assert!(app.pop == ui::Pop::None && !hits_of(&app).iter().any(|(_, a)| *a == Act::Create), "the sent form does not come back");
        assert_eq!(rx.try_iter().filter(|c| matches!(c, mcp::Cmd::Create(..))).count(), 1, "never sent twice");
        // an error while the picker is open: back on the form, with the error
        open_create(&mut app);
        app.form.title = "twice".into();
        submit_create(&mut app, &tx);
        let s = app.form.session;
        handle(Act::CreateDate, &mut app, &mut win, &tx);
        assert!(!on_created(&mut app, Err("workiq:x".into()), s));
        assert!(app.pop == ui::Pop::Create && !app.month_for_create && app.form.error.is_some() && !app.form.busy);
    }

    #[test]
    fn r3_a_selected_calendar_missing_from_the_list_is_still_waited_for() {
        // A and B are shown; the calendar list came back without B: B's dates are unknown
        let mut app = app205(&[]);
        let t = chrono::DateTime::parse_from_rfc3339("2026-12-22T08:00:00Z").unwrap().with_timezone(&chrono::Local);
        app.now_override = Some(t);
        app.sel = t.date_naive();
        app.cache.synced_at_utc = Some(t.to_rfc3339());
        app.cache.calendars = vec![model::Calendar { id: "a".into(), is_default: true, ..Default::default() }];
        app.cache.add_coverage("a", app.sel, app.sel + chrono::Duration::days(3));
        app.st.enabled_calendar_ids = vec!["a".into(), "b".into()];
        assert!(!app.today_known() && app.uncovered_slot_date().is_some() && app.slots().0 == 0, "B unknown: no free time claimed");
        // a feed turned off is not waited for
        app.st.enabled_calendar_ids = vec!["a".into(), "ics:off111112222".into()];
        app.st.ics_feeds = vec![model::IcsFeed { enabled: false, ..feed("ics:off111112222") }];
        assert!(app.today_known() && app.uncovered_slot_date().is_none());
    }

    #[test]
    fn r3_a_join_button_half_scrolled_out_of_the_day_takes_no_click() {
        // the layered path: the content surface is larger than the viewport, its targets are
        // moved and clipped here. A sliver of Join is not a button; a card stays clickable.
        let k = ui::EvKey("a".into(), 1);
        let content = vec![(ui::R { x: 400.0, y: 100.0, w: 22.0, h: 20.0 }, Act::Join(k.clone())), (ui::R { x: 10.0, y: 95.0, w: 420.0, h: 60.0 }, Act::Open(k.clone()))];
        let vp = ui::R { x: 0.0, y: 120.0, w: 460.0, h: 500.0 };
        let hits = content_hits_on_screen(&content, 18.5, &vp);
        assert!(!hits.iter().any(|(_, a)| matches!(a, Act::Join(_))), "a sliver of Join is not a button");
        assert!(hits.iter().any(|(r, a)| matches!(a, Act::Open(_)) && r.y == 120.0));
        assert_eq!(content_hits_on_screen(&content, 40.0, &vp).len(), 2, "shown whole: clickable");
    }

    #[test]
    fn r3_unreadable_settings_never_strip_the_feeds_shown() {
        // settings.json unreadable: the UI has defaults (no feed); a sync result keeps the feeds'
        // calendars and events on screen, like the worker keeps them in cache.json
        let mut app = app205(&[]);
        let f = feed("ics:keep11112222");
        let mut c = app.cache.clone();
        c.calendars.push(feeds::calendar_of(&f));
        c.events.push(model::Event { calendar_id: Some(f.id.clone()), ..ev205("i1", "2026-12-16T10:00:00Z") });
        model::TEST_READ_ONLY.with(|x| x.set(true));
        app.set_cache(c.clone());
        model::TEST_READ_ONLY.with(|x| x.set(false));
        assert!(app.cache.events.iter().any(|e| e.id == "i1") && app.cache.calendars.iter().any(|x| x.id == f.id));
        // the worker's twin: a Work IQ calendar list replaced the list, the feeds' calendars come back
        let mut synced = c.clone();
        synced.calendars.retain(|x| x.id != f.id);
        model::keep_feed_calendars(&mut synced, &c);
        assert!(synced.calendars.iter().any(|x| x.id == f.id));
        model::keep_feed_calendars(&mut synced, &c);
        assert_eq!(synced.calendars.iter().filter(|x| x.id == f.id).count(), 1, "once");
    }
}

#[cfg(test)]
mod fixes_205_final {
    use super::*;
    use super::fixes_205::{app205, ev205, hits_of};

    fn feed(id: &str) -> model::IcsFeed { model::IcsFeed { id: id.into(), name: id.into(), color_preset: "preset4".into(), enabled: true, protected_url: Some("opaque".into()), ..Default::default() } }
    fn row_buttons(app: &App) -> Vec<(ui::R, Act)> { hits_of(app).into_iter().filter(|(_, a)| matches!(a, Act::IcsDelete(_) | Act::IcsCycle(_))).collect() }

    #[test]
    fn final_a_short_client_never_clicks_a_feed_button_it_does_not_show() {
        // 1280x720 and 1366x768 at 175 %, six feeds: the client is shorter than the feeds sheet
        let k = 168.0f32 / 96.0;
        for (mw, mh) in [(1280, 720), (1366, 768)] {
            for error in [false, true] {
                let mut app = app205(&[]);
                let (_, _, pw, ph) = place_rect(None, (0, 0, mw, mh - 84), (0, 0, mw, mh), ((app.w * k).round() as i32, (app.h * k).round() as i32), (10.0 * k).round() as i32);
                app.w = pw as f32 / k;
                app.h = ph as f32 / k;
                app.st.ics_feeds = (0..6).map(|i| feed(&format!("ics:f{i}"))).collect();
                open_ics(&mut app);
                if error { app.ics.error = Some("not a feed".into()); }
                let case = format!("{mw}x{mh} client h {} error {error}", app.h);
                for (r, a) in row_buttons(&app) { assert!(r.y >= 0.0 && r.y + r.h <= app.h, "{case}: {a:?} at {}..{} is outside the client", r.y, r.y + r.h); }
                assert!(row_buttons(&app).iter().any(|(_, a)| *a == Act::IcsDelete("ics:f0".into())), "{case}: the first row is reachable");
                // the wheel reaches the last row
                for _ in 0..12 { ics_wheel(&mut app, -120.0); }
                let last = row_buttons(&app);
                assert!(last.iter().any(|(_, a)| *a == Act::IcsDelete("ics:f5".into())), "{case}: the last row is reachable with the wheel");
                for (r, a) in last { assert!(r.y >= 0.0 && r.y + r.h <= app.h, "{case} scrolled: {a:?} at {}..{}", r.y, r.y + r.h); }
            }
        }
    }

    #[test]
    fn final_a_create_answered_after_its_hidden_picker_never_comes_back() {
        let mut app = app205(&[]);
        let mut win = Win::new(HWND::default(), 96, false);
        let (tx, rx) = std::sync::mpsc::channel::<mcp::Cmd>();
        open_create(&mut app);
        app.form.title = "once".into();
        submit_create(&mut app, &tx);
        let s = app.form.session;
        handle(Act::CreateDate, &mut app, &mut win, &tx);
        assert!(app.month_for_create && app.pop == ui::Pop::Month);
        // the flyout loses focus: the loop's Deactivate closes every popover, the picker too
        app.pop = ui::Pop::None;
        assert!(on_created(&mut app, Ok(Box::new(ev205("created", "2026-12-16T10:00:00Z"))), s));
        assert!(!app.month_for_create, "the answered form's picker is forgotten");
        // later: another popover, then a click outside it or Escape
        handle(Act::Calendars, &mut app, &mut win, &tx);
        assert_eq!(app.pop, ui::Pop::Calendars);
        handle(Act::CloseOverlay, &mut app, &mut win, &tx);
        assert!(app.pop == ui::Pop::None && !hits_of(&app).iter().any(|(_, a)| *a == Act::Create), "the sent form does not come back");
        assert_eq!(rx.try_iter().filter(|c| matches!(c, mcp::Cmd::Create(..))).count(), 1, "never sent twice");
        // a stale flag alone never turns another surface into the form
        app.month_for_create = true;
        app.pop = ui::Pop::Settings;
        assert!(!back_to_create_form(&mut app), "only the form's own picker goes back to the form");
        app.pop = ui::Pop::Month;
        assert!(back_to_create_form(&mut app) && app.pop == ui::Pop::Create && !app.month_for_create);
    }

    #[test]
    fn final_a_join_shown_whole_at_the_viewport_top_joins() {
        // DirectComposition shows the viewport at round(top) and the content at -round(scroll):
        // a Join drawn whole from the viewport's first pixel row is a button
        let k = ui::EvKey("a".into(), 1);
        let join = Act::Join(k.clone());
        for dpi in [96.0f32, 120.0, 144.0, 168.0, 192.0] {
            let z = dpi / 96.0;
            for (top, rel) in [(120.0f32, 18.4f32), (120.3, 18.2), (96.6, 40.45), (120.0, 57.3)] {
                let (tp, op) = ((top * z).round(), (rel * z).round());
                // the content row that lands on the viewport's first pixel row
                let y = op / z;
                let content = vec![(ui::R { x: 400.0, y, w: 22.0, h: 20.0 }, join.clone())];
                let hits = layered_content_hits(&content, dpi, top, 500.0, rel, 460.0);
                let p = (410.0, (tp + 2.0).round() / z);
                assert!(hits.iter().any(|(r, a)| *a == join && r.has(p.0, p.1)), "dpi {dpi} top {top} scroll {rel}: {:?}", hits.iter().map(|(r, _)| (r.y, r.h)).collect::<Vec<_>>());
            }
        }
        // a sliver is still not a button
        let content = vec![(ui::R { x: 400.0, y: 10.0, w: 22.0, h: 20.0 }, join.clone())];
        assert!(layered_content_hits(&content, 96.0, 120.0, 500.0, 18.0, 460.0).is_empty());
    }
    #[test]
    fn final_the_wheel_moves_from_the_list_shown_after_it_shrank() {
        // the limit shrinks (an error line goes, a feed is deleted, the window gets shorter):
        // the first notch up moves the list shown, never a position beyond it
        let mut app = app205(&[]);
        app.st.ics_feeds = (0..6).map(|i| feed(&format!("ics:f{i}"))).collect();
        open_ics(&mut app);
        app.ics.scroll = 1000.0;
        let m = app.ics_scroll_max();
        ics_wheel(&mut app, 120.0);
        assert_eq!(app.ics.scroll, (m - 46.0).max(0.0));
    }

    #[test]
    fn final_hover_and_click_agree_at_the_viewport_edge() {
        // the hover highlight uses the whole pixels of the layers, like the clicks
        let join = Act::Join(ui::EvKey("a".into(), 1));
        for dpi in [96.0f32, 120.0, 144.0, 168.0, 192.0] {
            let z = dpi / 96.0;
            for (top, rel) in [(120.3f32, 18.6f32), (120.0, 18.4), (96.6, 40.45)] {
                let (tp, op) = ((top * z).round(), (rel * z).round());
                let r = ui::R { x: 400.0, y: op / z, w: 22.0, h: 20.0 };
                let p = (410.0, (tp + 0.5) / z);
                let clicked = layered_content_hits(&[(r, join.clone())], dpi, top, 500.0, rel, 460.0).iter().any(|(h, a)| *a == join && h.has(p.0, p.1));
                let hovered = content_mouse(p, dpi, top, 500.0, rel).map(|c| r.has(c.0, c.1)).unwrap_or(false);
                assert!(clicked && hovered, "dpi {dpi} top {top} scroll {rel}: clicked {clicked} hovered {hovered}");
            }
        }
    }
}

#[cfg(test)]
mod fixes_205_list {
    use super::*;
    use super::fixes_205::{app205, hits_of};

    #[test]
    fn l205_every_changelog_version_links_to_its_release() {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/CHANGELOG.md")).unwrap().replace('\r', "");
        let heads: Vec<&str> = text.lines().filter_map(|l| l.strip_prefix("## [")).filter_map(|l| l.split(']').next()).collect();
        assert!(heads.len() >= 10);
        for v in heads {
            let link = if v == "Unreleased" { "https://github.com/WissiW/FlashCal/compare/".to_string() } else { format!("https://github.com/WissiW/FlashCal/releases/tag/{v}") };
            assert!(text.lines().any(|l| l.starts_with(&format!("[{v}]: {link}"))), "[{v}] has no link to {link}");
        }
    }

    #[test]
    fn l205_layered_hover_and_click_agree_on_every_pixel_row() {
        // the case found: 168 DPI, top 231, scroll 589, mouse on physical row 444, Join at 612
        let join = Act::Join(ui::EvKey("a".into(), 1));
        let open = Act::Open(ui::EvKey("a".into(), 1));
        let mut bad = vec![];
        for dpi in [96.0f32, 120.0, 144.0, 168.0, 192.0] {
            let z = dpi / 96.0;
            for (top, rel) in [(231.0f32, 589.0f32), (120.3, 18.6), (96.6, 40.45), (231.0, 588.7)] {
                for jy in [612.0f32, 611.5, 640.25] {
                    let content = vec![(ui::R { x: 10.0, y: jy - 40.0, w: 420.0, h: 120.0 }, open.clone()), (ui::R { x: 400.0, y: jy, w: 22.0, h: 20.0 }, join.clone())];
                    let l = LayeredHits { content: content.clone(), base: vec![], dpi, top, view_h: 500.0, rel, w: 460.0 };
                    let (tp, _, op) = gfx::layer_px(dpi, top, 500.0, rel);
                    // every physical row around the Join button's edges
                    let edge = ((jy * z - op + tp).floor()) as i32;
                    for py in edge - 3..edge + 3 + (20.0 * z) as i32 + 3 {
                        let p = (410.0, py as f32 / z);
                        let Some(cm) = content_mouse(p, dpi, top, 500.0, rel) else { continue };
                        let hovered = content.iter().rev().find(|(r, _)| r.has(cm.0, cm.1)).map(|x| x.1.clone());
                        let clicked = layered_hit(&l, p);
                        if hovered != clicked { bad.push((dpi, top, rel, jy, py)); }
                    }
                }
            }
        }
        assert!(bad.is_empty(), "hover and click disagree at {:?}", &bad[..bad.len().min(5)]);
    }

    #[test]
    fn l205_a_short_window_keeps_a_feed_row_on_screen() {
        // 260 px high: the sheet does not fit; its top (title and the feed list) stays on screen,
        // so a feed can still be deleted (Enter in the address field still adds one)
        for (h, err) in [(260.0, false), (290.0, true), (200.0, false)] {
            let mut app = app205(&[]);
            app.h = h;
            app.st.ics_feeds.push(model::IcsFeed { id: "ics:short1112222".into(), name: "Home".into(), enabled: true, color_preset: "preset4".into(), ..Default::default() });
            if err { app.ics.error = Some("x".into()); }
            app.pop = ui::Pop::Ics;
            let hits = hits_of(&app);
            let del = hits.iter().find(|(_, a)| matches!(a, Act::IcsDelete(_))).map(|(r, _)| r.clone());
            let r = del.unwrap_or_else(|| panic!("h {h}: no delete button on screen"));
            assert!(r.y >= 0.0 && r.y + r.h <= h, "h {h}: {}..{}", r.y, r.y + r.h);
        }
    }

    #[test]
    fn l205_a_launch_during_start_opens_and_never_hides_the_flyout() {
        // the first instance started in the foreground and shows its flyout; the launch that
        // waited for it sends an opening request: the flyout stays
        assert_eq!(show_req_action(true, false, false, false), ReqDo::Show, "shown (moved), never hidden");
        assert_eq!(show_req_action(false, false, false, false), ReqDo::Show);
        // a normal second launch or icon click still closes an open flyout
        assert_eq!(show_req_action(true, false, true, false), ReqDo::Hide);
        assert_eq!(show_req_action(false, false, true, true), ReqDo::Nothing, "no bounce right after a click-away");
        assert_eq!(show_req_action(true, true, true, false), ReqDo::Show, "pinned: shown");
    }

    #[test]
    fn l205_takeover_reads_and_stops_fail_closed() {
        use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS};
        // a start entry read: absent only when Windows says so; any other failure stops the switch
        assert_eq!(notify::run_read(ERROR_SUCCESS), Ok(true));
        assert_eq!(notify::run_read(ERROR_FILE_NOT_FOUND), Ok(false));
        assert!(notify::run_read(ERROR_ACCESS_DENIED).is_err() && notify::run_read(ERROR_MORE_DATA).is_err());
        // which FlashCal.exe is ours: a whole folder of the path, and unknown when unreadable
        let own = r"C:\Users\<user>\AppData\Local\FlashCal-Rust";
        assert_eq!(path_is_ours(Some(r"C:\Users\<user>\AppData\Local\FlashCal-Rust\app\FlashCal.exe"), own), Some(true));
        assert_eq!(path_is_ours(Some(r"c:\users\<user>\appdata\local\flashcal-rust\app\FlashCal.exe"), own), Some(true));
        assert_eq!(path_is_ours(Some(r"C:\Users\<user>\AppData\Local\FlashCal-Rust-old\FlashCal.exe"), own), Some(false), "a folder that only starts the same");
        assert_eq!(path_is_ours(Some(r"C:\Users\<user>\AppData\Local\FlashCal\app\FlashCal.exe"), own), Some(false));
        assert_eq!(path_is_ours(None, own), None, "unreadable: not known, never stopped as 1.3");
    }

    #[test]
    fn l205_each_takeover_stages_into_its_own_file() {
        let inst = std::path::Path::new(r"C:\x\FlashCal-Rust\app\FlashCal.exe");
        let (a, b) = (staging_path(inst, 100), staging_path(inst, 200));
        assert_ne!(a, b, "two takeovers at once never share a staging file");
        assert_eq!((a.parent(), b.parent()), (inst.parent(), inst.parent()), "same folder: the swap is a rename");
        assert!(a != inst && b != inst);
    }

    #[test]
    fn l205_the_exe_of_a_run_value_follows_windows_command_line_rules() {
        let exe = |run: &str| read_handback(Some(serde_json::to_vec(&serde_json::json!({ "v13Run": run })).unwrap())).unwrap().exe;
        assert_eq!(exe(r#"C:\old\FlashCal.exe --profile "calendar""#).as_deref(), Some(r"C:\old\FlashCal.exe"), "an unquoted exe with a quoted argument");
        assert_eq!(exe(r#""C:\Program Files\FlashCal\FlashCal.exe" --background"#).as_deref(), Some(r"C:\Program Files\FlashCal\FlashCal.exe"));
        assert_eq!(exe(r#"  "C:\a b\FlashCal.exe""#).as_deref(), Some(r"C:\a b\FlashCal.exe"), "leading spaces");
        assert_eq!(exe(r"C:\old\FlashCal.exe").as_deref(), Some(r"C:\old\FlashCal.exe"));
    }

    #[test]
    fn l205_takeover_needs_a_record_that_can_restart_v13() {
        // a first takeover with no autostart entry and no shortcut to read writes a record
        // without an exe: handback could never restart 1.3, so the takeover changes nothing
        assert!(takeover_record_check(Some(br#"{"v13Run":null,"v13Exe":null}"#.to_vec())).is_err());
        assert!(takeover_record_check(Some(br#"{"v13Run":null,"v13Exe":"C:\\old\\FlashCal.exe"}"#.to_vec())).is_ok());
        assert!(takeover_record_check(Some(br#"{"v13Run":"\"C:\\old\\FlashCal.exe\" --background"}"#.to_vec())).is_ok());
    }

    #[test]
    fn l205_a_failed_resize_or_layer_hide_is_a_failed_frame() {
        // resize: kept pending and retried before each frame; failed frames until it works
        let mut pending = Some((920, 1520));
        let mut tries = 0;
        assert!(!resize_step(&mut pending, &mut |_, _| { tries += 1; false }), "a failed resize fails the frame");
        assert_eq!(pending, Some((920, 1520)), "and is tried again");
        assert!(resize_step(&mut pending, &mut |w, h| { tries += 1; (w, h) == (920, 1520) }));
        assert_eq!((pending, tries), (None, 2));
        assert!(resize_step(&mut pending, &mut |_, _| panic!("nothing pending")));
        // hiding the layers for an immediate frame: a failure fails the frame and is retried
        let mut last = false;
        assert!(!hide_step(&mut last, &mut || false));
        assert!(!last, "not marked hidden: the next immediate frame hides again");
        assert!(hide_step(&mut last, &mut || true) && last);
        assert!(hide_step(&mut last, &mut || panic!("already hidden")));
    }

    #[test]
    fn l205_after_a_scale_change_the_layout_follows_the_window_height() {
        // Windows suggests 460 x 520 px at 96 DPI (a window capped before): the layout is 520 high,
        // not the 760 of the settings, so the footer is not drawn below the window
        let ((_, _, w, h), (lw, lh)) = dpi_geometry((0, 0, 460, 520), 96, (460.0, 760.0), (0, 0, 1920, 1040));
        assert_eq!((w, h), (460, 520));
        assert_eq!((lw, lh), (460.0, 520.0));
        // the suggestion is the setting at the new scale (rounded): the setting is kept exactly
        assert_eq!(dpi_geometry((0, 0, 692, 1140), 144, (461.0, 760.0), (0, 0, 2560, 1400)).1, (461.0, 760.0));
    }

    #[test]
    fn l205_the_shortcut_field_reads_every_modifier_held_win_included() {
        assert_eq!(capture_chord('K' as u32, 2 | 1).as_deref(), Some("Ctrl+Alt+K"));
        assert_eq!(capture_chord('K' as u32, 2 | 8).as_deref(), Some("Ctrl+Win+K"), "Win is part of the chord, never dropped");
        assert_eq!(capture_chord(0x70 + 4, 1 | 4 | 8).as_deref(), Some("Alt+Shift+Win+F5"));
        assert_eq!(capture_chord('K' as u32, 8), None, "Win alone is not enough (Ctrl or Alt)");
        assert_eq!(capture_chord(0x10, 2), None, "a modifier is not the key");
    }

    #[test]
    fn l205_a_shortcut_whose_release_failed_stays_tracked_and_is_released_again() {
        use std::cell::RefCell;
        let reg = RefCell::new(Vec::<i32>::new());
        let rel = RefCell::new(Vec::<i32>::new());
        let fail_release = std::cell::Cell::new(true);
        let mut register = |id: i32| { reg.borrow_mut().push(id); true };
        let mut unregister = |id: i32| { rel.borrow_mut().push(id); !fail_release.get() };
        let a = Owned { id: 1, chord: "Ctrl+Alt+C".into(), ..Default::default() };
        // the old shortcut (id 1) cannot be released: it stays tracked
        let b = rebind(Some(&a), "Ctrl+Alt+K", &mut register, &mut unregister).unwrap();
        assert_eq!((b.id, b.stale.clone()), (2, vec![1]));
        // still stuck: id 1 is never reused for the next shortcut (it would keep the old chord)
        let c = rebind(Some(&b), "Ctrl+Alt+J", &mut register, &mut unregister).unwrap();
        assert!(c.id != 1 && c.id != 2 && c.stale.contains(&1) && c.stale.contains(&2), "{c:?}");
        // the release works again: every stuck id is released at the next change
        fail_release.set(false);
        let d = rebind(Some(&c), "Ctrl+Alt+M", &mut register, &mut unregister).unwrap();
        assert!(d.stale.is_empty(), "{d:?}");
        assert!(rel.borrow().iter().filter(|x| **x == 1).count() >= 3, "id 1 released again: {:?}", rel.borrow());
        // quitting releases the owned id and any stuck one
        let e = Owned { id: 2, chord: "Ctrl+Alt+C".into(), stale: vec![1] };
        rel.borrow_mut().clear();
        release_all(&e, &mut unregister);
        let mut r = rel.borrow().clone(); r.sort();
        assert_eq!(r, vec![1, 2]);
    }

    #[test]
    fn l205_a_meeting_action_rechecks_the_start_and_the_answer_rule() {
        let mut win = Win::new(HWND::default(), 96, false);
        let (tx, rx) = std::sync::mpsc::channel::<mcp::Cmd>();
        // an answer drawn for the 10:00 meeting; a sync moves it to 10:30: nothing is sent
        let mut app = app205(&[("A", "2026-12-16T10:00:00Z")]);
        app.cache.events[0].response_status = Some("notResponded".into());
        let act = Act::Rsvp(app.ek(0), "accept");
        let mut c = app.cache.clone();
        c.events[0].start_utc = "2026-12-16T10:30:00Z".into();
        c.events[0].finalize();
        app.set_cache(c);
        handle(act, &mut app, &mut win, &tx);
        assert!(rx.try_recv().is_err(), "an answer drawn for 10:00 is not sent to the 10:30 meeting");
        // same start, but you are now the organizer: no answer can be sent
        let act = Act::Rsvp(app.ek(0), "accept");
        let mut c = app.cache.clone();
        c.events[0].response_status = Some("organizer".into());
        app.set_cache(c);
        handle(act, &mut app, &mut win, &tx);
        assert!(rx.try_recv().is_err(), "no answer once the sheet would not offer one");
        // still answerable: sent
        let mut c = app.cache.clone();
        c.events[0].response_status = Some("notResponded".into());
        app.set_cache(c);
        handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
        assert!(matches!(rx.try_recv(), Ok(mcp::Cmd::Rsvp(..))));
        // a Join drawn for 10:00 after the meeting moved: no action at all (no failure toast)
        let act = Act::Join(app.ek(0));
        let mut c = app.cache.clone();
        c.events[0].start_utc = "2026-12-16T11:00:00Z".into();
        c.events[0].finalize();
        app.set_cache(c);
        app.toast = None;
        handle(act, &mut app, &mut win, &tx);
        assert!(app.toast.is_none(), "the Join of the 10:00 meeting does nothing at 11:00");
    }
}

#[cfg(test)]
mod fixes_last {
    use super::*;
    use super::fixes_205::{app205, hits_of};
    use std::time::Duration as D;

    #[test]
    fn last_a_create_without_an_answer_is_never_sent_twice() {
        // Graph has no idempotency key here: a delayed worker may still create the meeting, so
        // the watchdog never frees the button of that form
        let mut app = app205(&[]);
        open_create(&mut app);
        app.form.title = "Roadmap".into();
        app.form.attendees = "a@example.com".into();
        let (tx, rx) = std::sync::mpsc::channel();
        submit_create(&mut app, &tx);
        let s = app.form.session;
        assert!(app.form.busy);
        // the main loop ticks every second
        assert!(!app.busy_watchdog(Instant::now()));
        assert!(!app.busy_watchdog(Instant::now() + ui::BUSY_LIMIT + D::from_secs(60)), "nothing to free");
        assert!(app.form.busy, "the form still waits for its answer");
        submit_create(&mut app, &tx);
        assert_eq!(rx.try_iter().count(), 1, "one Create for one form");
        // the late answer is applied once and frees the form
        let ev = app205(&[("id1", "2026-12-16T10:00:00Z")]).cache.events.remove(0);
        assert!(on_created(&mut app, Ok(Box::new(ev)), s));
        assert_eq!(app.cache.events.len(), 1);
        assert!(!app.form.busy);
    }

    #[test]
    fn last_a_create_waiting_for_its_answer_can_be_closed_and_a_new_one_sent() {
        let mut app = app205(&[]);
        open_create(&mut app);
        app.form.title = "first".into();
        let (tx, rx) = std::sync::mpsc::channel();
        submit_create(&mut app, &tx);
        let first = app.form.session;
        // the user gives up on it: the form closes, a new form is a new request
        app.pop = ui::Pop::None;
        open_create(&mut app);
        app.form.title = "second".into();
        submit_create(&mut app, &tx);
        let sent: Vec<u64> = rx.try_iter().map(|c| match c { mcp::Cmd::Create(_, _, _, s) => s, _ => panic!() }).collect();
        assert_eq!(sent.len(), 2);
        assert_ne!(sent[0], sent[1]);
        // the first one's late answer joins the calendar without touching the new form
        let ev = app205(&[("id1", "2026-12-16T10:00:00Z")]).cache.events.remove(0);
        assert!(on_created(&mut app, Ok(Box::new(ev)), first));
        assert!(app.form.busy && app.form.title == "second");
    }

    fn ago(secs: u64) -> Instant { Instant::now().checked_sub(D::from_secs(secs)).unwrap_or_else(Instant::now) }

    #[test]
    fn last_each_sync_request_gets_its_own_ten_minutes() {
        let mut a = app205(&[]);
        let (tx, rx) = std::sync::mpsc::channel();
        send_sync(&mut a, &tx, false);
        assert!(!a.busy_watchdog(Instant::now()));
        // that sync was sent 10 minutes ago and its answer came back between two ticks
        a.busy_t[0] = Some(ago(600));
        a.syncing = false;
        send_sync(&mut a, &tx, true);
        assert_eq!(rx.try_iter().count(), 2);
        assert!(!a.busy_watchdog(Instant::now() + D::from_secs(5)), "the new sync was just sent");
        assert!(a.syncing && !a.sync_failed);
        assert!(a.busy_watchdog(Instant::now() + ui::BUSY_LIMIT + D::from_secs(5)), "it has its own 10 minutes");
    }

    #[test]
    fn last_a_new_feed_request_gets_its_own_ten_minutes() {
        let mut a = app205(&[]);
        let (tx, rx) = std::sync::mpsc::channel();
        let mut win = Win::new(HWND::default(), 96, false);
        open_ics(&mut a);
        a.ics.url = "https://calendar.example/a.ics".into();
        handle(Act::IcsSubmit, &mut a, &mut win, &tx);
        assert!(a.ics.busy);
        assert!(!a.busy_watchdog(Instant::now()));
        a.busy_t[2] = Some(ago(600));
        // a new sheet (a new session) sends a new request between two ticks
        a.pop = ui::Pop::None;
        open_ics(&mut a);
        a.ics.url = "https://calendar.example/b.ics".into();
        handle(Act::IcsSubmit, &mut a, &mut win, &tx);
        assert_eq!(rx.try_iter().filter(|c| matches!(c, mcp::Cmd::AddIcs(..))).count(), 2);
        assert!(!a.busy_watchdog(Instant::now() + D::from_secs(5)), "the new request was just sent");
        assert!(a.ics.busy);
    }

    fn feed(id: &str) -> model::IcsFeed { model::IcsFeed { id: id.into(), name: id.into(), color_preset: "preset4".into(), enabled: true, protected_url: Some("opaque".into()), ..Default::default() } }
    fn inside(app: &App, r: &ui::R) -> bool { r.y >= 0.0 && r.y + r.h <= app.h }

    #[test]
    fn last_a_short_feeds_sheet_keeps_add_inside_the_client() {
        // 1280x720 at 225 % and 250 %, 1366x768 at 250 %: the client is shorter than the sheet
        for (mw, mh, k) in [(1280, 720, 2.25f32), (1280, 720, 2.5), (1366, 768, 2.5)] {
            let (_, _, pw, ph) = place_rect(None, (0, 0, mw, mh - (48.0 * k).round() as i32), (0, 0, mw, mh), ((460.0 * k).round() as i32, (760.0 * k).round() as i32), (10.0 * k).round() as i32);
            for feeds in [0, 3] {
                for error in [false, true] {
                    let mut app = app205(&[]);
                    app.w = pw as f32 / k;
                    app.h = ph as f32 / k;
                    app.st.ics_feeds = (0..feeds).map(|i| feed(&format!("ics:f{i}"))).collect();
                    open_ics(&mut app);
                    app.ics.url = "https://calendar.example/new.ics".into();
                    if error { app.ics.error = Some("not a feed".into()); }
                    let case = format!("{mw}x{mh} at {k}, client h {}, {feeds} feeds, error {error}", app.h);
                    for scrolled in [false, true] {
                        if scrolled { for _ in 0..30 { ics_wheel(&mut app, -120.0); } }
                        let hits = hits_of(&app);
                        let add = hits.iter().find(|(_, a)| *a == Act::IcsSubmit).map(|(r, _)| r.clone()).unwrap_or_else(|| panic!("{case}: no Add"));
                        assert!(inside(&app, &add), "{case} scrolled {scrolled}: Add at {}..{}", add.y, add.y + add.h);
                        for (r, a) in hits.iter().filter(|(_, a)| !matches!(a, Act::CloseOverlay | Act::Swallow)) {
                            assert!(inside(&app, r), "{case} scrolled {scrolled}: {a:?} at {}..{} is outside the client", r.y, r.y + r.h);
                        }
                        if scrolled {
                            assert!(hits.iter().any(|(r, a)| *a == Act::IcsColor(0) && inside(&app, r)), "{case}: the wheel reaches the colours");
                        } else if feeds > 0 {
                            assert!(hits.iter().any(|(_, a)| matches!(a, Act::IcsDelete(_))), "{case}: a feed row is on screen");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn last_the_first_feed_is_added_on_a_short_client() {
        // Calendars, Add ICS, a colour, Add: each click lands on what it shows, at 250 %
        let mut a = app205(&[]);
        a.h = 220.0;
        let (tx, rx) = std::sync::mpsc::channel();
        let mut win = Win::new(HWND::default(), 240, false);
        let click = |a: &mut App, win: &mut Win, act: Act| {
            let hits = hits_of(a);
            let (r, _) = hits.iter().find(|(_, x)| *x == act).unwrap_or_else(|| panic!("{act:?} not on screen"));
            assert!(r.y >= 0.0 && r.y + r.h <= a.h, "{act:?} at {}..{}", r.y, r.y + r.h);
            let p = (r.x + r.w * 0.5, r.y + r.h * 0.5);
            let x = hit_at(&hits, p);
            let got = released(x.clone(), x).unwrap();
            assert_eq!(got, act);
            handle(got, a, win, &tx);
        };
        click(&mut a, &mut win, Act::Calendars);
        click(&mut a, &mut win, Act::AddIcs);
        a.ics.url = "https://calendar.example/new.ics".into();
        for _ in 0..30 { ics_wheel(&mut a, -120.0); }
        click(&mut a, &mut win, Act::IcsColor(2));
        click(&mut a, &mut win, Act::IcsSubmit);
        assert!(matches!(rx.try_recv(), Ok(mcp::Cmd::AddIcs(..))), "the feed is sent");
    }

    #[test]
    fn last_an_open_request_moves_a_visible_flyout_to_its_launch_point() {
        // a launch that waited for the first instance: the flyout already shown at startup is
        // placed at this launch's point (never hidden), a pinned one stays where it is pinned
        assert_eq!(show_req_action(true, false, false, false), ReqDo::Show);
        assert_eq!(show_req_action(true, false, true, false), ReqDo::Hide, "a normal second click closes it");
        // shown again while visible: nothing of the visit is reset (search, day, sheet)
        let now = Local::now();
        assert!(!fresh_on_show(true, None, now));
        assert!(fresh_on_show(false, None, now), "the first show is fresh");
    }

    #[test]
    fn last_a_launch_during_start_waits_for_readiness_not_for_the_window() {
        let z = std::time::Duration::ZERO;
        // the window exists from the first look but the first instance is still starting
        let mut looks = 0;
        let r = launch_request(|| Some(1), |_| { looks += 1; looks > 2 }, 5, z);
        assert_eq!(r, Some((1, WM_SHOWREQ_OPEN)), "not ready when this launch looked: open only");
        // ready from the first look: a normal second launch (it toggles)
        assert_eq!(launch_request(|| Some(1), |_| true, 5, z), Some((1, WM_SHOWREQ_AT)));
        // the window came later, ready by then: it may have just shown its flyout
        let mut n = 0;
        assert_eq!(launch_request(|| { n += 1; (n > 1).then_some(1) }, |_| true, 5, z), Some((1, WM_SHOWREQ_OPEN)));
        // never ready: the open request is still sent once the wait ends
        assert_eq!(launch_request(|| Some(1), |_| false, 3, z), Some((1, WM_SHOWREQ_OPEN)));
        assert_eq!(launch_request(|| None::<u8>, |_| true, 3, z), None);
    }

    #[test]
    fn last_a_takeover_counts_a_child_already_gone_as_stopped() {
        // v1.3 (pid 100) and its workiq child (pid 200)
        let run = |child: Opened<u32>, parent: Opened<u32>, waits: bool| {
            let log = RefCell::new(vec![]);
            let r = stop_all(&[100], &[200], &mut |pid| { log.borrow_mut().push(format!("open {pid}")); if pid == 200 { child } else { parent } }, &mut |h| { log.borrow_mut().push(format!("stop {h}")); waits }, &mut |_| {});
            (r, log.into_inner())
        };
        let (r, log) = run(Opened::Gone, Opened::Handle(100), true);
        assert!(r.is_ok(), "a child that exited is stopped: {r:?}");
        assert_eq!(log, ["open 200", "open 100", "stop 100"]);
        // the child's handle is taken before its parent is stopped, then it is stopped too
        let (r, log) = run(Opened::Handle(200), Opened::Handle(100), true);
        assert!(r.is_ok());
        assert_eq!(log, ["open 200", "open 100", "stop 100", "stop 200"]);
        // still fail closed: access denied, or no exit seen in time
        assert!(run(Opened::Denied, Opened::Handle(100), true).0.is_err());
        assert!(run(Opened::Gone, Opened::Denied, true).0.is_err());
        assert!(run(Opened::Gone, Opened::Handle(100), false).0.is_err());
        assert!(run(Opened::Gone, Opened::Gone, true).0.is_ok(), "v1.3 exited on its own");
    }

    #[test]
    fn last_opening_a_process_to_stop_tells_gone_from_denied() {
        // a process that exited: gone
        let mut c = std::process::Command::new("cmd.exe");
        std::os::windows::process::CommandExt::creation_flags(&mut c, 0x08000000);
        let mut child = c.args(["/c", "exit"]).spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        drop(child);
        // gone, or still open-able (another handle keeps the exited process object): then its
        // wait is signaled at once and it counts as stopped
        match open_to_stop(pid, None) {
            Opened::Gone => {}
            Opened::Handle(h) => unsafe {
                assert_eq!(windows::Win32::System::Threading::WaitForSingleObject(h, 0), WAIT_OBJECT_0, "an exited process is signaled");
                let _ = CloseHandle(h);
            },
            Opened::Denied => panic!("an exited pid is never denied"),
        }
        // this test process: opened; as a "workiq.exe" child it is not one (a reused pid)
        let me = std::process::id();
        match open_to_stop(me, None) { Opened::Handle(h) => unsafe { let _ = CloseHandle(h); }, o => panic!("{o:?}") }
        assert!(matches!(open_to_stop(me, Some("workiq.exe")), Opened::Gone));
        // the System process cannot be opened to be stopped: denied, never gone
        assert!(matches!(open_to_stop(4, None), Opened::Denied));
    }

    #[test]
    fn last_takeover_keeps_the_first_shortcut_that_is_1_3() {
        let ours = |t: &str| t.to_lowercase().contains("flashcal-rust");
        // the Start menu shortcut already points to FlashCal 2, the pinned one still to 1.3
        let targets = [Some(r"C:\Users\<user>\AppData\Local\FlashCal-Rust\app\FlashCal.exe".to_string()), Some(r"C:\Users\<user>\AppData\Local\FlashCal\FlashCal.exe".to_string())];
        assert_eq!(legacy_exe(targets.iter().cloned(), ours).as_deref(), Some(r"C:\Users\<user>\AppData\Local\FlashCal\FlashCal.exe"));
        assert_eq!(legacy_exe([None, Some(r"C:\Users\<user>\AppData\Local\FlashCal-Rust\app\FlashCal.exe".to_string())].into_iter(), ours), None);
    }

    #[test]
    fn last_an_rsvp_sent_asks_for_one_fast_sync() {
        // Outlook changes the meeting after an answer (title, free/busy): one fast sync shows it
        let mut app = app205(&[("a", "2026-12-16T10:00:00Z")]);
        let (tx, rx) = std::sync::mpsc::channel();
        let mut queued = None;
        on_rsvp_done(&mut app, &tx, &mut queued, "a", "accept", Ok(()));
        let sent: Vec<bool> = rx.try_iter().map(|c| match c { mcp::Cmd::Sync(full) => full, _ => panic!() }).collect();
        assert_eq!(sent, [false], "exactly one fast sync");
        assert!(app.syncing && queued.is_none());
        // answered while that sync runs: one fast sync waits its turn, never two
        on_rsvp_done(&mut app, &tx, &mut queued, "a", "tentativelyAccept", Ok(()));
        on_rsvp_done(&mut app, &tx, &mut queued, "a", "decline", Ok(()));
        assert!(rx.try_recv().is_err(), "nothing sent while a sync runs");
        assert_eq!(next_syncs(None, queued), [false], "one fast sync after it");
        // a failed answer changed nothing: no sync
        let mut app = app205(&[("a", "2026-12-16T10:00:00Z")]);
        let mut queued = None;
        on_rsvp_done(&mut app, &tx, &mut queued, "a", "accept", Err("workiq:x".into()));
        assert!(rx.try_recv().is_err() && queued.is_none() && !app.syncing);
    }
}


#[cfg(test)]
mod fixes_polish {
    use super::*;
    use super::fixes_205::{app205, hits_of};

    #[test]
    fn polish_the_short_feeds_sheet_shows_the_field_that_gets_the_keyboard() {
        // the reviewer's probe: 1280x720 at 250 %. Opening the sheet, Tab and a refused URL each
        // move the keyboard to a field: that field is shown whole and typing in it changes pixels
        let k = 2.5f32;
        let (_, _, pw, ph) = place_rect(None, (0, 0, 1280, 720 - (48.0 * k).round() as i32), (0, 0, 1280, 720), ((460.0 * k).round() as i32, (760.0 * k).round() as i32), (10.0 * k).round() as i32);
        let gfx = Gfx::new(false).unwrap();
        let pixels = |a: &App| gfx.render_offscreen(pw as u32, ph as u32, k * 96.0, &mut |g| { let mut f = Frame::new((-1.0, -1.0)); a.draw(g, &mut f); }).unwrap();
        let changed = |a: Vec<u8>, b: Vec<u8>| a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(x, y)| x != y).count();
        let shown_whole = |a: &App| hits_of(a).iter().any(|(r, x)| *x == Act::Focus(a.focus) && r.h >= 31.9 && r.y >= 0.0 && r.y + r.h <= a.h);
        for (feeds, error) in [(0, false), (0, true), (3, false), (3, true)] {
            let case = format!("{feeds} feeds, error {error}");
            let mut app = app205(&[]);
            app.now_override = Some(app.now());
            app.mica = false;
            app.w = pw as f32 / k;
            app.h = ph as f32 / k;
            app.st.ics_feeds = (0..feeds).map(|i| model::IcsFeed { id: format!("ics:sample{i}"), name: "example".into(), enabled: true, color_preset: "preset4".into(), ..Default::default() }).collect();
            let mut win = Win::new(HWND::default(), 240, false);
            let (tx, _rx) = std::sync::mpsc::channel();
            open_ics(&mut app);
            assert!(app.ics_short(), "{case}: a short sheet");
            assert!(app.focus == ui::Field::IcsUrl && shown_whole(&app), "{case}: the URL field is shown when the sheet opens");
            if error {
                app.ics.url = "bad".into();
                handle(Act::IcsSubmit, &mut app, &mut win, &tx);
                assert!(app.ics.error.is_some());
                // the error takes room from the fields: a click on what is left of the URL
                let hits = hits_of(&app);
                let (r, _) = hits.iter().find(|(_, x)| *x == Act::Focus(ui::Field::IcsUrl)).unwrap_or_else(|| panic!("{case}: the URL field is off screen"));
                let p = (r.x + r.w / 2.0, r.y + r.h / 2.0);
                let x = hit_at(&hits, p);
                handle(released(x.clone(), x).unwrap(), &mut app, &mut win, &tx);
                assert!(app.focus == ui::Field::IcsUrl && shown_whole(&app), "{case}: the URL field clicked under the error is shown whole");
                app.ics.url.clear();
            }
            let before = pixels(&app);
            field_mut(&mut app).unwrap().push_str("https://calendar.example/new.ics");
            assert!(changed(before, pixels(&app)) > 0, "{case}: typing the URL shows");
            ics_tab(&mut app);
            assert!(app.focus == ui::Field::IcsName && shown_whole(&app), "{case}: Tab shows the name field");
            let before = pixels(&app);
            field_mut(&mut app).unwrap().push_str("My New Calendar");
            assert!(changed(before, pixels(&app)) > 0, "{case}: typing the name shows");
            ics_tab(&mut app);
            assert!(app.focus == ui::Field::IcsUrl && shown_whole(&app), "{case}: Tab back shows the URL field");
        }
    }

    #[test]
    fn polish_the_short_feeds_sheet_keeps_a_wheel_scroll_while_typing() {
        // the keyboard moves the sheet just enough: a field already shown keeps the scroll, and
        // typing never brings back a sheet scrolled by the wheel
        let mut app = app205(&[]);
        app.h = 220.0;
        app.st.ics_feeds = (0..3).map(|i| model::IcsFeed { id: format!("ics:f{i}"), name: "f".into(), enabled: true, color_preset: "preset4".into(), ..Default::default() }).collect();
        open_ics(&mut app);
        let at_url = app.ics.scroll;
        ics_tab(&mut app);
        let at_name = app.ics.scroll;
        assert!(at_name >= at_url && at_name - at_url <= 42.0 + 0.5, "Tab scrolls one field at most: {at_url} then {at_name}");
        for _ in 0..30 { ics_wheel(&mut app, 120.0); }
        assert_eq!(app.ics.scroll, 0.0, "the wheel goes back to the top");
        field_mut(&mut app).unwrap().push_str("x");
        assert_eq!(app.ics.scroll, 0.0, "typing keeps the wheel's scroll");
    }

    #[test]
    fn polish_a_field_shown_by_the_keyboard_keeps_clear_of_the_scroll_lines() {
        // the lines that say the sheet scrolls on (above, below) are drawn on the edges of the
        // scrolled part: a field moved into view stops short of them
        for h in [175.0f32, 176.0, 180.0, 200.0, 220.0, 240.0, 260.0] {
            for feeds in 0..5 {
                for error in [false, true] {
                    let mut app = app205(&[]);
                    app.h = h;
                    app.st.ics_feeds = (0..feeds).map(|i| model::IcsFeed { id: format!("ics:f{i}"), name: "f".into(), enabled: true, color_preset: "preset4".into(), ..Default::default() }).collect();
                    open_ics(&mut app);
                    if error { app.ics.error = Some("not a feed".into()); app.ics_reveal_focus(); }
                    if !app.ics_short() { continue; }
                    let (top, bot) = (8.0 + 54.0, h - 8.0 - if error { 23.0 } else { 0.0 } - 50.0);
                    for step in 0..2 {
                        if step == 1 { ics_tab(&mut app); }
                        let (sc, max) = (app.ics.scroll, app.ics_scroll_max());
                        let case = format!("h {h}, {feeds} feeds, error {error}, {:?}, scroll {sc} of {max}", app.focus);
                        let hits = hits_of(&app);
                        let (r, _) = hits.iter().find(|(_, x)| *x == Act::Focus(app.focus)).unwrap_or_else(|| panic!("{case}: off screen"));
                        if bot - top < 32.0 { continue; }
                        assert!(r.h >= 31.9, "{case}: cut");
                        if bot - top < 36.0 { continue; }
                        assert!(sc < 0.5 || r.y >= top + 1.0, "{case}: under the top line ({} < {})", r.y, top + 1.0);
                        assert!(sc > max - 0.5 || r.y + r.h <= bot - 1.0, "{case}: under the bottom line ({} > {})", r.y + r.h, bot - 1.0);
                    }
                }
            }
        }
    }
}
