//! Where the pinned FlashCal icon sits on the taskbar, read through UI Automation, so the
//! shortcut opens the flyout above it exactly like a click on the icon. The taskbar button's
//! AutomationId is "Appid: <AUMID>" (language independent; v1.3 and 2.0 share FlashCal.App).
//! Looked up on a background thread and cached: the shortcut itself stays a 9 ms open.
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONULL};
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// the pinned icon's centre on every taskbar that shows it (one per monitor)
static CACHE: Mutex<Vec<(i32, i32)>> = Mutex::new(Vec::new());
/// bumped when the taskbar is re-created: a lookup started before publishes nothing
static GEN: AtomicU64 = AtomicU64::new(0);
static RUNS: Mutex<Runs> = Mutex::new(Runs { busy: false, again: false });

/// The lookup thread's state, changed under one lock: a re-creation seen while a lookup runs
/// (`again`) is never lost between the thread's last check and its going idle
#[derive(Debug, Default)]
struct Runs { busy: bool, again: bool }
impl Runs {
    /// true: the caller starts the lookup thread (none runs)
    fn start(&mut self) -> bool { if self.busy { false } else { self.busy = true; self.again = false; true } }
    /// the taskbar changed: a running lookup runs once more when it ends
    fn changed(&mut self) { if self.busy { self.again = true; } }
    /// a lookup ended: true to run once more, else the thread is idle from now
    fn ended(&mut self) -> bool { if self.again { self.again = false; true } else { self.busy = false; false } }
}

/// Last known centre of the pinned icon (screen px) on the monitor under the mouse now, else
/// on any taskbar; None when it is not pinned (2.0.5: chosen at the press, not at the lookup)
pub fn cached() -> Option<(i32, i32)> {
    let pts = CACHE.lock().unwrap().clone();
    let here = unsafe { let mut c = POINT::default(); let _ = GetCursorPos(&mut c); MonitorFromPoint(c, MONITOR_DEFAULTTONULL) };
    pick(&pts, |p| unsafe { MonitorFromPoint(POINT { x: p.0, y: p.1 }, MONITOR_DEFAULTTONULL) } == here)
}

/// The icon on the monitor where the press happened, else the first one found
pub fn pick(pts: &[(i32, i32)], on_this_monitor: impl Fn((i32, i32)) -> bool) -> Option<(i32, i32)> {
    pts.iter().copied().find(|p| on_this_monitor(*p)).or(pts.first().copied())
}

/// The taskbar was re-created (Explorer restart): the cached points may be stale
pub fn invalidate() {
    let mut c = CACHE.lock().unwrap();
    GEN.fetch_add(1, Ordering::SeqCst);
    c.clear();
    // a lookup running now reads the old taskbar: one more after it
    RUNS.lock().unwrap().changed();
}

/// The points of a lookup started at generation `at`, kept only if no re-creation came since
fn publish(at: u64, p: Vec<(i32, i32)>) -> bool {
    let mut c = CACHE.lock().unwrap();
    if GEN.load(Ordering::SeqCst) != at { return false; }
    *c = p;
    true
}

/// Re-read the icon position in the background (startup, after each open, display change)
pub fn refresh_async() {
    if !RUNS.lock().unwrap().start() { return; }
    let spawned = std::thread::Builder::new().name("taskbar-icon".into()).spawn(|| {
        loop {
            let at = GEN.load(Ordering::SeqCst);
            let p = find_all(crate::notify::AUMID);
            publish(at, p);
            if !RUNS.lock().unwrap().ended() { break; }
        }
    });
    // a thread that could not start must not leave the lookup marked busy forever
    if spawned.is_err() { *RUNS.lock().unwrap() = Runs::default(); }
}

fn bstr_variant(s: &str) -> VARIANT {
    VARIANT { Anonymous: VARIANT_0 { Anonymous: ManuallyDrop::new(VARIANT_0_0 {
        vt: VT_BSTR, wReserved1: 0, wReserved2: 0, wReserved3: 0,
        Anonymous: VARIANT_0_0_0 { bstrVal: ManuallyDrop::new(BSTR::from(s)) },
    }) } }
}

/// Centre of the taskbar button for this AUMID on the taskbar of the monitor under the mouse,
/// else on any taskbar. None when the app is not pinned (or the taskbar has no UIA tree).
/// Used by the live test only: the app reads the cached list through `cached()`.
#[cfg(test)]
pub fn find(aumid: &str) -> Option<(i32, i32)> {
    let pts = find_all(aumid);
    let here = unsafe { let mut c = POINT::default(); let _ = GetCursorPos(&mut c); MonitorFromPoint(c, MONITOR_DEFAULTTONULL) };
    pick(&pts, |p| unsafe { MonitorFromPoint(POINT { x: p.0, y: p.1 }, MONITOR_DEFAULTTONULL) } == here)
}

/// Centres of the taskbar buttons for this AUMID, one per taskbar that shows it
pub fn find_all(aumid: &str) -> Vec<(i32, i32)> {
    // balanced on this thread (UI Automation lookups run on short-lived threads)
    let _com = crate::util::Com::mta();
    unsafe {
        let Ok(uia) = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER) else { return vec![] };
        let mut v = bstr_variant(&format!("Appid: {aumid}"));
        let cond = uia.CreatePropertyCondition(UIA_AutomationIdPropertyId, &v);
        ManuallyDrop::drop(&mut (*v.Anonymous.Anonymous).Anonymous.bstrVal);
        let Ok(cond) = cond else { return vec![] };
        let mut bars: Vec<HWND> = vec![];
        if let Ok(h) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) { bars.push(h); }
        let mut prev: Option<HWND> = None;
        while let Ok(h) = FindWindowExW(None, prev, w!("Shell_SecondaryTrayWnd"), PCWSTR::null()) {
            if h.is_invalid() { break; }
            bars.push(h);
            prev = Some(h);
        }
        let mut found: Vec<(i32, i32)> = vec![];
        for h in bars {
            let Ok(root) = uia.ElementFromHandle(h) else { continue };
            let Ok(el) = root.FindFirst(TreeScope_Descendants, &cond) else { continue };
            let Ok(r) = el.CurrentBoundingRectangle() else { continue };
            if r.right <= r.left || r.bottom <= r.top { continue; }
            found.push(((r.left + r.right) / 2, (r.top + r.bottom) / 2));
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tek2_the_icon_is_the_one_on_the_monitor_of_the_press() {
        let pts = [(900, 1050), (2800, 1050)];
        // the mouse moved to the second monitor after the lookup: its taskbar's icon
        assert_eq!(pick(&pts, |p| p.0 > 1920), Some((2800, 1050)));
        assert_eq!(pick(&pts, |p| p.0 <= 1920), Some((900, 1050)));
        // a monitor without the icon on its taskbar: any taskbar's icon
        assert_eq!(pick(&pts, |_| false), Some((900, 1050)));
        assert_eq!(pick(&[], |_| true), None);
    }

    #[test]
    fn l205_a_lookup_started_before_explorer_restarted_is_dropped() {
        let g = GEN.load(Ordering::SeqCst);
        invalidate();
        assert!(!publish(g, vec![(900, 1050)]), "the old taskbar's point is not published");
        assert!(CACHE.lock().unwrap().is_empty());
        let g2 = GEN.load(Ordering::SeqCst);
        assert!(publish(g2, vec![(910, 1050)]));
        assert_eq!(*CACHE.lock().unwrap(), vec![(910, 1050)]);
    }

    #[test]
    fn last_a_taskbar_change_is_never_lost_while_the_lookup_goes_idle() {
        let mut r = Runs::default();
        assert!(r.start(), "idle: a refresh starts the lookup");
        assert!(!r.start(), "one lookup at a time");
        // Explorer restarts while the lookup runs: it runs once more, then goes idle
        r.changed();
        assert!(r.ended());
        assert!(!r.ended());
        // the change lands just after it went idle: nothing is pending, and the refresh that
        // follows the change starts a new lookup (never dropped as "still busy")
        r.changed();
        assert!(!r.again);
        assert!(r.start());
        assert!(!r.ended() && !r.busy);
    }
}
