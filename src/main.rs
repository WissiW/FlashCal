#![windows_subsystem = "windows"]
//! FlashCal (Rust, no WebView): Win32 window + DirectComposition + Direct2D.
//!
//! Modes:
//!   FlashCalRs.exe                       tray flyout (Ctrl+Alt+C by default), live Work IQ MCP sync
//!   FlashCalRs.exe --background          started hidden (start with Windows)
//! Test modes, proof build only (cargo build --features proof), in a sandboxed LOCALAPPDATA:
//!   FlashCalRs.exe --snapshot out.png    offscreen render to PNG (no window), options below
//!   FlashCalRs.exe --bench out.json      real window placed off-screen, measures startup/RAM/frames
//!   FlashCalRs.exe --sync-once out.json  headless Work IQ MCP sync into %LocalAppData%\FlashCal-Rust
//! Options: --theme dark|light  --at "YYYY-MM-DD HH:MM"  --date YYYY-MM-DD  --view agenda
//!          --detail "<title part>"  --slots  --search "<q>"  --solid  --scale 2  --gpu  --cache <file>
//!   FlashCalRs.exe --run-offscreen 30   full app loop off-screen (no tray), quits after 30 s

mod cmdpal;
mod feeds;
mod gfx;
mod i18n;
mod i18n_gen;
mod i18n_zh;
mod ime;
mod ics;
mod notify;
mod layout;
mod links;
mod mcp;
mod model;
mod net;
mod palette;
#[cfg(feature = "proof")]
mod png;
#[cfg(feature = "proof")]
mod proof;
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

enum Ev { ShowReq(Option<(i32, i32)>, bool), Move(f32, f32), Leave, Down(f32, f32), Up(f32, f32), Wheel(f32), Char(u16), Key(u32, u32), Ime(ime::ImeEv), Deactivate, Tray(u32), Hotkey(i32), Timer(usize), Sync, Dpi(u32, Option<RECT>), Theme, Close, TaskbarCreated }

thread_local! {
    static QUEUE: RefCell<Vec<Ev>> = const { RefCell::new(Vec::new()) };
    /// 2.0.13: how many times place() sized the window (a DPI change of an older batch is stale)
    static PLACES: Cell<u32> = const { Cell::new(0) };
    static HAND: Cell<Cur> = const { Cell::new(Cur::Arrow) };
    /// the shortcut field is listening: Alt combinations arrive as WM_SYSKEYDOWN
    static CAPTURING: Cell<bool> = const { Cell::new(false) };
    /// 2.0.12: the focused text box's caret in client pixels (x, y, height), for the IME's
    /// candidate list
    static CARET_PX: Cell<Option<(i32, i32, i32)>> = const { Cell::new(None) };
}

/// The IME's candidate list (and its own composition window, for an IME that keeps one) at the
/// caret of the focused text box, below the line
unsafe fn ime_place(hwnd: HWND) {
    use windows::Win32::UI::Input::Ime::*;
    let Some((x, y, h)) = CARET_PX.with(|c| c.get()) else { return };
    let himc = unsafe { ImmGetContext(hwnd) };
    if himc.is_invalid() { return; }
    let cf = COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: POINT { x, y }, rcArea: RECT::default() };
    let cand = CANDIDATEFORM { dwIndex: 0, dwStyle: CFS_EXCLUDE, ptCurrentPos: POINT { x, y: y + h }, rcArea: RECT { left: x, top: y, right: x + 1, bottom: y + h } };
    unsafe {
        let _ = ImmSetCompositionWindow(himc, &cf);
        let _ = ImmSetCandidateWindow(himc, &cand);
        let _ = ImmReleaseContext(hwnd, himc);
    }
}

/// WM_IME_COMPOSITION as an event: the committed text, the text still composed, its cursor.
/// lParam 0 (Escape) clears the composition
unsafe fn ime_read(hwnd: HWND, flags: u32) -> ime::ImeEv {
    use windows::Win32::UI::Input::Ime::*;
    let himc = unsafe { ImmGetContext(hwnd) };
    let get = |k: IME_COMPOSITION_STRING| -> Option<String> {
        if himc.is_invalid() || flags & k.0 == 0 { return None; }
        let n = unsafe { ImmGetCompositionStringW(himc, k, None, 0) };
        if n < 0 { return None; }
        let mut buf = vec![0u16; (n as usize / 2).min(4096)];
        if !buf.is_empty() { unsafe { ImmGetCompositionStringW(himc, k, Some(buf.as_mut_ptr() as *mut _), (buf.len() * 2) as u32); } }
        Some(String::from_utf16_lossy(&buf))
    };
    let result = get(GCS_RESULTSTR);
    let comp = if flags == 0 { Some(String::new()) } else { get(GCS_COMPSTR) };
    let cursor = if !himc.is_invalid() && flags & GCS_CURSORPOS.0 != 0 { let c = unsafe { ImmGetCompositionStringW(himc, GCS_CURSORPOS, None, 0) }; (c >= 0).then_some(c as u32) } else { None };
    if !himc.is_invalid() { unsafe { let _ = ImmReleaseContext(hwnd, himc); } }
    ime::ImeEv::Comp { result, comp, cursor }
}

/// The IME on while a text box has the keyboard, off otherwise (shortcuts, arrows and Escape
/// then reach the flyout whatever keyboard is active); a composition left open is dropped
unsafe fn ime_enable(hwnd: HWND, on: bool, cancel: bool) {
    use windows::Win32::UI::Input::Ime::*;
    unsafe {
        if cancel {
            let himc = ImmGetContext(hwnd);
            if !himc.is_invalid() { let _ = ImmNotifyIME(himc, NI_COMPOSITIONSTR, CPS_CANCEL, 0); let _ = ImmReleaseContext(hwnd, himc); }
        }
        let _ = ImmAssociateContextEx(hwnd, HIMC::default(), if on { IACE_DEFAULT } else { 0 });
    }
}
/// Asks the IME to commit its composition now (CPS_COMPLETE) and returns the IME messages it sent
/// meanwhile, taken off the queue so they apply before the click that asked
unsafe fn ime_complete(hwnd: HWND) -> Vec<ime::ImeEv> {
    use windows::Win32::UI::Input::Ime::*;
    unsafe {
        let himc = ImmGetContext(hwnd);
        if himc.is_invalid() { return vec![]; }
        let _ = ImmNotifyIME(himc, NI_COMPOSITIONSTR, CPS_COMPLETE, 0);
        let _ = ImmReleaseContext(hwnd, himc);
    }
    QUEUE.with(|q| {
        let mut out = vec![];
        q.borrow_mut().retain(|e| if let Ev::Ime(x) = e { out.push(x.clone()); false } else { true });
        out
    })
}
/// Drops what the IME is still composing (its text was kept as shown)
unsafe fn ime_cancel(hwnd: HWND) {
    use windows::Win32::UI::Input::Ime::*;
    unsafe {
        let himc = ImmGetContext(hwnd);
        if himc.is_invalid() { return; }
        let _ = ImmNotifyIME(himc, NI_COMPOSITIONSTR, CPS_CANCEL, 0);
        let _ = ImmReleaseContext(hwnd, himc);
    }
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
            // 2.0.12: the flyout draws the text being composed itself (ime.rs)
            WM_IME_SETCONTEXT => DefWindowProcW(hwnd, msg, wp, LPARAM(lp.0 & !(0x8000_0000u32 as isize))),
            WM_IME_STARTCOMPOSITION => { ime_place(hwnd); push(Ev::Ime(ime::ImeEv::Start)); LRESULT(0) }
            WM_IME_COMPOSITION => { let e = ime_read(hwnd, lp.0 as u32); ime_place(hwnd); push(Ev::Ime(e)); LRESULT(0) }
            WM_IME_ENDCOMPOSITION => { push(Ev::Ime(ime::ImeEv::End)); LRESULT(0) }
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
                let c = match HAND.with(|h| h.get()) { Cur::Hand => IDC_HAND, Cur::Move => IDC_SIZEALL, Cur::Arrow => IDC_ARROW };
                SetCursor(LoadCursorW(None, c).ok());
                LRESULT(1)
            }
            WM_CLOSE => { push(Ev::Close); LRESULT(0) }
            WM_DESTROY => { PostQuitMessage(0); LRESULT(0) }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

struct Opts { backdrop: bool, pop: Option<String>, lang: Option<String>, background: bool, run_for: Option<u64>, gpu: bool, theme: Option<String>, at: Option<String>, date: Option<String>, view: Option<String>, detail: Option<String>, slots: bool, search: Option<String>, solid: bool,
    #[cfg(feature = "proof")] p: proof::ProofOpts }

impl Opts {
    /// a self-test or bench run (proof build): its own window class, no single-instance lock
    fn proof_window(&self) -> bool {
        #[cfg(feature = "proof")] { self.p.selftest.is_some() || self.p.bench.is_some() }
        #[cfg(not(feature = "proof"))] { false }
    }
}

fn opts() -> Opts {
    let a: Vec<String> = std::env::args().collect();
    let get = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1).cloned());
    Opts {
        background: a.iter().any(|x| x == "--background"),
        pop: get("--pop"),
        backdrop: a.iter().any(|x| x == "--backdrop"),
        lang: get("--lang"),
        run_for: get("--run-offscreen").and_then(|v| v.parse().ok()),
        gpu: a.iter().any(|x| x == "--gpu") || std::env::var("FCR_GPU").is_ok(),
        theme: get("--theme"), at: get("--at"),
        date: get("--date"), view: get("--view"), detail: get("--detail"), slots: a.iter().any(|x| x == "--slots"), search: get("--search"),
        solid: a.iter().any(|x| x == "--solid"),
        #[cfg(feature = "proof")] p: proof::ProofOpts::parse(&a),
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
#[cfg(feature = "proof")]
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
    // 2.0.7 answer ring: FCR_SNAP_RSVP=accept|tentativelyAccept|decline draws the detail sheet's
    // meeting waiting for that answer (ring shown); FCR_SNAP_REDUCED=1 as with animations off
    #[cfg(feature = "proof")]
    {
        if let (Ok(v), Some(i)) = (std::env::var("FCR_SNAP_RSVP"), app.detail) {
            let verb = ["accept", "tentativelyAccept", "decline"].into_iter().find(|x| *x == v).unwrap_or("accept");
            let k = app.ek(i);
            app.rsvp_begin(k, verb, Instant::now() - std::time::Duration::from_secs(1), 1);
        }
        app.reduce_motion = std::env::var("FCR_SNAP_REDUCED").is_ok();
        // 2.0.12: a settings dropdown open (1 language, 2 reminders) for the review pictures
        if let Ok(m) = std::env::var("FCR_SNAP_MENU") { app.menu = m.parse().unwrap_or(0); }
        // 2.0.13: the header tooltip (drag, pin, refresh, settings, calendars, slots) and a
        // shortcut taken by another app, for the review pictures
        if let Ok(t) = std::env::var("FCR_SNAP_TIP") { app.tip = match t.as_str() { "pin" => Some(Act::Pin), "refresh" => Some(Act::Refresh), "settings" => Some(Act::Settings), "calendars" => Some(Act::Calendars), "slots" => Some(Act::FreeSlots), _ => Some(Act::BeginDrag) }; }
        if std::env::var("FCR_SNAP_NOKEY").is_ok() { app.hotkey_ok = false; }
    }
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
    /// 2.0.13: how the flyout was last hidden (the first click-away hide explains the way back)
    hid_by: HideBy,
    /// 2.0.13: the header element under the pointer, its tooltip shown after a rest (timer 8)
    tip_at: Option<Act>,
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
    /// 2.0.8: the answer ring of the last frame: in its own surface (`ring`), drawn in the frame
    /// (`ring_inline`), and the ring phase the frame was drawn for (ui::App::ring_phase)
    ring: Option<ui::RingSpec>,
    ring_inline: bool,
    ring_phase: u64,
}

impl Win {
    fn new(hwnd: HWND, dpi: u32, want_gpu: bool) -> Win {
        Win { hid_by: HideBy::Toggle, tip_at: None, hwnd, dpi, gpu: None, want_gpu, anchor: None, layered: std::env::var("FCR_IMMEDIATE").is_err(), visible: false, hidden_at: Instant::now(), deact_hide: None, layout_sig: 0, fails: 0, hidden_wall: None, last_frame: Instant::now(),
            mouse: (-1.0, -1.0), hits: vec![], base_hits: vec![], content_hits: vec![], base_key: 0, content_key: 0, s0: 0.0, win_h: 0.0, top: 0.0, content_h: 0.0, view_h: 0.0,
            dirty: true, animating: false, immediate_last: false, resize_pending: None, layered_hits: None, ring: None, ring_inline: false, ring_phase: 0 }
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
        self.ring = None;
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
        // 2.0.13 hand check: moved from a monitor of another scale, the window got WM_DPICHANGED
        // inside SetWindowPos with a rect scaled once more (a gigantic first reopen when
        // replayed); the size above is already the target monitor's, so no queued DPI change
        // is kept, and one still in the current batch is older than this place (dpi_stale)
        QUEUE.with(|q| take_queued_dpi(&mut q.borrow_mut()));
        PLACES.with(|p| p.set(p.get().wrapping_add(1)));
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

/// After a scale or size change: the layout follows the client area the window really got, the
/// swap chain is resized at the next frame and the cached layers are drawn again
fn follow_client(hwnd: HWND, win: &mut Win, app: &mut App) {
    let k = win.dpi as f32 / 96.0;
    let mut cr = RECT::default();
    let (pw, ph) = if unsafe { GetClientRect(hwnd, &mut cr) }.is_ok() && cr.right > 0 && cr.bottom > 0 {
        app.w = layout_len(cr.right, k, app.w); app.h = layout_len(cr.bottom, k, app.h);
        (cr.right as u32, cr.bottom as u32)
    } else { ((app.w * k).round() as u32, (app.h * k).round() as u32) };
    if let Some(gp) = win.gpu.as_mut() { gp.g.unbind(); win.resize_pending = Some((pw, ph)); }
    win.base_key = 0; win.content_key = 0;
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

/// The caret of the last frame in client pixels (the IME's candidate list goes there)
fn caret_px(c: Option<(f32, f32)>, dpi: f32) {
    let k = dpi / 96.0;
    CARET_PX.with(|p| p.set(c.map(|(x, y)| ((x * k).round() as i32, (y * k).round() as i32, (14.0 * k).round() as i32))));
}

fn render(w: &mut Win, app: &mut App) -> f64 {
    let t0 = Instant::now();
    #[cfg(feature = "proof")]
    DRAWN[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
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
    // the ring phase this frame is drawn for, read before drawing: a ring that appears while it
    // is drawn makes the next tick a full frame, never a missed one
    w.ring_phase = app.ring_phase(Instant::now());
    if !w.layered || app.overlay_active() {
        // one immediate pass (sheet, popover, toast are modal and short)
        let mut f = Frame::new(w.mouse);
        drawn_ok &= g.bind_swap(t, dpi).is_ok();
        g.begin();
        app.draw(g, &mut f);
        if g.end().is_err() { g.unbind(); drawn_ok = false; }
        unsafe { drawn_ok &= t.swap.Present(1, DXGI_PRESENT(0)).is_ok(); }
        caret_px(f.caret, dpi);
        // 2.0.8: the answer ring goes to its own surface on top (or away)
        let spec = f.ring;
        drawn_ok &= g.set_ring(t, dpi, spec.map(|s| (s.x, s.y)), ui::RING_BOX, &mut |g, dx, dy| if let Some(s) = spec { app.draw_ring(g, dx, dy, s.c, s.t0) }).is_ok();
        w.ring = spec;
        w.ring_inline = f.ring_inline;
        drawn_ok &= hide_step(&mut w.immediate_last, &mut || g.hide_layers(t).is_ok());
        w.hits = f.hits;
        w.layered_hits = None;
        w.content_h = f.content_h;
        w.view_h = f.view_h;
        animating |= f.animating;
        w.base_key = 0;
        w.content_key = 0;
    } else {
        drawn_ok &= g.set_ring(t, dpi, None, ui::RING_BOX, &mut |_, _, _| {}).is_ok();
        w.ring = None;
        w.ring_inline = false;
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
            caret_px(f.caret, dpi);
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
    let cur = cursor_for(w.hits.iter().rev().find(|(r, _)| r.has(w.mouse.0, w.mouse.1)).map(|(_, a)| a));
    HAND.with(|h| h.set(cur));
    cpu
}
use windows::Win32::Graphics::Dxgi::DXGI_PRESENT;

/// proof builds: full frames and ring turns drawn (logged when an offscreen run ends)
#[cfg(feature = "proof")]
static DRAWN: [std::sync::atomic::AtomicU64; 2] = [std::sync::atomic::AtomicU64::new(0), std::sync::atomic::AtomicU64::new(0)];
/// 2.0.8: one turn of the answer ring: only its own surface is drawn and composed
fn ring_turn(w: &mut Win, app: &App) {
    let dpi = w.dpi as f32;
    let (Some(s), Some(Gpu { g, t })) = (w.ring, w.gpu.as_mut()) else { return };
    #[cfg(feature = "proof")]
    DRAWN[1].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if g.set_ring(t, dpi, Some((s.x, s.y)), ui::RING_BOX, &mut |g, dx, dy| app.draw_ring(g, dx, dy, s.c, s.t0)).is_err() { w.dirty = true; }
}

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
    if !offscreen { app.reduce_motion = !client_area_animation(); }
    if offscreen { app.initial_scroll(); }
    else if fresh_on_show(w.visible, hidden, Local::now()) { app.reopen_fresh(); }
    w.last_frame = Instant::now();
    render(w, app);
    unsafe {
        let _ = ShowWindow(w.hwnd, if activate { SW_SHOW } else { SW_SHOWNOACTIVATE });
        if activate { let _ = SetForegroundWindow(w.hwnd); }
    }
    w.visible = true;
    mcp::UI_VISIBLE.store(true, std::sync::atomic::Ordering::SeqCst);
}
/// Windows' "Animation effects" setting (Settings > Accessibility > Visual effects); on when unknown
fn client_area_animation() -> bool {
    let mut on = windows::core::BOOL(1);
    let ok = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut windows::core::BOOL as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }.is_ok();
    !ok || on.as_bool()
}
/// 2.0.8: what a tick of the ring timer redraws
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tick { Full, Ring, Nothing }
/// Full frame only when a ring appeared or went since the last frame (its phase) or when the
/// last frame drew it in place; else only the ring's own surface turns, or nothing (a static
/// mark with animations off)
fn ring_tick(phase_now: u64, phase_drawn: u64, live: bool, inline: bool) -> Tick {
    if phase_now != phase_drawn || inline { Tick::Full } else if live { Tick::Ring } else { Tick::Nothing }
}
/// 2.0.7: the timer that turns the answer ring, in ms (None: stopped). It runs only while a
/// ring can be seen (2.0.9: the detail sheet of a meeting whose answer is on its way, App::
/// ring_on_screen) and the flyout is on screen; with Windows animations off, one slow tick is
/// enough to show the static mark.
fn spin_timer_ms(pending: bool, visible: bool, reduce_motion: bool) -> Option<u32> {
    if !pending || !visible { None } else if reduce_motion { Some(250) } else { Some(SPIN_TICK_MS) }
}
/// about 30 frames a second: a calm turn at a fraction of the CPU of a frame per refresh
const SPIN_TICK_MS: u32 = 33;
/// 2.0.7: the flyout just came on screen: start Work IQ now (no request), so a click a second
/// later does not wait for it. Never for offscreen runs, never without Work IQ (ICS only).
fn warm_on_show(was_visible: bool, visible: bool, offscreen: bool, has_workiq: bool) -> bool { !was_visible && visible && !offscreen && has_workiq }
/// A launch that lands right after a click-away hide is the same click (no bounce)
fn show_is_bounce(w: &Win, from_click: bool) -> bool { !w.visible && from_click && w.deact_hide.map(|t| t.elapsed().as_millis() < 600).unwrap_or(false) }

/// The global shortcut: hides a visible flyout, else opens it above the pinned taskbar icon
fn on_hotkey(win: &mut Win, app: &mut App) {
    if win.visible { hide_and_trim(win); win.hid_by = HideBy::Toggle; }
    else {
        win.anchor = taskbar::cached().or(app.st.last_anchor);
        show(win, app, true, false);
        taskbar::refresh_async();
    }
}

fn hide(w: &mut Win) {
    unsafe { let _ = ShowWindow(w.hwnd, SW_HIDE); }
    w.visible = false;
    mcp::UI_VISIBLE.store(false, std::sync::atomic::Ordering::SeqCst);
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
/// rest of the pointer before a header tooltip shows (Windows' own tooltips wait about 500 ms)
const TIP_DELAY_MS: u32 = 600;

/// window class other processes look for (second launch, quit); sandboxed runs get their own
fn tray_class() -> String { match notify::sandbox() { Some(n) => format!("FlashCalRsSandbox_{n}"), None => "FlashCalRsFlyout".into() } }
/// NUL-terminated UTF-16 for Win32 string arguments (gfx::wide has no terminator)
fn wz(s: &str) -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() }

fn main() {
    // 2.0.11: the helper that draws the out-of-office emoji once per display scale (no window)
    { let a: Vec<String> = std::env::args().collect(); if a.iter().any(|x| x == "--emoji-cache") { std::process::exit(gfx::emoji_cache_main(&a)); } }
    let o = opts();
    // Command Palette contract (v1): read-only, no window, and deliberately BEFORE the
    // single-instance lock. A second launch with --cmdpal-json must never pop the flyout, and
    // must never be swallowed by the running instance: it answers on stdout and exits.
    {
        let a: Vec<String> = std::env::args().collect();
        let say = |s: &str| { use std::io::Write; let mut o = std::io::stdout().lock(); let _ = writeln!(o, "{s}"); let _ = o.flush(); };
        if cmdpal::is_contract_query(&a) || cmdpal::join_request(&a).is_some() || a.iter().any(|x| x == "--cmdpal-join") {
            // nothing written: no settings (a first-run import stays in memory), no cache, no log
            model::NO_SAVE.store(true, std::sync::atomic::Ordering::SeqCst);
            model::set_quiet(true);
        }
        if cmdpal::is_contract_query(&a) {
            say(&cmdpal::json_from_disk(chrono::Local::now()));
            std::process::exit(0);
        }
        if a.iter().any(|x| x == "--cmdpal-join") {
            // only a cached event id; what opens is that event's Join-button target, nothing else
            let id = cmdpal::join_request(&a).unwrap_or_default();
            let (mut cache, _src) = model::load_cache();
            cache.finalize();
            let d = cmdpal::validate_join(&cache, &id);
            let opened = match &d {
                cmdpal::JoinDecision::Allowed { target, .. } => { let _com = util::Com::sta(); open_url(target) }
                _ => false,
            };
            let (code, reply) = cmdpal::join_reply(&d, opened);
            say(&reply.to_string());
            std::process::exit(code);
        }
    }
    #[cfg(feature = "proof")]
    {
        // diagnostic modes read the settings but never write them (a first-run import included)
        let p = &o.p;
        if p.selftest.is_some() || p.bench.is_some() || p.snapshot.is_some() || p.dump.is_some() { model::NO_SAVE.store(true, std::sync::atomic::Ordering::SeqCst); }
        // and they run in a sandboxed data folder only (they leave test files where they run)
        let writes = p.selftest.is_some() || p.bench.is_some() || p.snapshot.is_some() || p.sync_once.is_some() || p.recovery.is_some();
        if writes && !proof::sandboxed(std::env::var_os("LOCALAPPDATA").as_deref().map(std::path::Path::new), proof::known_local().as_deref()) {
            // nothing written, not even the log: the data folder is the user's
            eprintln!("refused: point LOCALAPPDATA at a sandbox folder first");
            std::process::exit(3);
        }
        if let Some(out) = p.dump.clone() { proof::dump_layout(&o, &out); return; }
        let a: Vec<String> = std::env::args().collect();
        if let Some(i) = a.iter().position(|x| x == "--ics-dump") { proof::ics_dump(&a[i + 1..]); return; }
        if let Some(i) = a.iter().position(|x| x == "--ics-probe") { proof::ics_probe(&a[i + 1], &a[i + 2]); return; }
    }
    // the UI thread's apartment, explicit and held for the whole run: toasts (WinRT), WIC and
    // shell links all run on it
    let _com = util::Com::sta();
    #[cfg(feature = "proof")]
    if let Some(out) = o.p.recovery.clone() { proof::test_recovery(&out); return; }
    unsafe { let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2); }
    #[cfg(feature = "proof")]
    {
        if let Some(p) = o.p.snapshot.clone() { proof::snapshot(&p, &o); return; }
        if let Some(p) = o.p.sync_once.clone() { proof::sync_once(&p); return; }
    }
    #[cfg(feature = "proof")]
    let t_main = since_process_start_ms();
    // single instance (normal mode): a second launch just opens the running flyout
    let _instance = if !o.proof_window() && o.run_for.is_none() {
        // v1.3's mutex name: 1.3 and 2.0 never run together (the zip-over upgrade, a rollback)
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
        // benches and self-tests use their own, so a second launch never talks to a test window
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
        // 2.0.8: the answer ring turns in its own surface (gfx::set_ring), not by redrawing all
        app.ring_split = true;
        app.has_workiq = mcp::resolve_exe(&st).is_some();
        apply_overrides(&mut app, &o);

        #[cfg(feature = "proof")]
        {
            if let Some(out) = o.p.selftest.clone() {
                win.dpi = dpi;
                proof::run_selftest(&mut win, &mut app, &out);
                return;
            }
            if let Some(out) = o.p.bench.clone() {
                proof::run_bench(&mut win, &mut app, &out, t_main, t_data, t_gfx);
                return;
            }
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
        app.hotkey_ok = hk_ok;
        if !hk_ok { let m = app.tr.s.shortcut_conflict; app.toast(m); }
        // v1.3 start: the AUMID key and the start-with-Windows entry follow the settings. The
        // sandboxed packaging test does it too (its registry writes are redirected). Before the
        // shortcut notification below: Windows drops one sent before the AUMID exists (2.0.14)
        if !offscreen || notify::sandbox().is_some() {
            notify::register_aumid();
            // 2.0.10: where the Command Palette extension finds this exe (only when it moved)
            match notify::note_install_path() {
                Ok(true) => model::log("[ui] install folder noted for the Command Palette"),
                Ok(false) => {}
                Err(e) => model::log(&format!("[ui] install folder not noted ({e})")),
            }
            let ok = notify::apply_autostart(app.st.auto_start);
            model::log(&format!("[ui] start with Windows {} ({})", if app.st.auto_start { "on" } else { "off" }, if ok { "applied" } else { "registry refused" }));
        }
        // 2.0.13 (issue #2): the in-flyout message is lost when the flyout starts hidden (start
        // with Windows): a shortcut taken by another app is said once in a notification too
        if !offscreen {
            let before = app.st.hotkey_warned.clone();
            let chord = app.st.rust_hotkey.clone();
            if hotkey_warning_due(&mut app.st, &chord, hk_ok) {
                let (title, body) = hotkey_taken_text(&app.tr, &chord);
                let said = say_once(&mut nid, tray_ok, &title, &body, None);
                note_hotkey_warned(&mut app.st, &chord, said);
                model::log(&format!("[ui] shortcut taken: {}", said.log()));
            }
            if app.st.hotkey_warned != before { settings_changed(&mut app, &worker); }
        }
        model::log(&format!("[ui] first frame {:.0}ms after process start (data {:.0}ms, gfx {:.0}ms)", since_process_start_ms(), t_data, t_gfx));
        let mut down: Option<Option<Act>> = None;
        // 2.0.7: the last loop's visibility (warm-up on show) and the ring timer's state
        let mut was_visible = win.visible;
        let mut spin_on: Option<u32> = None;
        let mut notified: std::collections::HashSet<String> = std::collections::HashSet::new();
        if !offscreen { SetTimer(Some(hwnd), 6, 30_000, None); }
        // 2.0.12: the out-of-office emoji of this display scale are made in the background (once
        // per machine and scale), not by the first frame that needs them
        if !offscreen { gfx::emoji_warm_up((win.dpi as f32 * 100.0 / 96.0).round() as u32); }
        let mut msg = MSG::default();
        // 2.0.12: half of a character typed as two UTF-16 units; the text box the IME types into
        // (a value no box has, so the first loop turns the IME off until a box takes the keyboard)
        let mut hi16: Option<u16> = None;
        let mut ime_tgt: Option<Option<ui::Field>> = None;
        'outer: loop {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT { break 'outer; }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if app.quit { break 'outer; }
            // at most the last DPI change of a batch is applied (2.0.13 review)
            let evs: Vec<Ev> = last_dpi_only(QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut())));
            // a DPI change left in this batch after a drop is older than the drop, and one left
            // after a show is older than the size place() gave (2.0.13 hand check)
            let mut dropped = false;
            let places0 = place_gen();
            for ev in evs {
                // the ring timer redraws the frame only when it must (ring_tick)
                if !matches!(ev, Ev::Timer(7)) { win.dirty = true; }
                match ev {
                    Ev::Move(x, y) => {
                        if win.mouse.0 < 0.0 { let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 }; let _ = TrackMouseEvent(&mut tme); }
                        let k = win.dpi as f32 / 96.0; win.mouse = (x / k, y / k);
                        // 2.0.13: a tooltip once the pointer rests on the handle or a header button
                        let under = if win.visible { header_tip_act(&win.hits, win.mouse, app.tips_blocked()) } else { None };
                        if under != win.tip_at {
                            win.tip_at = under;
                            app.tip = None;
                            if win.tip_at.is_some() && !offscreen { SetTimer(Some(hwnd), 8, TIP_DELAY_MS, None); }
                        }
                    }
                    Ev::Leave => { win.mouse = (-1.0, -1.0); win.tip_at = None; app.tip = None; }
                    Ev::Down(x, y) => {
                        tip_press(&mut win.tip_at, &mut app.tip);
                        let _ = KillTimer(Some(hwnd), 8);
                        let k = win.dpi as f32 / 96.0;
                        let p = (x / k, y / k);
                        if starts_drag(offscreen, win.hits.iter().rev().find(|(r, _)| r.has(p.0, p.1)).map(|(_, a)| a), GetKeyState(VK_LBUTTON.0 as i32) < 0) {
                            // the modal move loop runs inside SendMessage and returns when the drag ends
                            let before = window_pos(hwnd);
                            let _ = ReleaseCapture();
                            let _ = SendMessageW(hwnd, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(LPARAM(0)));
                            // 2.0.13 review: the DPI changes queued at each monitor crossing carry
                            // crossing places; they are dropped and the window settles once, at the
                            // place it was dropped, with the scale it really has now
                            let crossed = QUEUE.with(|q| take_queued_dpi(&mut q.borrow_mut()));
                            let now_dpi = match GetDpiForWindow(hwnd) { 0 => win.dpi, d => d };
                            dropped = true;
                            let mut wr = RECT::default();
                            if (crossed > 0 || now_dpi != win.dpi) && GetWindowRect(hwnd, &mut wr).is_ok() {
                                let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
                                let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi);
                                let wk = mi.rcWork;
                                let want = (app.st.window_width.unwrap_or(460) as f32, app.st.window_height.unwrap_or(760) as f32);
                                if let Some(((x, y, w, h), (lw, lh))) = drop_settle(win.dpi, now_dpi, (wr.left, wr.top, wr.right - wr.left, wr.bottom - wr.top), want, (wk.left, wk.top, wk.right, wk.bottom)) {
                                    settle_rect(hwnd, (x, y, w, h));
                                    win.dpi = now_dpi;
                                    app.w = lw; app.h = lh;
                                    follow_client(hwnd, &mut win, &mut app);
                                }
                                model::log(&format!("[ui] dropped across monitors: {crossed} scale change(s) skipped, scale {now_dpi}"));
                            }
                            if let (Some(b), Some(a)) = (before, window_pos(hwnd)) { if after_drag(&mut app, b, a) { settings_changed(&mut app, &worker); } }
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
                        // a character outside the BMP comes in two halves; an IME result already
                        // inserted is never inserted again (ime.rs)
                        let Some(ch) = utf16_feed(&mut hi16, c) else { continue };
                        type_char(&mut app, ch);
                    }
                    Ev::Ime(e) => ime_event(&mut app, win.visible, e),
                    Ev::Key(vk, mods) => {
                        let ctrl = mods & 2 != 0;
                        // a key the IME took, or any key while a composition is open (Enter picks,
                        // Escape cancels): never the form's Enter or the flyout's Escape
                        if app.ime.owns_key(vk) && app.ime_target().is_some() { continue; }
                        if app.capturing_hotkey {
                            if vk == VK_ESCAPE.0 as u32 { app.capturing_hotkey = false; continue; }
                            if let Some(combo) = capture_chord(vk, mods) {
                                match rebind_hotkey(hwnd, &mut owned, &combo) {
                                    true => {
                                        app.hotkey_ok = true;
                                        app.st.hotkey_warned.clear();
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
                                else if !app.pinned { hide_and_trim(&mut win); win.hid_by = HideBy::Escape; }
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
                    Ev::Deactivate => { down = None; if !offscreen && !app.pinned && win.visible && app.pop != ui::Pop::Create && app.pop != ui::Pop::Ics { app.detail = None; app.slots_open = false; app.pop = ui::Pop::None; app.menu = 0; app.search_focus = false; app.capturing_hotkey = false; hide_and_trim(&mut win); win.hid_by = HideBy::ClickAway; win.deact_hide = Some(Instant::now()); } }
                    Ev::Tray(m) => {
                        if m == WM_LBUTTONUP {
                            // the bounce guard of a click-away hide only, as for a pinned launch: a
                            // first click right after start or a shortcut hide is not ignored
                            if win.visible { hide_and_trim(&mut win); win.hid_by = HideBy::Toggle; } else if !show_is_bounce(&win, true) {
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
                            ReqDo::Hide => { hide_and_trim(&mut win); win.hid_by = HideBy::Toggle; }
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
                    Ev::Hotkey(_) => on_hotkey(&mut win, &mut app),
                    Ev::Timer(id) => {
                        if id == 4 && quit_at.map(|q| Instant::now() > q).unwrap_or(false) { break 'outer; }
                        // a lost wake: the answers waiting in the inbox are read anyway
                        if id == 4 && !inbox.lock().unwrap().is_empty() { push(Ev::Sync); }
                        if id == 4 && app.busy_watchdog(Instant::now()) { let m = app.tr.x.workiq_failed; app.toast(m); }
                        // an answer with no reply in 30 s says "still waiting" once and keeps its buttons
                        // locked; with no result in 10 min (BUSY_LIMIT) they come back, "not confirmed"
                        if id == 4 { if let Some(m) = rsvp_watchdog_tick(&mut app, Instant::now()) { model::log(if m == app.tr.x.rsvp_still_waiting { "[ui] an answer got no reply in 30 s: still waiting" } else { "[ui] an answer got no reply in 10 min: its buttons are free again" }); } }
                        if id == 4 && !tray_ok { nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP; tray_ok = Shell_NotifyIconW(NIM_ADD, &nid).as_bool(); if tray_ok { model::log("[ui] tray icon added"); } }
                        if id == 4 && !win.visible && win.gpu.is_some() && win.hidden_at.elapsed().as_secs() >= RELEASE_AFTER_S { win.release_gpu(); model::log("[ui] hidden 60 s: graphics released"); }
                        if id == 2 { request_sync(&mut app, &worker, mcp::Trigger::Timer, &mut queued); }
                        if id == 1 { set_tip(&mut nid, &app, &mut tip_now, !offscreen); }
                        if id == 6 { check_reminders(&app, &mut notified, hwnd, &mut nid); }
                        if id == 3 { if !app.search_focus { let _ = KillTimer(Some(hwnd), 3); } }
                        if id == 8 { let _ = KillTimer(Some(hwnd), 8); if let Some(a) = tip_due(win.visible, win.tip_at.clone(), app.tips_blocked()) { app.tip = Some(a); } }
                        if id == 7 && win.visible {
                            match ring_tick(app.ring_phase(Instant::now()), win.ring_phase, win.ring.is_some(), win.ring_inline) {
                                Tick::Full => win.dirty = true,
                                Tick::Ring => ring_turn(&mut win, &app),
                                Tick::Nothing => {}
                            }
                        }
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
                                mcp::Msg::RsvpDone(id, verb, seq, r) => on_rsvp_done(&mut app, &worker, &mut queued, &id, &verb, seq, r),
                            }
                        }
                        if any { set_tip(&mut nid, &app, &mut tip_now, !offscreen); }
                    }
                    Ev::Dpi(_, _) if dpi_stale(dropped, places0) => {}
                    Ev::Dpi(d, rect) => {
                        win.dpi = d;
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
                        follow_client(hwnd, &mut win, &mut app);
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
            // 2.0.12: the IME follows the text box that has the keyboard
            // (none while hidden: a hidden flyout's composition is cancelled)
            let tgt = if win.visible { app.ime_target() } else { None };
            if ime_tgt != Some(tgt) { ime_enable(hwnd, tgt.is_some(), app.ime.composing); app.ime.reset(); ime_tgt = Some(tgt); }
            if app.search_focus { SetTimer(Some(hwnd), 3, 530, None); }
            // the flyout just opened: Work IQ starts now, so an answer clicked a moment later
            // does not wait for it (it still closes once hidden, mcp::keep_child)
            if warm_on_show(was_visible, win.visible, offscreen, app.has_workiq) { let _ = worker.send(mcp::Cmd::Warm); }
            // 2.0.13 (issue #2): the first hide by a click outside or Escape says how to come back
            if was_visible && !win.visible && reopen_hint_due(&app.st, win.hid_by, offscreen) {
                let key = owned.as_ref().map(|_| app.st.rust_hotkey.clone());
                let (title, body) = reopen_hint_text(&app.tr, key.as_deref());
                let said = say_once(&mut nid, tray_ok, &title, &body, Some((app.tr.x.taskbar_settings, "ms-settings:taskbar")));
                note_reopen_hint(&mut app.st, said);
                if app.st.reopen_hint_shown { settings_changed(&mut app, &worker); }
                model::log(&format!("[ui] first hide by a {}: how to reopen {}", if win.hid_by == HideBy::Escape { "key" } else { "click outside" }, said.log()));
            }
            if !win.visible && win.tip_at.is_some() { win.tip_at = None; app.tip = None; }
            was_visible = win.visible;
            // the answer ring turns only while it can be seen (timer 7); it starts again when the
            // sheet of a meeting whose answer still waits opens again
            let spin = spin_timer_ms(app.ring_on_screen(), win.visible, app.reduce_motion);
            if spin != spin_on {
                match spin { Some(ms) => { SetTimer(Some(hwnd), 7, ms, None); } None => { let _ = KillTimer(Some(hwnd), 7); } }
                spin_on = spin;
            }
            if win.visible && (win.dirty || win.animating) { render(&mut win, &mut app); }
            else if QUEUE.with(|q| q.borrow().is_empty()) { let _ = WaitMessage(); }
        }
        #[cfg(feature = "proof")]
        if offscreen { model::log(&format!("[proof] frames {} ring turns {}", DRAWN[0].load(std::sync::atomic::Ordering::Relaxed), DRAWN[1].load(std::sync::atomic::Ordering::Relaxed))); }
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

/// A press that starts the window move loop: on the header, pinned or not (2.0.13)
/// The left button must still be down: a quick click handled after it went up would start a
/// move loop that follows the cursor with no button held
fn starts_drag(offscreen: bool, act: Option<&Act>, button_down: bool) -> bool { !offscreen && button_down && matches!(act, Some(Act::BeginDrag)) }
#[derive(Clone, Copy, PartialEq, Debug)]
enum Cur { Arrow, Hand, Move }
/// The cursor over an action: the four arrows on the drag handle, the hand on a button
fn cursor_for(act: Option<&Act>) -> Cur { match act { Some(Act::BeginDrag) => Cur::Move, Some(Act::CloseOverlay | Act::Swallow) | None => Cur::Arrow, Some(_) => Cur::Hand } }
/// After the move loop: a flyout that moved stays where it was put (pinned, as v1.3's detached
/// window), its place saved. A press with no move leaves an unpinned flyout as it was. True
/// when the settings changed
fn after_drag(app: &mut App, before: (i32, i32), after: (i32, i32)) -> bool {
    if !app.pinned && before == after { return false; }
    if !app.pinned { app.pinned = true; app.st.is_pinned = true; model::log("[ui] moved by its header: pinned"); }
    app.st.detached_left = Some(after.0);
    app.st.detached_top = Some(after.1);
    true
}
/// One batch of events applies at most its last DPI change: an earlier one carries a rect
/// suggested for a place the window has already left, and replaying two of them (out to a
/// monitor of another scale and back) made each move re-trigger the other (2.0.13 review)
fn last_dpi_only(evs: Vec<Ev>) -> Vec<Ev> {
    let Some(last) = evs.iter().rposition(|e| matches!(e, Ev::Dpi(..))) else { return evs };
    evs.into_iter().enumerate().filter(|(i, e)| *i == last || !matches!(e, Ev::Dpi(..))).map(|(_, e)| e).collect()
}
/// After the move loop: the DPI changes queued while it ran are dropped (their suggested rects
/// are the crossing places, not the drop place); returns how many
fn take_queued_dpi(q: &mut Vec<Ev>) -> usize {
    let n = q.len();
    q.retain(|e| !matches!(e, Ev::Dpi(..)));
    n - q.len()
}
/// The drop's one resize: its size is already the scale the window has, so a DPI change it
/// causes is not replayed (2.0.13 hand check, as in place())
fn settle_rect(hwnd: HWND, (x, y, w, h): (i32, i32, i32, i32)) {
    unsafe { let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE); }
    QUEUE.with(|q| take_queued_dpi(&mut q.borrow_mut()));
}
fn place_gen() -> u32 { PLACES.with(|p| p.get()) }
/// Is a DPI change of the current batch older than the window's size? Yes after a drop (the
/// window settled at the drop) or after a place() run since the batch began (a show)
fn dpi_stale(dropped: bool, gen0: u32) -> bool { dropped || place_gen() != gen0 }
/// The window after a drop that crossed monitor scales: the size of the scale it now has (cut
/// to the work area of the monitor it was dropped on), at the dropped place kept inside that
/// work area. None when the scale and the size are already right (out and back, or no crossing)
fn drop_settle(old_dpi: u32, now_dpi: u32, (x, y, w, h): (i32, i32, i32, i32), want: (f32, f32), work: (i32, i32, i32, i32)) -> Option<((i32, i32, i32, i32), (f32, f32))> {
    let k = now_dpi.max(1) as f32 / 96.0;
    let (tw, th) = fit_size(((want.0 * k).round() as i32, (want.1 * k).round() as i32), work, 0);
    if old_dpi == now_dpi && (w, h) == (tw, th) { return None; }
    let (px, py) = clamp_to_work((x, y), (tw, th), work);
    Some(((px, py, tw, th), (layout_len(tw, k, want.0), layout_len(th, k, want.1))))
}
/// How the flyout was hidden (2.0.13: the first hide the user did not ask for explains the way back)
#[derive(Clone, Copy, PartialEq, Debug)]
enum HideBy { ClickAway, Escape, Action, Toggle }
/// Is this the first hide by a click outside or Escape (not by the icon, the shortcut or a Join
/// that opened a meeting)? Then one notification says how to open FlashCal again (once per
/// install, saved; never offscreen)
fn reopen_hint_due(st: &model::Settings, how: HideBy, offscreen: bool) -> bool {
    if offscreen || matches!(how, HideBy::Toggle | HideBy::Action) || st.reopen_hint_shown { return false; }
    true
}
/// Where a one-time notification went: a Windows notification, the tray balloon (notifications
/// off), or nowhere. Only a said one is marked as shown (2.0.14)
#[derive(Clone, Copy, PartialEq, Debug)]
enum Said { Toast, Balloon, Nowhere }
fn said_by(toast_ok: bool, balloon_ok: bool) -> Said { if toast_ok { Said::Toast } else if balloon_ok { Said::Balloon } else { Said::Nowhere } }
impl Said {
    fn log(self) -> &'static str {
        match self { Said::Toast => "said in a notification", Said::Balloon => "said in a tray balloon", Said::Nowhere => "not shown (no notification, no tray icon): said again next time" }
    }
}
/// A one-time notification: a Windows notification, else the tray balloon
fn say_once(nid: &mut NOTIFYICONDATAW, tray_ok: bool, title: &str, body: &str, action: Option<(&str, &str)>) -> Said {
    let toast = notify::hint_toast(title, body, action).is_ok();
    said_by(toast, !toast && tray_ok && tray_balloon(nid, title, body))
}
fn note_reopen_hint(st: &mut model::Settings, said: Said) { if said != Said::Nowhere { st.reopen_hint_shown = true; } }
fn note_hotkey_warned(st: &mut model::Settings, chord: &str, said: Said) { if said != Said::Nowhere { st.hotkey_warned = chord.to_string(); } }
/// A press on the window: the tooltip that waited for its 600 ms is forgotten (its timer 8 is
/// killed by the caller), so it never appears behind the menu the click opens
fn tip_press(at: &mut Option<Act>, tip: &mut Option<Act>) { *at = None; *tip = None; }
/// The tooltip timer fired: the tip to show, none while hidden or under an open menu
fn tip_due(visible: bool, at: Option<Act>, blocked: bool) -> Option<Act> { if visible && !blocked { at } else { None } }
/// An answer with no reply: "still waiting" at 30 s, "not confirmed" at 10 min, for about 4 s
/// like the other answer messages (2.0.14; it was 1.8 s)
fn rsvp_watchdog_tick(app: &mut App, now: Instant) -> Option<&'static str> { let m = app.rsvp_watchdog(now)?; app.toast_long(m); Some(m) }
/// One space between sentences, none in Chinese
fn join_sentences(t: &i18n::Tr, a: &str, b: &str) -> String { if t.lang == i18n::ZH { format!("{a}{b}") } else { format!("{a} {b}") } }
/// (title, body) of that notification; the shortcut is named only when it is registered
fn reopen_hint_text(t: &i18n::Tr, key: Option<&str>) -> (String, String) {
    let how = match key { Some(k) => i18n::Tr::fill(t.x.reopen_how, k), None => t.x.reopen_how_no_key.to_string() };
    (t.x.reopen_title.to_string(), join_sentences(t, &how, t.x.tray_tip))
}
/// A shortcut that could not be registered is said in a notification once per shortcut (not at
/// every start); a shortcut registered again clears it, so a later conflict is said again
fn hotkey_warning_due(st: &mut model::Settings, chord: &str, ok: bool) -> bool {
    if ok { st.hotkey_warned.clear(); return false; }
    st.hotkey_warned != chord
}
fn hotkey_taken_text(t: &i18n::Tr, chord: &str) -> (String, String) { (i18n::Tr::fill(t.x.hotkey_taken_title, chord), t.x.hotkey_taken_body.to_string()) }
/// The header element under the pointer that has a tooltip (the handle and the buttons)
/// (`blocked`: a menu or panel of the header is open, App::tips_blocked)
fn header_tip_act(hits: &[(ui::R, Act)], p: (f32, f32), blocked: bool) -> Option<Act> {
    if blocked || p.1 >= 40.0 { return None; }
    hit_at(hits, p).filter(|a| matches!(a, Act::BeginDrag | Act::Pin | Act::Refresh | Act::Settings | Act::Calendars | Act::FreeSlots))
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
        Act::Create => {
            // a composition still open is part of the title (2.0.12 review)
            if ime_commit_now(app, || unsafe { ime_complete(win.hwnd) }) { unsafe { ime_cancel(win.hwnd) } }
            submit_create(app, worker)
        }
        // 2.0.9: by hand, Work IQ is tried again even inside its 60 s back-off after a failed start
        Act::Refresh => { let _ = worker.send(mcp::Cmd::Retry); app.want_sync = Some(mcp::Trigger::Manual); }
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
            else if !app.pinned { app.detail = None; hide(win); win.hid_by = HideBy::Action; }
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
            else if !app.pinned { app.detail = None; hide(win); win.hid_by = HideBy::Action; }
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
            // one answer at a time per meeting: a double click or another of its buttons does nothing
            if app.rsvp_waiting(&k.0).is_some() { return; }
            let id = app.cache.events[i].id.clone();
            let seq = app.rsvp_next_seq();
            if worker.send(mcp::Cmd::Rsvp(id, verb.to_string(), k.1, Instant::now(), seq)).is_err() { let m = app.tr.x.rsvp_no_start; app.toast_long(m); }
            else { app.rsvp_begin(k, verb, Instant::now(), seq); }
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
fn on_rsvp_done(app: &mut App, worker: &std::sync::mpsc::Sender<mcp::Cmd>, queued: &mut Option<bool>, id: &str, verb: &str, seq: u64, r: Result<(), String>) {
    // 2.0.8: a late reply to an older request of this meeting never clears the ring of a newer
    // answer nor shows its old status (the newer reply and the sync after it say what is true)
    if app.rsvp_waiting(id).map(|p| p.seq != seq).unwrap_or(false) { model::log("[ui] a late reply to an older answer: ignored"); return; }
    app.rsvp_end(id);
    if r.is_ok() {
        if let Some(e) = app.cache.events.iter_mut().find(|e| e.id == id) {
            e.response_status = Some(match verb { "accept" => "accepted", "decline" => "declined", _ => "tentativelyAccepted" }.into());
        }
        app.refresh_visible();
        let msg = app.tr.x.rsvp_sent; app.toast(msg);
        request_sync(app, worker, mcp::Trigger::Rsvp, queued);
    } else {
        // say why, plainly (2.0.9): refused before sending (the meeting changed while the answer
        // waited, or it waited too long), Work IQ did not start (nothing sent), or any other
        // error (it may have gone out: check in Outlook)
        let x = app.tr.x;
        let m = match r.as_ref().map_err(|e| e.as_str()) {
            Err("rsvp:moved") => x.rsvp_moved, Err("rsvp:cancelled") => x.rsvp_cancelled,
            Err("rsvp:gone") => x.rsvp_gone, Err("rsvp:unchecked") => x.rsvp_unchecked,
            Err("rsvp:expired") => x.rsvp_expired, Err("rsvp:no-start") => x.rsvp_no_start,
            _ => x.rsvp_unconfirmed,
        };
        app.toast_long(m);
    }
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
    // (note_added clears it in the cache; the flyout's flag follows)
    if app.cache.last_error.as_deref() == Some("no-source") { app.sync_failed = false; }
    feeds::note_added(&mut app.cache, &cal.id, days);
    app.cache.calendars.push(cal);
    app.cache.events.extend(evs);
    app.cache.finalize();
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
    let att: Vec<serde_json::Value> = split_attendees(&f.attendees).into_iter().map(|a| serde_json::json!({ "emailAddress": { "address": a }, "type": "required" })).collect();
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

/// A reminder's second line: its time range in the UI language, then its place
fn reminder_sub(tr: &i18n::Tr, e: &model::Event) -> String {
    let tl = tr.range(&layout::hm(e.start_local()), &layout::hm(e.end_local()));
    match e.location.as_deref().filter(|l| !l.is_empty()) { Some(l) => format!("{tl} | {l}"), None => tl }
}

/// At most `max` UTF-16 units of `s`, cut between characters (a tray balloon field)
fn wide_clamp(s: &str, max: usize) -> Vec<u16> {
    let mut out = Vec::with_capacity(max.min(s.len()));
    for c in s.chars() {
        if out.len() + c.len_utf16() > max { break; }
        let mut b = [0u16; 2];
        out.extend_from_slice(c.encode_utf16(&mut b));
    }
    out
}

/// Attendee addresses of the new event form: split on , ; | and spaces, and on the ，；、､｜。 a
/// Chinese keyboard types (2.0.12, 2.0.14). Full-width ＠＜＞ and letters count as half-width,
/// and from "张三 <a@example.com>" only the address is kept
fn split_attendees(s: &str) -> Vec<String> {
    layout::fold_width(s)
        .split(|c: char| matches!(c, ',' | ';' | '|' | '、' | '､' | '。') || c.is_whitespace())
        .map(|x| { let x = match x.rfind('<') { Some(a) => &x[a + 1..], None => x }; x.split('>').next().unwrap_or("").trim().to_string() })
        .filter(|x| x.contains('@')).collect()
}

/// WM_CHAR delivers a character outside the BMP (an emoji from the emoji panel) as two UTF-16
/// units: the high half waits in `hi` for the low one. A lone half is dropped.
fn utf16_feed(hi: &mut Option<u16>, u: u16) -> Option<char> {
    match u {
        0xD800..=0xDBFF => { *hi = Some(u); None }
        0xDC00..=0xDFFF => hi.take().and_then(|h| char::decode_utf16([h, u]).next()?.ok()),
        _ => { *hi = None; char::from_u32(u as u32) }
    }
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
        let sub = reminder_sub(&app.tr, e);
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
            let t = wide_clamp(&e.title, 63); let b = wide_clamp(&sub, 255);
            nid.szInfoTitle = [0; 64]; nid.szInfo = [0; 256];
            nid.szInfoTitle[..t.len()].copy_from_slice(&t);
            nid.szInfo[..b.len()].copy_from_slice(&b);
            unsafe { let _ = Shell_NotifyIconW(NIM_MODIFY, nid); }
            let _ = hwnd;
        }
    }
    if notified.len() > 400 { notified.clear(); }
}

/// The tray balloon, when Windows notifications are off for FlashCal (as for reminders); false
/// when the shell refused it
fn tray_balloon(nid: &mut NOTIFYICONDATAW, title: &str, body: &str) -> bool {
    nid.uFlags = NIF_INFO;
    let t = wide_clamp(title, 63); let b = wide_clamp(body, 255);
    nid.szInfoTitle = [0; 64]; nid.szInfo = [0; 256];
    nid.szInfoTitle[..t.len()].copy_from_slice(&t);
    nid.szInfo[..b.len()].copy_from_slice(&b);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, nid).as_bool() }
}

/// characters a field takes (typing and pasting alike)
fn field_cap(f: ui::Field) -> usize { if f == ui::Field::IcsUrl { 4096 } else { 160 } }

/// Text typed, or committed by the IME, into the box that has the keyboard (one path for both,
/// 2.0.12): control characters dropped, the field's length cap kept
/// A typed character (WM_CHAR) into the focused box
fn type_char(app: &mut App, ch: char) {
    if app.capturing_hotkey || (ch as u32) < 32 { return; }
    insert_text(app, &ch.to_string());
}

/// One IME message into the focused box; none while the flyout is hidden (2.0.12 review: the
/// shortcut hides it with a form or the search still focused, and an IME still sending typed
/// into them unseen)
fn ime_event(app: &mut App, visible: bool, e: ime::ImeEv) {
    if !visible { app.ime.reset(); return; }
    if app.ime_target().is_some() { if let Some(t) = app.ime.on(e) { insert_text(app, &t); } }
}

/// Create clicked while a composition is open (2.0.12 review): `complete` asks the IME to commit
/// what it shows (CPS_COMPLETE) and returns the messages it sent meanwhile, applied before the
/// title is read; text still composed after them is kept as shown. True when a composition is
/// left to cancel: it must never land in a form already sent
fn ime_commit_now(app: &mut App, complete: impl FnOnce() -> Vec<ime::ImeEv>) -> bool {
    if !app.ime.composing || app.ime_target().is_none() { return false; }
    for e in complete() { ime_event(app, true, e); }
    if !app.ime.composing { return false; }
    let rest = std::mem::take(&mut app.ime.preedit);
    app.ime.reset();
    insert_text(app, &rest);
    true
}

fn insert_text(app: &mut App, t: &str) {
    let cap = field_cap(app.focus);
    if let Some(fs) = field_mut(app) {
        let room = cap.saturating_sub(fs.chars().count());
        fs.extend(t.chars().filter(|c| !c.is_control()).take(room));
    } else if app.search_focus {
        app.query.extend(t.chars().filter(|c| !c.is_control()));
        app.scroll = 0.0; app.scroll_target = 0.0;
    }
}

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

/// Compacts the process's default heap only: the other heaps belong to WARP, UI Automation or
/// the system and can be destroyed on another thread between enumeration and use
fn compact_heaps() {
    use windows::Win32::System::Memory::{GetProcessHeap, HeapCompact, HEAP_FLAGS};
    unsafe { if let Ok(h) = GetProcessHeap() { let _ = HeapCompact(h, HEAP_FLAGS(0)); } }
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
        match rx.try_recv() { Ok(mcp::Cmd::Rsvp(id, ..)) => assert_eq!(id, "A", "the click goes to the meeting it was drawn for"), _ => panic!("no RSVP sent") }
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
    fn one_sync_at_a_time_after_startup() {
        assert!(next_syncs(Some(true), Some(false)).len() <= 1, "startup full sync and a queued request: one sync");
        assert_eq!(next_syncs(Some(true), Some(false)), vec![true]);
        assert_eq!(next_syncs(None, Some(true)), vec![true]);
        assert!(next_syncs(None, None).is_empty());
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
    fn r210_the_first_feed_after_no_source_ends_the_failed_state() {
        // the saved "no-source" failure (2.0.10) is cleared with the cache; the flyout's own
        // flag must follow, or it keeps saying "last sync failed" over the feed's fresh data
        let mut app = app205(&[]);
        app.cache.last_error = Some("no-source".into());
        app.cache.sync_failed = true;
        app.sync_failed = true;
        let (tx, _rx) = std::sync::mpsc::channel::<mcp::Cmd>();
        open_ics(&mut app);
        let session = app.ics.session;
        let f = feed("ics:nos111112222");
        let cal = feeds::calendar_of(&f);
        let d = app.now().date_naive();
        assert!(on_ics_added(&mut app, Ok(Box::new((f, vec![], cal, Some((d, d + chrono::Duration::days(30)))))), session, &tx));
        assert!(app.cache.last_error.is_none() && !app.cache.sync_failed);
        assert!(!app.sync_failed, "the flyout no longer says the last sync failed");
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
    fn r207_the_exe_version_info_is_the_crate_version() {
        // 2.0.7's first build still said 2.0.6 in File Explorer and Task Manager: the version
        // info lives in assets/app.rc, which the version bump missed
        let rc = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/app.rc")).unwrap();
        let v = env!("CARGO_PKG_VERSION");
        let commas = format!("{},0", v.replace('.', ","));
        for want in [format!("FILEVERSION {commas}"), format!("PRODUCTVERSION {commas}"), format!("\"FileVersion\", \"{v}\""), format!("\"ProductVersion\", \"{v}\"")] {
            assert!(rc.contains(&want), "assets/app.rc lacks {want}");
        }
        // and the manifest's assembly version
        let mf = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/app.manifest")).unwrap();
        assert!(mf.contains(&format!("name=\"FlashCal.Native\" version=\"{v}.0\"")), "assets/app.manifest lacks version {v}.0");
    }

    #[test]
    fn l205_every_changelog_version_links_to_its_release() {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/CHANGELOG.md")).unwrap().replace('\r', "");
        let heads: Vec<&str> = text.lines().filter_map(|l| l.strip_prefix("## [")).filter_map(|l| l.split(']').next()).collect();
        assert!(heads.len() >= 10);
        for v in heads {
            let link = if v == "Unreleased" { "https://github.com/WissiW/FlashCal/compare/".to_string() } else { format!("https://github.com/WissiW/FlashCal/releases/tag/{v}") };
            assert!(text.lines().any(|l| l.starts_with(&format!("[{v}]: {link}"))), "[{v}] has no link to {link}");
        }
        // and the other way: every released version keeps its heading (a 2.0.7 edit dropped 2.0.6's)
        for l in text.lines().filter_map(|l| l.strip_prefix("[v")) {
            let v = l.split(']').next().unwrap_or("");
            assert!(text.lines().any(|h| h.starts_with(&format!("## [v{v}]"))), "[v{v}] has a link but no heading");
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
    fn l205_a_start_entry_read_is_absent_only_when_windows_says_so() {
        use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS};
        assert_eq!(notify::run_read(ERROR_SUCCESS), Ok(true));
        assert_eq!(notify::run_read(ERROR_FILE_NOT_FOUND), Ok(false));
        assert!(notify::run_read(ERROR_ACCESS_DENIED).is_err() && notify::run_read(ERROR_MORE_DATA).is_err());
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
    fn last_an_rsvp_sent_asks_for_one_fast_sync() {
        // Outlook changes the meeting after an answer (title, free/busy): one fast sync shows it
        let mut app = app205(&[("a", "2026-12-16T10:00:00Z")]);
        let (tx, rx) = std::sync::mpsc::channel();
        let mut queued = None;
        let n = seq_of(&app, "a"); on_rsvp_done(&mut app, &tx, &mut queued, "a", "accept", n, Ok(()));
        let sent: Vec<bool> = rx.try_iter().map(|c| match c { mcp::Cmd::Sync(full) => full, _ => panic!() }).collect();
        assert_eq!(sent, [false], "exactly one fast sync");
        assert!(app.syncing && queued.is_none());
        // answered while that sync runs: one fast sync waits its turn, never two
        let n = seq_of(&app, "a"); on_rsvp_done(&mut app, &tx, &mut queued, "a", "tentativelyAccept", n, Ok(()));
        let n = seq_of(&app, "a"); on_rsvp_done(&mut app, &tx, &mut queued, "a", "decline", n, Ok(()));
        assert!(rx.try_recv().is_err(), "nothing sent while a sync runs");
        assert_eq!(next_syncs(None, queued), [false], "one fast sync after it");
        // a failed answer changed nothing: no sync
        let mut app = app205(&[("a", "2026-12-16T10:00:00Z")]);
        let mut queued = None;
        let n = seq_of(&app, "a"); on_rsvp_done(&mut app, &tx, &mut queued, "a", "accept", n, Err("workiq:x".into()));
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


#[cfg(test)]
mod rsvp_207 {
    use super::*;
    use super::fixes_205::{app205, hits_of};
    use std::time::Duration as D;

    fn invited() -> (App, Win, std::sync::mpsc::Sender<mcp::Cmd>, std::sync::mpsc::Receiver<mcp::Cmd>) {
        let mut app = app205(&[("A", "2026-12-16T10:00:00Z"), ("B", "2026-12-16T10:00:00Z")]);
        for e in app.cache.events.iter_mut() { e.response_status = Some("notResponded".into()); }
        let (tx, rx) = std::sync::mpsc::channel::<mcp::Cmd>();
        (app, Win::new(HWND::default(), 96, false), tx, rx)
    }
    fn rsvps(rx: &std::sync::mpsc::Receiver<mcp::Cmd>) -> Vec<(String, String)> {
        rx.try_iter().filter_map(|c| match c { mcp::Cmd::Rsvp(id, v, ..) => Some((id, v)), _ => None }).collect()
    }

    #[test]
    fn r207_a_click_marks_its_meeting_and_a_second_click_sends_nothing() {
        let (mut app, mut win, tx, rx) = invited();
        handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
        assert_eq!(rsvps(&rx), [("A".to_string(), "accept".to_string())]);
        assert_eq!(app.rsvp_waiting("A").map(|p| p.verb), Some("accept"), "the meeting waits for its answer");
        handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
        assert!(rsvps(&rx).is_empty(), "a double click sends nothing more");
        handle(Act::Rsvp(app.ek(0), "decline"), &mut app, &mut win, &tx);
        assert!(rsvps(&rx).is_empty(), "the other buttons of that meeting ignore clicks");
        assert_eq!(app.rsvp_waiting("A").map(|p| p.verb), Some("accept"));
        handle(Act::Rsvp(app.ek(1), "decline"), &mut app, &mut win, &tx);
        assert_eq!(rsvps(&rx), [("B".to_string(), "decline".to_string())], "another meeting can be answered");
    }

    #[test]
    fn r207_the_ring_shows_only_after_250_ms() {
        let (mut app, ..) = invited();
        let t0 = Instant::now();
        let k = app.ek(0);
        app.rsvp_begin(k, "tentativelyAccept", t0, 1);
        assert_eq!(app.rsvp_ring("A", t0 + D::from_millis(100)), None, "a quick answer never flickers");
        assert_eq!(app.rsvp_ring("A", t0 + D::from_millis(300)), Some("tentativelyAccept"));
        assert_eq!(app.rsvp_ring("B", t0 + D::from_millis(300)), None, "only on its own meeting");
    }

    #[test]
    fn r207_success_clears_it_updates_the_badge_and_toasts() {
        let (mut app, mut win, tx, _rx) = invited();
        handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
        assert!(app.rsvp_waiting("A").is_some());
        let mut queued = None;
        let n = seq_of(&app, "A"); on_rsvp_done(&mut app, &tx, &mut queued, "A", "accept", n, Ok(()));
        assert!(app.rsvp_waiting("A").is_none(), "the ring stops");
        assert_eq!(app.cache.events[0].response_status.as_deref(), Some("accepted"));
        assert_eq!(app.toast.as_ref().map(|t| t.0.as_str()), Some(app.tr.x.rsvp_sent));
    }

    #[test]
    fn r207_failure_frees_the_buttons_with_the_error() {
        let (mut app, mut win, tx, _rx) = invited();
        handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
        assert!(app.rsvp_waiting("A").is_some());
        let mut queued = None;
        let n = seq_of(&app, "A"); on_rsvp_done(&mut app, &tx, &mut queued, "A", "accept", n, Err("workiq:x".into()));
        assert!(app.rsvp_waiting("A").is_none());
        assert_eq!(app.cache.events[0].response_status.as_deref(), Some("notResponded"), "nothing changed");
        assert_eq!(app.toast.as_ref().map(|t| t.0.as_str()), Some(app.tr.x.rsvp_unconfirmed));
    }

    #[test]
    fn r207_the_wait_survives_a_sync_and_goes_with_its_meeting() {
        let (mut app, mut win, tx, _rx) = invited();
        handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
        let mut c = app.cache.clone();
        c.events.reverse();
        app.set_cache(c);
        assert!(app.rsvp_waiting("A").is_some(), "a sync keeps it");
        let mut c = app.cache.clone();
        c.events.retain(|e| e.id != "A");
        app.set_cache(c);
        assert!(app.rsvp_waiting("A").is_none(), "the meeting is gone: so is the wait");
        let (mut app, mut win, tx, _rx) = invited();
        handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
        let mut c = app.cache.clone();
        c.events[0].is_cancelled = true;
        app.set_cache(c);
        assert!(app.rsvp_waiting("A").is_none(), "cancelled: gone too");
    }

    #[test]
    fn r207_while_waiting_the_sheet_offers_no_answer_button_for_that_meeting() {
        let (mut app, mut win, tx, _rx) = invited();
        app.detail = Some(0);
        assert_eq!(hits_of(&app).iter().filter(|(_, a)| matches!(a, Act::Rsvp(..))).count(), 3);
        handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
        assert_eq!(hits_of(&app).iter().filter(|(_, a)| matches!(a, Act::Rsvp(..))).count(), 0, "dimmed buttons take no click");
        let mut queued = None;
        let n = seq_of(&app, "A"); on_rsvp_done(&mut app, &tx, &mut queued, "A", "accept", n, Ok(()));
        assert_eq!(hits_of(&app).iter().filter(|(_, a)| matches!(a, Act::Rsvp(..))).count(), 3, "back after the answer");
    }

    #[test]
    fn r207_the_ring_timer_runs_only_while_an_answer_is_awaited_on_screen() {
        assert_eq!(spin_timer_ms(false, true, false), None, "nothing awaited: no timer, idle unchanged");
        assert_eq!(spin_timer_ms(true, false, false), None, "hidden: nothing to draw");
        assert!(matches!(spin_timer_ms(true, true, false), Some(ms) if (16..=40).contains(&ms)), "a smooth turn");
        assert_eq!(spin_timer_ms(true, true, true), Some(250), "animations off: one slow tick shows the static mark");
    }

    #[test]
    fn r207_workiq_warms_up_when_the_flyout_opens() {
        assert!(warm_on_show(false, true, false, true), "opened: start Work IQ now");
        assert!(!warm_on_show(true, true, false, true), "already open: asked once");
        assert!(!warm_on_show(false, false, false, true), "still hidden");
        assert!(!warm_on_show(false, true, true, true), "offscreen runs (benches, self-tests) unchanged");
        assert!(!warm_on_show(false, true, false, false), "ICS only: no Work IQ to start");
    }
}

/// the request number of the answer this meeting waits for (0: none), as a reply names it
#[cfg(test)]
fn seq_of(app: &App, id: &str) -> u64 { app.rsvp_waiting(id).map(|p| p.seq).unwrap_or(0) }

#[cfg(test)]
mod rsvp_208 {
    use super::*;
    use super::fixes_205::app205;

    fn invited() -> (App, Win, std::sync::mpsc::Sender<mcp::Cmd>, std::sync::mpsc::Receiver<mcp::Cmd>) {
        let mut app = app205(&[("A", "2026-12-16T10:00:00Z"), ("B", "2026-12-16T10:00:00Z")]);
        for e in app.cache.events.iter_mut() { e.response_status = Some("notResponded".into()); }
        let (tx, rx) = std::sync::mpsc::channel::<mcp::Cmd>();
        (app, Win::new(HWND::default(), 96, false), tx, rx)
    }

    #[test]
    fn r208_the_answer_names_the_start_its_button_was_drawn_for() {
        let (mut app, mut win, tx, rx) = invited();
        let start = app.cache.events[0].s;
        handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
        match rx.try_recv() { Ok(mcp::Cmd::Rsvp(id, v, s, ..)) => assert_eq!((id.as_str(), v.as_str(), s), ("A", "accept", start)), _ => panic!("no answer sent") }
    }

    #[test]
    fn r208_an_answer_refused_by_the_worker_says_why_and_changes_nothing() {
        // 2.0.9: "rsvp:gone" has its own toast (r209_each_way_an_answer_ends_has_its_own_plain_toast)
        for (code, want) in [("rsvp:cancelled", 0), ("rsvp:moved", 1)] {
            let (mut app, mut win, tx, _rx) = invited();
            handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
            let mut queued = None;
            let n = seq_of(&app, "A"); on_rsvp_done(&mut app, &tx, &mut queued, "A", "accept", n, Err(code.into()));
            let msg = [app.tr.x.rsvp_cancelled, app.tr.x.rsvp_moved][want];
            assert_eq!(app.toast.as_ref().map(|t| t.0.as_str()), Some(msg), "{code}");
            assert!(app.rsvp_waiting("A").is_none(), "{code}: the buttons are free");
            assert_eq!(app.cache.events[0].response_status.as_deref(), Some("notResponded"), "{code}");
            assert!(queued.is_none() && !app.syncing, "{code}: nothing was sent, no sync for it");
        }
    }

    // ---- 2.0.9: one plain toast per way an answer ends ----------------------------------------

    #[test]
    fn r209_each_way_an_answer_ends_has_its_own_plain_toast() {
        let x = |app: &App| app.tr.x;
        let cases: [(&str, fn(&i18n::X) -> &'static str); 8] = [
            ("rsvp:cancelled", |x| x.rsvp_cancelled), ("rsvp:moved", |x| x.rsvp_moved),
            // 2.0.8 said "cancelled or removed" for these two
            ("rsvp:gone", |x| x.rsvp_gone), ("rsvp:unchecked", |x| x.rsvp_unchecked),
            // 2.0.8 said "Microsoft 365 sync failed" for these four
            ("rsvp:expired", |x| x.rsvp_expired), ("rsvp:no-start", |x| x.rsvp_no_start),
            ("workiq:timeout:tools/call", |x| x.rsvp_unconfirmed), ("workiq:http:500", |x| x.rsvp_unconfirmed),
        ];
        for (code, want) in cases {
            let (mut app, mut win, tx, _rx) = invited();
            handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
            let mut queued = None;
            let n = seq_of(&app, "A"); on_rsvp_done(&mut app, &tx, &mut queued, "A", "accept", n, Err(code.into()));
            assert_eq!(app.toast.as_ref().map(|t| t.0.as_str()), Some(want(x(&app))), "{code}");
            assert!(app.rsvp_waiting("A").is_none(), "{code}: the buttons are free");
            assert_eq!(app.cache.events[0].response_status.as_deref(), Some("notResponded"), "{code}");
        }
        let (mut app, mut win, tx, _rx) = invited();
        handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
        let mut queued = None;
        let n = seq_of(&app, "A"); on_rsvp_done(&mut app, &tx, &mut queued, "A", "accept", n, Ok(()));
        assert_eq!(app.toast.as_ref().map(|t| t.0.as_str()), Some(app.tr.x.rsvp_sent), "sent, not only saved");
    }

    #[test]
    fn r209_no_result_in_10_minutes_says_unconfirmed_not_sync_failed() {
        use std::time::Duration as D;
        let (mut app, mut win, tx, _rx) = invited();
        handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
        let t0 = app.rsvp_waiting("A").unwrap().t0;
        assert_eq!(app.rsvp_watchdog(t0 + ui::BUSY_LIMIT + D::from_secs(1)), Some(app.tr.x.rsvp_unconfirmed), "it may have gone out");
    }

    #[test]
    fn r209_a_refresh_by_hand_lifts_the_work_iq_back_off() {
        let (mut app, mut win, tx, rx) = invited();
        handle(Act::Refresh, &mut app, &mut win, &tx);
        assert!(rx.try_iter().any(|c| matches!(c, mcp::Cmd::Retry)), "the worker is told before the sync");
        assert_eq!(app.want_sync, Some(mcp::Trigger::Manual));
    }

    #[test]
    fn r209_the_ring_timer_runs_only_while_the_ring_can_be_seen() {
        // 2.0.8 review: with the sheet closed, the 33 ms timer woke the UI thread until the
        // reply came (10 min at most) for a ring nobody could see
        let (mut app, mut win, tx, _rx) = invited();
        app.detail = Some(0);
        handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
        assert_eq!(spin_timer_ms(app.ring_on_screen(), true, false), Some(SPIN_TICK_MS), "sheet open on the meeting");
        app.detail = None;
        assert_eq!(spin_timer_ms(app.ring_on_screen(), true, false), None, "sheet closed: no ring to turn");
        app.detail = Some(1);
        assert_eq!(spin_timer_ms(app.ring_on_screen(), true, false), None, "the sheet of another meeting");
        app.detail = Some(0);
        assert_eq!(spin_timer_ms(app.ring_on_screen(), true, false), Some(SPIN_TICK_MS), "reopened while the answer still waits");
        assert_eq!(spin_timer_ms(app.ring_on_screen(), false, false), None, "flyout hidden");
        let mut queued = None;
        let n = seq_of(&app, "A"); on_rsvp_done(&mut app, &tx, &mut queued, "A", "accept", n, Ok(()));
        assert_eq!(spin_timer_ms(app.ring_on_screen(), true, false), None, "answered");
    }

    #[test]
    fn r209_an_answer_the_sync_thread_cannot_take_says_not_sent() {
        let (mut app, mut win, tx, rx) = invited();
        drop(rx);
        handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
        assert_eq!(app.toast.as_ref().map(|t| t.0.as_str()), Some(app.tr.x.rsvp_no_start));
    }

    #[test]
    fn r209_every_answer_toast_fits_the_flyout_in_every_language() {
        // the toast is one line as wide as its text: a longer one is cut by the flyout's edges
        let g = Gfx::new(false).expect("gfx");
        let (app, ..) = invited();
        assert_eq!(app.w, 460.0);
        let mut long = vec![];
        // 2.0.10: the default width and 400 DIP, the narrowest flyout (v1.3 kept its width in
        // 400..680, and an upgrade imports it): at most two lines, never cut
        for width in [app.w, 400.0] {
            for lang in i18n::LANGS {
                let tr = i18n::tr(lang);
                let x = tr.x;
                for s in [x.rsvp_cancelled, x.rsvp_moved, x.rsvp_gone, x.rsvp_unchecked, x.rsvp_expired, x.rsvp_no_start, x.rsvp_unconfirmed, x.rsvp_still_waiting, x.rsvp_sent] {
                    let n = ui::toast_lines(&g, s, width);
                    if n > 2 { long.push(format!("{lang} at {width:.0} DIP: {n} lines: {s}")); }
                }
            }
        }
        // the wrapped lines really are inside the toast: each one no wider than its room
        let room = 400.0 - 2.0 * 12.0 - 24.0;
        for lang in i18n::LANGS { for s in [i18n::tr(lang).x.rsvp_unchecked] {
            if ui::toast_lines(&g, s, 400.0) > 1 { assert!(s.split_whitespace().all(|wd| g.measure(wd, 12.0, 500) <= room)); }
        } }
        assert!(long.is_empty(), "{}", long.join("\n"));
    }

    #[test]
    fn r210_a_failed_answer_stays_on_screen_about_4_s() {
        // 2.0.9 review: 1.8 s is short for "not sent" plus why; a sent answer stays short
        use std::time::Duration as D;
        let (mut app, mut win, tx, _rx) = invited();
        handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
        let n = seq_of(&app, "A");
        on_rsvp_done(&mut app, &tx, &mut None, "A", "accept", n, Err("rsvp:moved".into()));
        let t0 = app.toast.as_ref().unwrap().1;
        assert!(app.toast_live_at(t0 + D::from_millis(3800)), "a failure is still readable at 3.8 s");
        assert!(!app.toast_live_at(t0 + D::from_millis(4100)), "and gone by 4.1 s");
        handle(Act::Rsvp(app.ek(1), "accept"), &mut app, &mut win, &tx);
        let n = seq_of(&app, "B");
        on_rsvp_done(&mut app, &tx, &mut None, "B", "accept", n, Ok(()));
        let t0 = app.toast.as_ref().unwrap().1;
        assert!(app.toast_live_at(t0 + D::from_millis(1700)) && !app.toast_live_at(t0 + D::from_millis(1900)), "\"Answer sent\" keeps 1.8 s");
        // the sync thread could not take the answer: a failure too
        let (mut app, mut win, tx, rx) = invited();
        drop(rx);
        handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
        let t0 = app.toast.as_ref().unwrap().1;
        assert!(app.toast_live_at(t0 + D::from_millis(3800)));
    }

    #[test]
    fn r210_answer_messages_use_the_reviewed_wording() {
        // 2.0.9 review: plainer English, natural Dutch, one Spanish verb for retrying, and the
        // Portuguese "moved" that reads as a new date
        let x = |l: &str| i18n::tr(l).x;
        assert_eq!(x("en").rsvp_expired, "Answer not sent in time, try again");
        assert!(x("nl").rsvp_moved.contains("het tijdstip van de vergadering is gewijzigd"), "{}", x("nl").rsvp_moved);
        assert!(x("nl").rsvp_unchecked.contains("vernieuw en probeer opnieuw"), "{}", x("nl").rsvp_unchecked);
        assert!(x("es").rsvp_unchecked.contains("no se pudo comprobar el calendario, actualiza y reintenta"), "{}", x("es").rsvp_unchecked);
        let es = x("es");
        for s in [es.rsvp_expired, es.rsvp_no_start, es.rsvp_unchecked] {
            assert!(s.ends_with("reintenta") && !s.contains("vuelve a intentar"), "one verb for retrying: {s}");
        }
        assert!(x("pt").rsvp_gone.contains("pode ter mudado de data ou sido removida"), "{}", x("pt").rsvp_gone);
    }

    #[test]
    fn n14_the_long_answer_messages_last_4_s() {
        // 2.0.10 list: "No reply from Outlook yet, still waiting" and the 10-minute "not
        // confirmed" lasted 1.8 s, too short to read
        use std::time::Duration as D;
        let (mut app, mut win, tx, _rx) = invited();
        handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
        let t0 = app.rsvp_waiting("A").unwrap().t0;
        assert_eq!(rsvp_watchdog_tick(&mut app, t0 + D::from_secs(31)), Some(app.tr.x.rsvp_still_waiting));
        assert_eq!(app.toast.as_ref().map(|t| t.0.as_str()), Some(app.tr.x.rsvp_still_waiting));
        assert_eq!(app.toast_life, ui::ANSWER_TOAST_S, "still waiting");
        app.toast("x");
        assert_eq!(rsvp_watchdog_tick(&mut app, t0 + ui::BUSY_LIMIT + D::from_secs(1)), Some(app.tr.x.rsvp_unconfirmed));
        assert_eq!(app.toast_life, ui::ANSWER_TOAST_S, "not confirmed after 10 minutes");
        // an answer that failed lasts as long (since 2.0.9)
        handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
        app.toast("x");
        let mut queued = None;
        let n = seq_of(&app, "A"); on_rsvp_done(&mut app, &tx, &mut queued, "A", "accept", n, Err("workiq:tool:do_action".into()));
        assert_eq!(app.toast_life, ui::ANSWER_TOAST_S, "answer failure");
        assert!(ui::ANSWER_TOAST_S >= 3.5 && ui::ANSWER_TOAST_S <= 4.5);
    }

    #[test]
    fn r208_no_reply_in_30_s_says_still_waiting_and_keeps_the_buttons_locked() {
        // 2.0.7 freed the buttons at 30 s with an error while the answer could still go out,
        // and a second click sent it again
        use std::time::Duration as D;
        let (mut app, mut win, tx, rx) = invited();
        handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
        assert_eq!(rx.try_iter().count(), 1);
        let t0 = app.rsvp_waiting("A").unwrap().t0;
        assert_eq!(app.rsvp_watchdog(t0 + D::from_secs(29)), None);
        assert_eq!(app.rsvp_watchdog(t0 + D::from_secs(31)), Some(app.tr.x.rsvp_still_waiting), "said once at 30 s");
        assert!(app.rsvp_waiting("A").is_some(), "still locked: the answer may still go out");
        assert_eq!(app.rsvp_watchdog(t0 + D::from_secs(60)), None, "said once");
        handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
        handle(Act::Rsvp(app.ek(0), "decline"), &mut app, &mut win, &tx);
        assert_eq!(rx.try_iter().count(), 0, "never sent twice while the first is in flight");
        // the real result frees them
        let mut queued = None;
        let n = seq_of(&app, "A"); on_rsvp_done(&mut app, &tx, &mut queued, "A", "accept", n, Ok(()));
        assert!(app.rsvp_waiting("A").is_none());
        assert_eq!(app.cache.events[0].response_status.as_deref(), Some("accepted"));
    }

    #[test]
    fn r208_a_worker_that_never_replies_frees_the_buttons_after_the_busy_limit() {
        use std::time::Duration as D;
        let (mut app, mut win, tx, rx) = invited();
        handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
        let t0 = app.rsvp_waiting("A").unwrap().t0;
        let _ = app.rsvp_watchdog(t0 + D::from_secs(31));
        assert_eq!(app.rsvp_watchdog(t0 + ui::BUSY_LIMIT - D::from_secs(1)), None);
        assert_eq!(app.rsvp_watchdog(t0 + ui::BUSY_LIMIT + D::from_secs(1)), Some(app.tr.x.rsvp_unconfirmed), "never stuck busy");
        assert!(app.rsvp_waiting("A").is_none());
        let _ = rx.try_iter().count();
        handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
        assert_eq!(rx.try_iter().count(), 1, "the buttons work again");
    }

    #[test]
    fn r208_the_worker_stops_trying_an_answer_well_before_the_ui_frees_its_buttons() {
        // an answer still waiting in the queue past RSVP_QUEUE_LIMIT is dropped, and one taken
        // in time ends within WORST_WRITE: freed buttons can never meet a late send
        assert!(mcp::RSVP_QUEUE_LIMIT + mcp::WORST_WRITE < ui::BUSY_LIMIT, "{:?} + {:?}", mcp::RSVP_QUEUE_LIMIT, mcp::WORST_WRITE);
    }

    #[test]
    fn r208_a_late_reply_never_touches_a_newer_answer_of_the_same_meeting() {
        use std::time::Duration as D;
        let (mut app, mut win, tx, rx) = invited();
        // the first answer gets no reply; its meeting is freed (10 min), then answered again
        handle(Act::Rsvp(app.ek(0), "accept"), &mut app, &mut win, &tx);
        let first = seq_of(&app, "A");
        let t0 = app.rsvp_waiting("A").unwrap().t0;
        assert_eq!(app.rsvp_watchdog(t0 + ui::BUSY_LIMIT + D::from_secs(1)), Some(app.tr.x.rsvp_unconfirmed));
        handle(Act::Rsvp(app.ek(0), "decline"), &mut app, &mut win, &tx);
        let second = seq_of(&app, "A");
        assert_eq!(rx.try_iter().filter_map(|c| match c { mcp::Cmd::Rsvp(.., n) => Some(n), _ => None }).collect::<Vec<_>>(), vec![first, second], "each request has its number");
        assert_ne!(first, second);
        // the first reply comes late: the ring of the second stays, no old status, no toast
        app.toast = None;
        let mut queued = None;
        on_rsvp_done(&mut app, &tx, &mut queued, "A", "accept", first, Ok(()));
        assert_eq!(seq_of(&app, "A"), second, "the newer answer still waits");
        assert_eq!(app.cache.events[0].response_status.as_deref(), Some("notResponded"), "the old status never flashes");
        assert!(app.toast.is_none());
        on_rsvp_done(&mut app, &tx, &mut queued, "A", "accept", first, Err("workiq:x".into()));
        assert!(app.toast.is_none() && seq_of(&app, "A") == second, "a late error of the old one is quiet too");
        // its own reply ends it
        on_rsvp_done(&mut app, &tx, &mut queued, "A", "decline", second, Ok(()));
        assert!(app.rsvp_waiting("A").is_none());
        assert_eq!(app.cache.events[0].response_status.as_deref(), Some("declined"));
    }

    #[test]
    fn r208_a_ring_tick_redraws_the_whole_frame_only_when_the_ring_appears_or_goes() {
        assert_eq!(ring_tick(7, 7, true, false), Tick::Ring, "same phase, ring in its surface: turn only the ring");
        assert_eq!(ring_tick(8, 7, true, false), Tick::Full, "a ring appeared or went: the buttons fade or come back");
        assert_eq!(ring_tick(7, 7, false, true), Tick::Full, "drawn in place (under a toast or a moving sheet): redraw it");
        assert_eq!(ring_tick(7, 7, false, false), Tick::Nothing, "animations off or nothing on screen: nothing to draw");
    }

    #[test]
    fn r208_the_ring_phase_changes_only_when_a_ring_appears_or_goes() {
        use std::time::Duration as D;
        let (mut app, ..) = invited();
        let t0 = Instant::now();
        let none = app.ring_phase(t0);
        app.rsvp_begin(app.ek(0), "accept", t0, 1);
        let sent = app.ring_phase(t0 + D::from_millis(100));
        assert_ne!(sent, none, "an answer sent");
        assert_eq!(app.ring_phase(t0 + D::from_millis(200)), sent, "the 30 ticks before the ring: one phase");
        let ring = app.ring_phase(t0 + D::from_millis(260));
        assert_ne!(ring, sent, "the ring shows after 250 ms");
        assert_eq!(app.ring_phase(t0 + D::from_secs(20)), ring, "then the same phase while it turns");
        app.rsvp_end("A");
        assert_eq!(app.ring_phase(t0 + D::from_secs(20)), none);
    }

    #[test]
    fn r208_the_ring_surface_sits_on_the_pixels_the_frame_would_use() {
        for dpi in [96.0f32, 120.0, 144.0, 168.0] {
            let k = dpi / 96.0;
            for (x, y) in [(100.0f32, 50.0f32), (100.3, 50.7), (17.13, 402.55)] {
                let r = gfx::ring_px(x, y, ui::RING_BOX, dpi);
                assert!(((r.ox as f32 + r.dx * k) - x * k).abs() < 1e-3 && ((r.oy as f32 + r.dy * k) - y * k).abs() < 1e-3, "{dpi} {x},{y}: {r:?}");
                assert!(r.dx * k >= 1.0 && r.dy * k >= 1.0, "a pixel of margin before the ring: {r:?}");
                assert!(r.dx * k + ui::RING_BOX * k <= r.side as f32 - 1.0 && r.dy * k + ui::RING_BOX * k <= r.side as f32 - 1.0, "and after: {r:?}");
                assert!(r.side as f32 <= ui::RING_BOX * k + 4.0, "small: {r:?}");
            }
        }
    }

    #[test]
    fn r208_premultiplied_over_composes_like_directcomposition() {
        // dst white opaque, src half-transparent premultiplied red, outside the box untouched
        let mut dst = vec![255u8; 4 * 4 * 4];
        let src = [0u8, 0, 128, 128].repeat(4);
        gfx::blend_over(&mut dst, 4, 4, &src, 2, 2, 1, 1);
        assert_eq!(&dst[(4 + 1) * 4..(4 + 1) * 4 + 4], &[127, 127, 255, 255], "inside: src + dst * (1 - a)");
        assert_eq!(&dst[0..4], &[255, 255, 255, 255], "outside: untouched");
        let mut d2 = vec![255u8; 4 * 4 * 4];
        gfx::blend_over(&mut d2, 4, 4, &src, 2, 2, 3, -1);
        assert_eq!(&d2[3 * 4..3 * 4 + 4], &[127, 127, 255, 255], "clipped at the edges: its second row lands on the first");
        assert_eq!(&d2[(4 + 3) * 4..(4 + 3) * 4 + 4], &[255, 255, 255, 255], "and nothing below its last row");
    }

    /// the detail sheet of A waiting for its answer, drawn in one pass, and drawn with the ring
    /// left to its own surface then composed over it: the same pixels
    #[test]
    fn r208_frame_plus_ring_surface_gives_the_one_pass_pixels() {
        let g = Gfx::new(false).expect("gfx");
        for (dark, dpi) in [(true, 96.0f32), (false, 144.0), (true, 144.0), (false, 120.0)] {
            let (mut app, ..) = invited();
            app.dark = dark;
            app.detail = Some(0);
            app.rsvp_begin(app.ek(0), "tentativelyAccept", Instant::now() - std::time::Duration::from_secs(1), 1);
            let (w, h) = ((app.w * dpi / 96.0) as u32, (app.h * dpi / 96.0) as u32);
            let one = g.render_offscreen(w, h, dpi, &mut |g| { let mut f = Frame::new((-1.0, -1.0)); app.draw(g, &mut f); assert!(f.ring.is_none() && f.ring_inline); }).unwrap();
            app.ring_split = true;
            let mut spec = None;
            let mut split = g.render_offscreen(w, h, dpi, &mut |g| { let mut f = Frame::new((-1.0, -1.0)); app.draw(g, &mut f); spec = f.ring; assert!(!f.ring_inline); }).unwrap();
            let s = spec.expect("the ring is left to its surface");
            let diff = |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 2)).count();
            assert!(diff(&one, &split) > 20, "the frame alone has no ring");
            let r = gfx::ring_px(s.x, s.y, ui::RING_BOX, dpi);
            let ring = g.render_offscreen(r.side, r.side, dpi, &mut |g| app.draw_ring(g, r.dx, r.dy, s.c, s.t0)).unwrap();
            gfx::blend_over(&mut split, w, h, &ring, r.side, r.side, r.ox, r.oy);
            // the same pixels outside the ring's box; inside it the rasterizer sees the ring at
            // another position (the surface's own origin), which moves a few edge samples: a few
            // pixels of the arc's rim by a few levels, as any redraw at another place would
            let inbox = |i: usize| { let (x, y) = ((i % w as usize) as i32, (i / w as usize) as i32); x >= r.ox && y >= r.oy && x < r.ox + r.side as i32 && y < r.oy + r.side as i32 };
            let bad: Vec<(usize, u8)> = one.chunks(4).zip(split.chunks(4)).enumerate().map(|(i, (p, q))| (i, p.iter().zip(q.iter()).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0))).filter(|(_, d)| *d > 2).collect();
            let outside = bad.iter().filter(|(i, _)| !inbox(*i)).count();
            let worst = bad.iter().map(|(_, d)| *d).max().unwrap_or(0);
            eprintln!("dark {dark} dpi {dpi}: {} pixels of {} in the ring box differ by more than 2 (worst {worst})", bad.len(), r.side * r.side);
            assert_eq!(outside, 0, "dark {dark} dpi {dpi}: nothing changes outside the ring's box");
            assert!(bad.len() as u32 * 50 <= r.side * r.side && worst <= 16, "dark {dark} dpi {dpi}: {} pixels, worst {worst}", bad.len());
        }
    }

    #[test]
    fn r208_the_ring_stays_in_the_frame_under_a_toast() {
        // the 30 s "still waiting" toast can cover the buttons: a surface on top would cover it
        let g = Gfx::new(false).expect("gfx");
        let (mut app, ..) = invited();
        app.detail = Some(0);
        app.ring_split = true;
        app.rsvp_begin(app.ek(0), "accept", Instant::now() - std::time::Duration::from_secs(1), 1);
        app.toast("x");
        let _ = g.render_offscreen(app.w as u32, app.h as u32, 96.0, &mut |g| { let mut f = Frame::new((-1.0, -1.0)); app.draw(g, &mut f); assert!(f.ring.is_none() && f.ring_inline); });
    }
}

#[cfg(test)]
mod zh_212 {
    use super::*;

    fn ev(title: &str, s: &str, e: &str, loc: Option<&str>) -> model::Event {
        let mut x = model::Event { id: "r1".into(), title: title.into(), start_utc: s.into(), end_utc: e.into(), location: loc.map(String::from), ..Default::default() };
        x.finalize();
        x
    }

    #[test]
    fn zh11_the_reminder_toast_says_its_time_range_in_the_ui_language() {
        let e = ev("周会", "2026-12-16T14:15:00Z", "2026-12-16T15:03:00Z", Some("大会议室"));
        let (zh, en) = (i18n::tr("zh-Hans"), i18n::tr("en"));
        let hm = |t: &str| layout::hm(chrono::DateTime::parse_from_rfc3339(t).unwrap().with_timezone(&Local));
        let (a, b) = (hm("2026-12-16T14:15:00Z"), hm("2026-12-16T15:03:00Z"));
        assert_eq!(reminder_sub(&zh, &e), format!("{a}–{b} | 大会议室"));
        assert_eq!(reminder_sub(&en, &e), format!("{a} - {b} | 大会议室"));
    }

    #[test]
    fn zh12_a_tray_balloon_never_cuts_an_emoji_in_half() {
        let s: String = "a".to_string() + &"🌴".repeat(40);
        let w = wide_clamp(&s, 63);
        assert!(w.len() <= 63);
        assert!(String::from_utf16(&w).is_ok(), "a lone half of a surrogate pair");
        assert_eq!(wide_clamp("年假", 63), wide("年假"));
    }

    #[test]
    fn zh13_attendees_typed_with_a_chinese_keyboard_are_split_too() {
        assert_eq!(split_attendees("a@example.com，b@example.com；c@example.com、d@example.com, e@example.com"), vec!["a@example.com", "b@example.com", "c@example.com", "d@example.com", "e@example.com"]);
        assert_eq!(split_attendees("a@example.com;b@example.com x"), vec!["a@example.com", "b@example.com"]);
    }

    #[test]
    fn zh16_attendees_with_cjk_separators_names_and_a_full_width_at_are_read() {
        // ､ (half-width ideographic comma), | and 。 separate addresses too
        assert_eq!(split_attendees("a@example.com､b@example.com|c@example.com。d@example.com"), vec!["a@example.com", "b@example.com", "c@example.com", "d@example.com"]);
        // a name with the address: the address alone is sent
        assert_eq!(split_attendees("张三<a@example.com>，李四 <b@example.com>; Pat Doe <c@example.com>"), vec!["a@example.com", "b@example.com", "c@example.com"]);
        assert_eq!(split_attendees("张三＜a@example.com＞"), vec!["a@example.com"], "full-width angle brackets");
        // a full-width ＠ typed with a Chinese keyboard is an @
        assert_eq!(split_attendees("a＠example.com，ｂ＠ｅｘａｍｐｌｅ．ｃｏｍ"), vec!["a@example.com", "b@example.com"]);
        // nothing else is invented: a bare name is still not an address
        assert!(split_attendees("张三，李四").is_empty());
    }

    #[test]
    fn ime5_typed_and_composed_text_share_one_path_with_the_field_cap() {
        let mut app = App::new(model::Cache::default(), "test", model::Settings::default(), true);
        app.search_focus = true;
        insert_text(&mut app, "会议
室");
        assert_eq!(app.query, "会议室", "no control character");
        open_create(&mut app);
        app.focus = ui::Field::Title;
        app.search_focus = false;
        insert_text(&mut app, &"夏".repeat(200));
        assert_eq!(app.form.title.chars().count(), 160, "the title cap, counted in characters");
        app.focus = ui::Field::Location;
        insert_text(&mut app, "上海🌴");
        assert_eq!(app.form.location, "上海🌴");
        assert_eq!(app.ime_target(), Some(ui::Field::Location));
    }

    #[test]
    fn zh14_characters_typed_as_two_utf16_units_arrive_whole() {
        let mut hi = None;
        let units: Vec<u16> = "a🌴年".encode_utf16().collect();
        let got: Vec<char> = units.iter().filter_map(|u| utf16_feed(&mut hi, *u)).collect();
        assert_eq!(got, vec!['a', '🌴', '年']);
        // a lone half is dropped, and does not swallow the next character
        let mut hi = None;
        let got: Vec<char> = [0xD83Cu16, 'b' as u16].iter().filter_map(|u| utf16_feed(&mut hi, *u)).collect();
        assert_eq!(got, vec!['b']);
    }
}

/// 2.0.12 review: the IME in the flyout's text boxes, as the event loop feeds it
#[cfg(test)]
mod ime_212 {
    use super::*;
    use ime::ImeEv;

    fn comp(c: &str) -> ImeEv { ImeEv::Comp { result: None, comp: Some(c.into()), cursor: Some(c.encode_utf16().count() as u32) } }
    fn done(r: &str) -> ImeEv { ImeEv::Comp { result: Some(r.into()), comp: None, cursor: None } }
    fn form(field: ui::Field) -> App {
        let mut app = fixes_205::app205(&[]);
        open_create(&mut app);
        app.focus = field;
        app
    }

    #[test]
    fn r212_a_raw_commit_never_eats_the_next_typed_letter() {
        let mut app = form(ui::Field::Attendees);
        // the IME commits "a" as typed (no WM_CHAR copy follows: WM_IME_COMPOSITION never
        // reaches DefWindowProc), then the user types on
        for e in [ImeEv::Start, comp("a"), done("a"), ImeEv::End] { ime_event(&mut app, true, e); }
        for c in "aron@example.com".chars() { type_char(&mut app, c); }
        assert_eq!(app.form.attendees, "aaron@example.com");
    }

    #[test]
    fn r212_ime_results_are_ignored_while_the_flyout_is_hidden() {
        let mut app = form(ui::Field::Title);
        app.form.title = "周会".into();
        // hidden by the shortcut with the form still open: an IME still sending reaches no field
        for e in [ImeEv::Start, comp("xiatian"), done("夏天"), ImeEv::End] { ime_event(&mut app, false, e); }
        assert_eq!((app.form.title.as_str(), app.ime.composing, app.ime.preedit.as_str()), ("周会", false, ""));
        // the search box too
        app.pop = ui::Pop::None;
        app.search_focus = true;
        ime_event(&mut app, false, done("会"));
        assert_eq!(app.query, "");
        // shown again, it types
        ime_event(&mut app, true, done("会"));
        assert_eq!(app.query, "会");
    }

    #[test]
    fn r212_create_clicked_during_a_composition_sends_the_whole_title() {
        let mut app = form(ui::Field::Title);
        app.form.title = "周".into();
        for e in [ImeEv::Start, comp("hui")] { ime_event(&mut app, true, e); }
        // asked to complete (CPS_COMPLETE), the IME commits what it shows before Create reads the title
        let cancel = ime_commit_now(&mut app, || vec![ImeEv::Comp { result: Some("会".into()), comp: Some(String::new()), cursor: Some(0) }, ImeEv::End]);
        assert_eq!((app.form.title.as_str(), cancel, app.ime.composing), ("周会", false, false));
        // an IME that does not answer at once: the text on screen is kept as typed, and its
        // composition is cancelled (it can never land in a form already sent)
        for e in [ImeEv::Start, comp("yi")] { ime_event(&mut app, true, e); }
        let cancel = ime_commit_now(&mut app, Vec::new);
        assert_eq!((app.form.title.as_str(), cancel, app.ime.composing, app.ime.preedit.as_str()), ("周会yi", true, false, ""));
        // no composition open: the IME is not asked
        let mut asked = false;
        assert!(!ime_commit_now(&mut app, || { asked = true; vec![] }));
        assert!(!asked);
        // through the click: the meeting sent carries the whole title
        for e in [ImeEv::Start, comp("ba")] { ime_event(&mut app, true, e); }
        let mut win = Win::new(HWND::default(), 96, false);
        let (tx, rx) = std::sync::mpsc::channel::<mcp::Cmd>();
        handle(Act::Create, &mut app, &mut win, &tx);
        let sent: Vec<String> = rx.try_iter().filter_map(|c| if let mcp::Cmd::Create(_, body, _, _) = c { body["subject"].as_str().map(String::from) } else { None }).collect();
        assert_eq!(sent, vec!["周会yiba".to_string()]);
    }
}

#[cfg(test)]
mod gensm_tests {
    //! 2.0.13: the two bugs reported with the Chinese review (issue #2, Windows 11 26H2)
    use super::*;
    use super::fixes_205::{app205, hits_of};

    /// bug A: "the window cannot be moved". Only the brand of a pinned flyout was a drag handle
    #[test]
    fn g13_the_header_is_a_drag_handle_pinned_or_not() {
        for pinned in [false, true] {
            let mut a = app205(&[]);
            a.pinned = pinned;
            let hits = hits_of(&a);
            let drag: Vec<&ui::R> = hits.iter().filter(|(_, x)| *x == Act::BeginDrag).map(|(r, _)| r).collect();
            assert_eq!(drag.len(), 1, "one drag handle, pinned {pinned}");
            let r = drag[0];
            let first_btn = hits.iter().filter(|(r, x)| *x == Act::FreeSlots && r.y < 40.0).map(|(r, _)| r.x).next().expect("header button");
            assert!(r.x <= 6.0 && r.y <= 2.0 && r.h >= 36.0, "{r:?}");
            assert!(r.x + r.w >= first_btn - 8.0 && r.x + r.w <= first_btn, "up to the first header button: {r:?} / {first_btn}");
        }
    }

    #[test]
    fn g13_a_press_on_the_handle_starts_a_move_pinned_or_not() {
        assert!(starts_drag(false, Some(&Act::BeginDrag), true));
        assert!(!starts_drag(true, Some(&Act::BeginDrag), true), "never in an offscreen run");
        assert!(!starts_drag(false, Some(&Act::Pin), true));
        assert!(!starts_drag(false, None, true));
    }

    /// review of 2.0.13: a quick click handled after the button went up must not start a move
    /// loop that follows the cursor with no button held
    #[test]
    fn g13_no_move_loop_once_the_button_is_up() {
        assert!(!starts_drag(false, Some(&Act::BeginDrag), false));
    }

    fn dpi_ev(d: u32, l: i32) -> Ev { Ev::Dpi(d, Some(RECT { left: l, top: 0, right: l + 460, bottom: 760 })) }
    fn dpis(evs: &[Ev]) -> Vec<u32> { evs.iter().filter_map(|e| if let Ev::Dpi(d, _) = e { Some(*d) } else { None }).collect() }

    /// review of 2.0.13 (a): two DPI changes in one batch (out and back across monitors) were
    /// both replayed, each move re-triggering the other: only the last one is applied
    #[test]
    fn g13_a_batch_applies_only_its_last_dpi_change() {
        let out = last_dpi_only(vec![dpi_ev(96, 1930), Ev::Leave, dpi_ev(144, 1900), Ev::Sync]);
        assert_eq!(dpis(&out), vec![144], "only the last DPI event");
        assert_eq!(out.len(), 3, "other events kept");
        assert!(matches!(out[0], Ev::Leave) && matches!(out[2], Ev::Sync), "in their order");
        assert_eq!(dpis(&last_dpi_only(vec![Ev::Leave])), Vec::<u32>::new());
    }

    /// review of 2.0.13 (b): one crossing from a 150 % to a 100 % monitor during a drag. The
    /// queued crossing-time rect is dropped; one resize at the dropped place, kept inside the
    /// work area of the monitor it was dropped on
    #[test]
    fn g13_a_drop_across_scales_keeps_the_dropped_place() {
        let mut q = vec![dpi_ev(96, 1925)];
        assert_eq!(take_queued_dpi(&mut q), 1);
        assert!(q.is_empty(), "the crossing-time suggestion is never replayed");
        let work_b = (1920, 0, 3840, 1040);
        let got = drop_settle(144, 96, (2400, 100, 690, 1140), (460.0, 760.0), work_b);
        assert_eq!(got, Some(((2400, 100, 460, 760), (460.0, 760.0))), "dropped place, size of the new scale");
        // dropped near the far edge: pulled inside that monitor's work area
        let got = drop_settle(144, 96, (3600, 500, 690, 1140), (460.0, 760.0), work_b);
        assert_eq!(got, Some(((3380, 280, 460, 760), (460.0, 760.0))));
        let mut a = app205(&[]);
        let (x, y, _, _) = got.unwrap().0;
        assert!(after_drag(&mut a, (100, 100), (x, y)));
        assert_eq!((a.st.detached_left, a.st.detached_top), (Some(3380), Some(280)), "the saved place is the dropped one");
    }

    /// review of 2.0.13 (c): out to a 100 % monitor and back to the 150 % one in one drag. Both
    /// queued events are dropped, nothing is resized, the dropped place and size are kept
    #[test]
    fn g13_out_and_back_in_one_drag_changes_nothing_but_the_place() {
        let mut q = vec![dpi_ev(96, 1925), Ev::Leave, dpi_ev(144, 1890)];
        assert_eq!(take_queued_dpi(&mut q), 2);
        assert_eq!(dpis(&q), Vec::<u32>::new(), "no DPI event left to replay");
        assert_eq!(q.len(), 1, "other events kept");
        let work_a = (0, 0, 1920, 1200);
        assert_eq!(drop_settle(144, 144, (500, 40, 690, 1140), (460.0, 760.0), work_a), None, "same scale, same size: no resize");
        let mut a = app205(&[]);
        assert!(after_drag(&mut a, (1200, 40), (500, 40)));
        assert_eq!((a.st.detached_left, a.st.detached_top), (Some(500), Some(40)));
    }

    /// hand check of 2.0.13: hidden on a 100 % monitor, reopened on a 150 % one, the first reopen
    /// was gigantic. place() sizes the window for the target scale, then the WM_DPICHANGED that
    /// Windows sends inside its SetWindowPos (a rect scaled 1.5x again) was replayed by the loop.
    /// No DPI change queued before place() returns is kept.
    #[test]
    fn g13_place_drops_the_scale_change_its_own_move_caused() {
        QUEUE.with(|q| { let mut q = q.borrow_mut(); q.clear(); q.push(dpi_ev(144, 0)); q.push(Ev::Leave); });
        let mut a = app205(&[]);
        let _ = place(HWND::default(), &mut a, false, Some((10, 10)));
        let (left, n) = QUEUE.with(|q| { let q = q.borrow(); (dpis(&q), q.len()) });
        QUEUE.with(|q| q.borrow_mut().clear());
        assert_eq!(left, Vec::<u32>::new(), "the scale change of place()'s own move is never replayed");
        assert_eq!(n, 1, "other events kept");
    }

    /// the drop's own resize (drop_settle's size is already the scale it has) leaves no DPI
    /// change queued for the next batch either
    #[test]
    fn g13_the_drop_settle_resize_leaves_no_scale_change_to_replay() {
        QUEUE.with(|q| { let mut q = q.borrow_mut(); q.clear(); q.push(dpi_ev(96, 2400)); q.push(Ev::Sync); });
        settle_rect(HWND::default(), (2400, 100, 460, 760));
        let (left, n) = QUEUE.with(|q| { let q = q.borrow(); (dpis(&q), q.len()) });
        QUEUE.with(|q| q.borrow_mut().clear());
        assert_eq!(left, Vec::<u32>::new());
        assert_eq!(n, 1, "other events kept");
    }

    /// a DPI change already taken into the batch is older than a place done later in that batch
    /// (a show): it is never replayed over the size place() gave
    #[test]
    fn g13_a_dpi_change_after_a_show_in_the_same_batch_is_stale() {
        let g0 = place_gen();
        assert!(!dpi_stale(false, g0), "no show, no drop: applied");
        assert!(dpi_stale(true, g0), "after a drop");
        let mut a = app205(&[]);
        let _ = place(HWND::default(), &mut a, false, Some((10, 10)));
        QUEUE.with(|q| q.borrow_mut().clear());
        assert!(dpi_stale(false, g0), "after a show in the same batch");
    }

    /// The same on this PC's screens when two have different scales: a window that is never shown,
    /// hidden on one monitor and placed by place() on the other (both ways), keeps the size of
    /// the target scale and leaves no scale change to replay. Skipped (printed) with one scale.
    #[test]
    fn g13_place_across_real_monitors_of_two_scales_keeps_the_target_size() {
        unsafe extern "system" fn collect(m: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> windows::core::BOOL {
            let v = &mut *(lp.0 as *mut Vec<(RECT, u32)>);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let (mut dx, mut dy) = (96u32, 96u32);
            if GetMonitorInfoW(m, &mut mi).as_bool() && GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() { v.push((mi.rcWork, dx)); }
            windows::core::BOOL(1)
        }
        unsafe {
            let old = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let mut mons: Vec<(RECT, u32)> = Vec::new();
            let _ = EnumDisplayMonitors(None, None, Some(collect), LPARAM(&mut mons as *mut _ as isize));
            let lo = mons.iter().min_by_key(|m| m.1).copied();
            let hi = mons.iter().max_by_key(|m| m.1).copied();
            let (Some(lo), Some(hi)) = (lo, hi) else { eprintln!("g13 real monitors: no monitor, skipped"); return; };
            if lo.1 == hi.1 { eprintln!("g13 real monitors: one scale only ({}), skipped", lo.1); let _ = SetThreadDpiAwarenessContext(old); return; }
            let hinst: HINSTANCE = GetModuleHandleW(None).unwrap().into();
            let cls = w!("FlashCalRsDpiTest");
            let wc = WNDCLASSEXW { cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32, lpfnWndProc: Some(wndproc), hInstance: hinst, lpszClassName: cls, ..Default::default() };
            RegisterClassExW(&wc);
            let mut seen = Vec::new();
            for (from, to) in [(lo, hi), (hi, lo)] {
                // created hidden on the first monitor (WS_VISIBLE never set, ShowWindow never called)
                let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, cls, w!("t"), WS_POPUP, from.0.left + 10, from.0.top + 10, 460, 760, None, None, Some(hinst), None).unwrap();
                QUEUE.with(|q| q.borrow_mut().clear());
                let mut a = app205(&[]);
                let anchor = ((to.0.left + to.0.right) / 2, (to.0.top + to.0.bottom) / 2);
                let dpi = place(hwnd, &mut a, false, Some(anchor));
                let left = QUEUE.with(|q| { let v = dpis(&q.borrow()); q.borrow_mut().clear(); v });
                let mut wr = RECT::default();
                let _ = GetWindowRect(hwnd, &mut wr);
                let visible = IsWindowVisible(hwnd).as_bool();
                let _ = DestroyWindow(hwnd);
                let k = to.1 as f32 / 96.0;
                let want = fit_size(((460.0 * k).round() as i32, (760.0 * k).round() as i32), (to.0.left, to.0.top, to.0.right, to.0.bottom), (10.0 * k).round() as i32);
                seen.push((from.1, to.1, wr.right - wr.left, wr.bottom - wr.top, left.clone()));
                assert!(!visible, "never shown");
                assert_eq!(dpi, to.1, "the target monitor's scale");
                assert_eq!((wr.right - wr.left, wr.bottom - wr.top), want, "{} -> {} DPI: the size of the target scale", from.1, to.1);
                assert_eq!(left, Vec::<u32>::new(), "{} -> {} DPI: no scale change left to replay over place()'s size", from.1, to.1);
            }
            let _ = SetThreadDpiAwarenessContext(old);
            eprintln!("g13 real monitors: {seen:?}");
        }
    }

    #[test]
    fn g13_the_drag_handle_shows_the_move_cursor() {
        assert_eq!(cursor_for(Some(&Act::BeginDrag)), Cur::Move);
        assert_eq!(cursor_for(Some(&Act::Pin)), Cur::Hand);
        assert_eq!(cursor_for(Some(&Act::Swallow)), Cur::Arrow);
        assert_eq!(cursor_for(Some(&Act::CloseOverlay)), Cur::Arrow);
        assert_eq!(cursor_for(None), Cur::Arrow);
    }

    #[test]
    fn g13_moving_an_unpinned_flyout_pins_it_where_it_was_dropped() {
        let mut a = app205(&[]);
        assert!(!a.pinned);
        assert!(after_drag(&mut a, (10, 10), (300, 200)), "settings to save");
        assert!(a.pinned && a.st.is_pinned, "moved: it stays where it was put");
        assert_eq!((a.st.detached_left, a.st.detached_top), (Some(300), Some(200)));
        // a pinned flyout moved again: the new place is kept
        assert!(after_drag(&mut a, (300, 200), (40, 50)));
        assert_eq!((a.st.detached_left, a.st.detached_top), (Some(40), Some(50)));
        // a press on the header with no move: an unpinned flyout stays as it was
        let mut b = app205(&[]);
        assert!(!after_drag(&mut b, (10, 10), (10, 10)));
        assert!(!b.pinned && !b.st.is_pinned && b.st.detached_left.is_none());
    }

    fn drawn_of(a: &App) -> Vec<String> {
        let g = Gfx::new(false).expect("gfx");
        crate::gfx::DRAWN.with(|d| d.borrow_mut().clear());
        let _ = g.render_offscreen(a.w as u32, a.h as u32, 96.0, &mut |g| { let mut f = Frame::new((-1.0, -1.0)); a.draw(g, &mut f); });
        crate::gfx::DRAWN.with(|d| d.borrow().clone())
    }

    /// bug B: hidden by a click outside, "no apparent way to bring it back"
    #[test]
    fn g13_the_first_hide_by_a_click_away_explains_how_to_reopen_once() {
        let mut st = model::Settings::default();
        assert!(!st.reopen_hint_shown);
        assert!(!reopen_hint_due(&st, HideBy::Toggle, false), "hidden by the icon or the shortcut: the user knows the way back");
        assert!(!reopen_hint_due(&st, HideBy::ClickAway, true), "never in an offscreen run");
        assert!(reopen_hint_due(&st, HideBy::ClickAway, false));
        note_reopen_hint(&mut st, Said::Toast);
        assert!(st.reopen_hint_shown, "saved: once per install");
        assert!(!reopen_hint_due(&st, HideBy::Escape, false), "once");
        let st2 = model::Settings::default();
        assert!(reopen_hint_due(&st2, HideBy::Escape, false));
        let st3 = model::Settings::default();
        assert!(!reopen_hint_due(&st3, HideBy::Action, false), "hidden by a Join or a Chat that opened: the user is in a meeting, no notification on top");
        assert!(!st3.reopen_hint_shown, "kept for the next click away");
        // an upgrade from 2.0.12 (no such field in settings.json) sees it once too
        let old: model::Settings = serde_json::from_str(r#"{"language":"zh-Hans","isPinned":false}"#).unwrap();
        assert!(!old.reopen_hint_shown && old.hotkey_warned.is_empty());
    }

    #[test]
    fn g13_the_reopen_hint_names_the_shortcut_only_when_it_works_in_every_language() {
        for l in i18n::LANGS {
            let t = i18n::tr(l);
            let (title, body) = reopen_hint_text(&t, Some("Ctrl+Alt+C"));
            assert!(!title.is_empty() && body.contains("Ctrl+Alt+C") && body.contains('^') && !body.contains("{}"), "{l}: {body}");
            let (_, b2) = reopen_hint_text(&t, None);
            assert!(!b2.contains("Ctrl+Alt+C") && !b2.contains("{}") && b2.contains('^'), "{l}: {b2}");
            assert!(!t.x.taskbar_settings.is_empty(), "{l}");
        }
        let t = i18n::tr("zh-Hans");
        assert_eq!(reopen_hint_text(&t, Some("Ctrl+Alt+C")).0, "FlashCal 仍在运行");
        assert_eq!(reopen_hint_text(&i18n::tr("en"), Some("Ctrl+Alt+C")).0, "FlashCal is still running");
    }

    #[test]
    fn g13_a_shortcut_taken_by_another_app_is_said_once_per_shortcut() {
        let mut st = model::Settings::default();
        assert!(hotkey_warning_due(&mut st, "Ctrl+Alt+C", false));
        note_hotkey_warned(&mut st, "Ctrl+Alt+C", Said::Toast);
        assert!(!hotkey_warning_due(&mut st, "Ctrl+Alt+C", false), "not at every start");
        assert!(hotkey_warning_due(&mut st, "Ctrl+Alt+K", false), "another shortcut taken: said again");
        note_hotkey_warned(&mut st, "Ctrl+Alt+K", Said::Toast);
        assert!(!hotkey_warning_due(&mut st, "Ctrl+Alt+K", true));
        assert!(st.hotkey_warned.is_empty(), "registered: a later conflict is said again");
        assert!(hotkey_warning_due(&mut st, "Ctrl+Alt+K", false));
    }

    #[test]
    fn g13_the_shortcut_toast_names_the_shortcut_in_every_language() {
        for l in i18n::LANGS {
            let (title, body) = hotkey_taken_text(&i18n::tr(l), "Ctrl+Alt+C");
            assert!(title.contains("Ctrl+Alt+C") && !body.is_empty() && !body.contains("{}") && !title.contains("{}"), "{l}: {title} / {body}");
        }
    }

    #[test]
    fn g13_settings_say_when_the_shortcut_is_not_registered() {
        let mut a = app205(&[]);
        a.pop = ui::Pop::Settings;
        a.hotkey_ok = false;
        let d = drawn_of(&a);
        assert!(d.iter().any(|s| s == a.tr.s.shortcut_conflict), "{d:?}");
        a.hotkey_ok = true;
        assert!(!drawn_of(&a).iter().any(|s| s == a.tr.s.shortcut_conflict));
    }

    #[test]
    fn g13_the_handle_and_the_header_buttons_have_a_tooltip() {
        let a = app205(&[]);
        for act in [Act::BeginDrag, Act::Pin, Act::Refresh, Act::Settings, Act::Calendars, Act::FreeSlots] { assert!(a.tip_text(&act).map(|s| !s.is_empty()).unwrap_or(false), "{act:?}"); }
        assert_eq!(a.tip_text(&Act::Pin), Some(a.tr.s.pin_title));
        assert_eq!(a.tip_text(&Act::BeginDrag), Some(a.tr.x.move_hint));
        assert!(a.tip_text(&Act::Today).is_none());
        // drawn once the pointer has rested on it, and part of the chrome's cache key
        let mut b = app205(&[]);
        b.tip = Some(Act::BeginDrag);
        assert!(drawn_of(&b).iter().any(|s| s == b.tr.x.move_hint));
        assert!(!drawn_of(&a).iter().any(|s| s == b.tr.x.move_hint));
        assert_ne!(a.base_key(None), b.base_key(None));
    }

    #[test]
    fn g13_a_tooltip_follows_the_header_only() {
        let a = app205(&[]);
        let hits = hits_of(&a);
        assert_eq!(header_tip_act(&hits, (60.0, 20.0), false), Some(Act::BeginDrag));
        let pin = hits.iter().find(|(_, x)| *x == Act::Pin).unwrap().0;
        assert_eq!(header_tip_act(&hits, (pin.x + 5.0, pin.y + 5.0), false), Some(Act::Pin));
        assert_eq!(header_tip_act(&hits, (60.0, 300.0), false), None, "nothing in the body");
    }

    #[test]
    fn n14_no_tooltip_behind_a_menu_opened_by_a_click() {
        // 2.0.13 review: a click less than 600 ms after the pointer rested on a header button
        // opened its menu, then the tooltip appeared behind it
        let mut a = app205(&[]);
        let hits = hits_of(&a);
        let s = hits.iter().find(|(_, x)| *x == Act::Settings).unwrap().0;
        let p = (s.x + 5.0, s.y + 5.0);
        assert_eq!(header_tip_act(&hits, p, a.tips_blocked()), Some(Act::Settings));
        // the press forgets the tooltip that waited (its timer is killed with it)
        let (mut at, mut tip) = (Some(Act::Settings), Some(Act::Pin));
        tip_press(&mut at, &mut tip);
        assert_eq!((at, tip), (None, None));
        // the click opened Settings: no tooltip over the header while it is open
        a.pop = ui::Pop::Settings;
        assert_eq!(header_tip_act(&hits, p, a.tips_blocked()), None);
        assert_eq!(tip_due(true, Some(Act::Settings), a.tips_blocked()), None, "a timer already running shows nothing");
        a.pop = ui::Pop::None;
        a.slots_open = true;
        assert_eq!(header_tip_act(&hits, p, a.tips_blocked()), None, "the free slots panel");
        a.slots_open = false;
        assert_eq!(tip_due(true, Some(Act::Settings), a.tips_blocked()), Some(Act::Settings));
        assert_eq!(tip_due(false, Some(Act::Settings), false), None, "hidden");
    }

    #[test]
    fn n14_the_notification_name_is_registered_before_the_startup_notification() {
        // a brand-new install: Windows drops a notification sent before FlashCal registered
        // its name (AUMID)
        let src = include_str!("main.rs");
        let reg = src.find("notify::register_aumid();").expect("registered");
        let said = src.find("hotkey_taken_text(&app.tr, &chord)").expect("startup notification");
        assert!(reg < said, "register_aumid at byte {reg}, the shortcut notification at byte {said}");
    }

    #[test]
    fn n14_a_one_time_notification_is_marked_only_once_it_was_said() {
        let mut st = model::Settings::default();
        assert!(reopen_hint_due(&st, HideBy::ClickAway, false));
        note_reopen_hint(&mut st, said_by(false, false));
        assert!(!st.reopen_hint_shown, "neither a notification nor a balloon: said at the next click away");
        assert!(reopen_hint_due(&st, HideBy::ClickAway, false));
        note_reopen_hint(&mut st, said_by(false, true));
        assert!(st.reopen_hint_shown, "a tray balloon said it");
        assert!(!reopen_hint_due(&st, HideBy::Escape, false), "once");
        let mut st = model::Settings::default();
        assert!(hotkey_warning_due(&mut st, "Ctrl+Alt+C", false));
        note_hotkey_warned(&mut st, "Ctrl+Alt+C", Said::Nowhere);
        assert!(hotkey_warning_due(&mut st, "Ctrl+Alt+C", false), "not said: said at the next start");
        note_hotkey_warned(&mut st, "Ctrl+Alt+C", said_by(true, false));
        assert!(!hotkey_warning_due(&mut st, "Ctrl+Alt+C", false), "said once");
        // the log says where it went
        assert_eq!(said_by(true, true), Said::Toast);
        assert_eq!(Said::Toast.log(), "said in a notification");
        assert_eq!(Said::Balloon.log(), "said in a tray balloon");
        assert!(Said::Nowhere.log().starts_with("not shown"));
    }
}
#[cfg(test)]
mod ics_only_2015 {
    //! 2.0.15: FlashCal with ICS feeds only (no Work IQ, so no Microsoft 365 account) shows no
    //! Outlook link it cannot serve; with Work IQ the links stay, a failed sync included
    use super::*;
    use super::fixes_205::{app205, hits_of};

    fn feed(id: &str) -> model::IcsFeed { model::IcsFeed { id: id.into(), name: id.into(), color_preset: "preset4".into(), enabled: true, protected_url: Some("opaque".into()), ..Default::default() } }
    fn drawn(a: &App) -> Vec<String> {
        let g = Gfx::new(false).expect("gfx");
        crate::gfx::DRAWN.with(|d| d.borrow_mut().clear());
        let _ = g.render_offscreen(a.w as u32, a.h as u32, 96.0, &mut |g| { let mut f = Frame::new((-1.0, -1.0)); a.draw(g, &mut f); });
        crate::gfx::DRAWN.with(|d| d.borrow().clone())
    }
    fn app(has_workiq: bool, ics: bool, failed: bool) -> App {
        let mut a = app205(&[]);
        a.st.language = "en".into();
        a.tr = crate::i18n::tr("en");
        if ics { a.st.ics_feeds = vec![feed("f1")]; }
        a.has_workiq = has_workiq;
        if failed { a.sync_failed = true; a.cache.sync_failed = true; a.cache.last_error = Some("workiq:exited".into()); }
        a
    }
    /// (an Open Outlook hit, the Open Outlook text drawn)
    fn open_outlook(a: &App) -> (bool, bool) {
        (hits_of(a).iter().any(|(_, x)| *x == Act::OpenOutlook), drawn(a).iter().any(|s| s == a.tr.open_outlook))
    }

    #[test]
    fn f15_ics_only_footer_has_no_open_outlook() {
        assert_eq!(open_outlook(&app(false, true, false)), (false, false), "no Microsoft 365: no Outlook link to open");
    }

    #[test]
    fn f15_m365_only_footer_keeps_open_outlook() {
        assert_eq!(open_outlook(&app(true, false, false)), (true, true));
    }

    #[test]
    fn f15_m365_and_ics_footer_keeps_open_outlook() {
        assert_eq!(open_outlook(&app(true, true, false)), (true, true));
    }

    #[test]
    fn f15_a_failed_sync_never_hides_open_outlook() {
        assert_eq!(open_outlook(&app(true, false, true)), (true, true), "an expired session or a failed sync is not ICS-only");
    }

    /// the new event sheet is reachable with ICS feeds only (+ is not gated): its Outlook link goes too
    #[test]
    fn f15_ics_only_new_event_sheet_has_no_more_in_outlook() {
        for (wiq, want) in [(false, (false, false)), (true, (true, true))] {
            let mut a = app(wiq, true, false);
            open_create(&mut a);
            assert_eq!(a.pop, ui::Pop::Create);
            let got = (hits_of(&a).iter().any(|(_, x)| *x == Act::MoreInOutlook), drawn(&a).iter().any(|s| s == a.tr.s.more_in_outlook));
            assert_eq!(got, want, "Work IQ {wiq}");
        }
    }

    /// the footer sits in the cached chrome layer: its key follows what it draws from
    #[test]
    fn f15_the_chrome_redraws_when_work_iq_changes() {
        let mut b = app(true, true, false);
        let k = b.base_key(None);
        b.has_workiq = false;
        assert_ne!(b.base_key(None), k);
    }

    /// guard: the shortcut hides a pinned flyout; it stays pinned at its saved place for the reopen
    #[test]
    fn f15_shortcut_hide_keeps_a_pinned_flyout_pinned_where_it_was() {
        let mut a = app(false, true, false);
        a.pinned = true; a.st.is_pinned = true;
        a.st.detached_left = Some(1200); a.st.detached_top = Some(80);
        let mut win = Win::new(HWND::default(), 96, false);
        win.visible = true;
        on_hotkey(&mut win, &mut a);
        assert!(!win.visible, "hidden by the shortcut");
        assert!(a.pinned && a.st.is_pinned);
        assert_eq!((a.st.detached_left, a.st.detached_top), (Some(1200), Some(80)));
        a.reopen_fresh();
        assert!(a.pinned && a.st.is_pinned, "a fresh reopen keeps the pin");
        assert_eq!((a.st.detached_left, a.st.detached_top), (Some(1200), Some(80)), "and the place");
    }
}
