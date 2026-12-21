//! Where the pinned FlashCal icon sits on the taskbar, read through UI Automation, so the
//! shortcut opens the flyout above it exactly like a click on the icon. The taskbar button's
//! AutomationId is "Appid: <AUMID>" (language independent; v1.3 and 2.0 share FlashCal.App).
//! Looked up on a background thread and cached: the shortcut itself stays a 9 ms open.
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONULL};
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

static CACHE: Mutex<Option<(i32, i32)>> = Mutex::new(None);
static BUSY: AtomicBool = AtomicBool::new(false);

/// Last known centre of the pinned icon (screen px), if it is pinned
pub fn cached() -> Option<(i32, i32)> { *CACHE.lock().unwrap() }

/// The taskbar was re-created (Explorer restart): the cached point may be stale
pub fn invalidate() { *CACHE.lock().unwrap() = None; }

/// Re-read the icon position in the background (startup, after each open, display change)
pub fn refresh_async() {
    if BUSY.swap(true, Ordering::SeqCst) { return; }
    let spawned = std::thread::Builder::new().name("taskbar-icon".into()).spawn(|| {
        let p = find(crate::notify::AUMID);
        *CACHE.lock().unwrap() = p;
        BUSY.store(false, Ordering::SeqCst);
    });
    // a thread that could not start must not leave the lookup marked busy forever
    if spawned.is_err() { BUSY.store(false, Ordering::SeqCst); }
}

fn bstr_variant(s: &str) -> VARIANT {
    VARIANT { Anonymous: VARIANT_0 { Anonymous: ManuallyDrop::new(VARIANT_0_0 {
        vt: VT_BSTR, wReserved1: 0, wReserved2: 0, wReserved3: 0,
        Anonymous: VARIANT_0_0_0 { bstrVal: ManuallyDrop::new(BSTR::from(s)) },
    }) } }
}

/// Centre of the taskbar button for this AUMID on the taskbar of the monitor under the mouse,
/// else on any taskbar. None when the app is not pinned (or the taskbar has no UIA tree).
pub fn find(aumid: &str) -> Option<(i32, i32)> {
    // balanced on this thread (UI Automation lookups run on short-lived threads)
    let _com = crate::util::Com::mta();
    unsafe {
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        let mut v = bstr_variant(&format!("Appid: {aumid}"));
        let cond = uia.CreatePropertyCondition(UIA_AutomationIdPropertyId, &v);
        ManuallyDrop::drop(&mut (*v.Anonymous.Anonymous).Anonymous.bstrVal);
        let cond = cond.ok()?;
        let mut bars: Vec<HWND> = vec![];
        if let Ok(h) = FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) { bars.push(h); }
        let mut prev: Option<HWND> = None;
        while let Ok(h) = FindWindowExW(None, prev, w!("Shell_SecondaryTrayWnd"), PCWSTR::null()) {
            if h.is_invalid() { break; }
            bars.push(h);
            prev = Some(h);
        }
        let mut cursor = POINT::default();
        let _ = GetCursorPos(&mut cursor);
        let here = MonitorFromPoint(cursor, MONITOR_DEFAULTTONULL);
        let mut found: Vec<((i32, i32), bool)> = vec![];
        for h in bars {
            let Ok(root) = uia.ElementFromHandle(h) else { continue };
            let Ok(el) = root.FindFirst(TreeScope_Descendants, &cond) else { continue };
            let Ok(r) = el.CurrentBoundingRectangle() else { continue };
            if r.right <= r.left || r.bottom <= r.top { continue; }
            let c = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
            found.push((c, MonitorFromPoint(POINT { x: c.0, y: c.1 }, MONITOR_DEFAULTTONULL) == here));
        }
        found.iter().find(|f| f.1).or(found.first()).map(|f| f.0)
    }
}
