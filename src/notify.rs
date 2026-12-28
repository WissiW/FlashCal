//! Reminder toasts (same XML as v1.3 ToastReminderService) and start-with-Windows.

use windows::core::{HSTRING, PCWSTR};
use windows::Data::Xml::Dom::XmlDocument;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::Win32::System::Registry::*;

/// Same ids as v1.3 so the upgrade is invisible: the notification permission (AUMID) and the
/// start-with-Windows entry (Run value "FlashCal") carry over. Data stays in its own folder.
pub const AUMID: &str = "FlashCal.App";
const RUN_VALUE: &str = "FlashCal";
/// Run value of the 2.0 previews (before the public ids), removed on sight
pub const PREVIEW_RUN_VALUE: &str = "FlashCal Native";

/// FLASHCAL_SANDBOX=<name>: every registry write goes under HKCU\Software\FlashCal-Sandbox\<name>
/// (packaging test of the zip-over-1.3 upgrade, which must not touch the real entries)
pub fn sandbox() -> Option<String> { std::env::var("FLASHCAL_SANDBOX").ok().filter(|s| !s.trim().is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')) }
fn reg_path(p: &str) -> String { reg_path_in(sandbox(), p) }
fn reg_path_in(sandbox: Option<String>, p: &str) -> String {
    match sandbox { Some(n) => format!("Software\\FlashCal-Sandbox\\{n}\\{}", p.trim_start_matches("Software\\")), None => p.to_string() }
}
fn run_key() -> String { reg_path("Software\\Microsoft\\Windows\\CurrentVersion\\Run") }

/// Where the Command Palette extension (Microsoft Store) looks for FlashCal: InstallPath = the
/// folder of FlashCal.exe (2.0.10, additive)
const INSTALL_KEY: &str = r"Software\WissiW\FlashCal";

/// At a normal start: InstallPath follows the running exe's folder (never in the read-only
/// --cmdpal-* paths, which return before). Sandboxed runs write under the sandbox root.
pub fn note_install_path() -> Result<bool, String> {
    let exe = std::env::current_exe().map_err(|_| "no exe path".to_string())?;
    let dir = exe.parent().ok_or("no exe folder")?.to_string_lossy().to_string();
    write_install_path_at(&reg_path(INSTALL_KEY), &dir)
}

/// Writes InstallPath under `key` only when it differs (case-blind): Ok(true) written,
/// Ok(false) already right
fn write_install_path_at(key: &str, dir: &str) -> Result<bool, String> {
    if read_str(key, "InstallPath").is_some_and(|cur| cur.to_lowercase() == dir.to_lowercase()) { return Ok(false); }
    let path = wide(key);
    unsafe {
        let mut k = HKEY::default();
        if RegCreateKeyExW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr()), None, None, REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut k, None).is_err() { return Err("registry refused".into()); }
        let ok = set_str(k, "InstallPath", dir);
        let _ = RegCloseKey(k);
        if ok { Ok(true) } else { Err("registry refused".into()) }
    }
}

/// A REG_SZ value under HKCU, None when absent or unreadable
fn read_str(key: &str, name: &str) -> Option<String> {
    let k = wide(key);
    let v = wide(name);
    let mut buf = vec![0u16; 2048];
    let mut len = (buf.len() * 2) as u32;
    let code = unsafe { RegGetValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(v.as_ptr()), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut len)) };
    if code != windows::Win32::Foundation::ERROR_SUCCESS { return None; }
    let n = (len as usize / 2).saturating_sub(1);
    Some(String::from_utf16_lossy(&buf[..n]))
}

#[cfg(test)]
fn delete_tree(key: &str) {
    let k = wide(key);
    unsafe { let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr())); }
}

fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() }

fn set_str(key: HKEY, name: &str, val: &str) -> bool {
    let v = wide(val);
    let bytes = unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 2) };
    let n = wide(name);
    unsafe { RegSetValueExW(key, PCWSTR(n.as_ptr()), None, REG_SZ, Some(bytes)).is_ok() }
}

/// HKCU\Software\Classes\AppUserModelId\FlashCal.App so toasts show "FlashCal" and the icon
/// (v1.3 writes the same key at its start, so a rollback to 1.3 re-points the icon to its own file)
pub fn register_aumid() {
    let ico = crate::model::own_dir().join("flashcal.ico");
    if !ico.exists() { let _ = std::fs::create_dir_all(crate::model::own_dir()); let _ = std::fs::write(&ico, include_bytes!("../assets/flashcal.ico")); }
    let path = wide(&reg_path(&format!("Software\\Classes\\AppUserModelId\\{AUMID}")));
    unsafe {
        let mut k = HKEY::default();
        if RegCreateKeyExW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr()), None, None, REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut k, None).is_ok() {
            let _ = set_str(k, "DisplayName", "FlashCal");
            let _ = set_str(k, "IconUri", &ico.to_string_lossy());
            let _ = RegCloseKey(k);
        }
    }
}

fn esc(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;") }

pub fn toast(title: &str, sub: &str, action: Option<(&str, &str)>) -> windows::core::Result<()> {
    let actions = action.map(|(l, u)| format!(r#"<actions><action content="{}" activationType="protocol" arguments="{}" /></actions>"#, esc(l), esc(u))).unwrap_or_default();
    let xml = format!(r#"<toast scenario="reminder"><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual>{}</toast>"#, esc(title), esc(sub), actions);
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(xml))?;
    let t = ToastNotification::CreateToastNotification(&doc)?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?.Show(&t)
}

/// 2.0.13: a plain notification (not a reminder: it goes to the notification centre after a few
/// seconds), with an optional button that opens a protocol link (Windows Settings)
pub fn hint_toast(title: &str, body: &str, action: Option<(&str, &str)>) -> windows::core::Result<()> {
    let actions = action.map(|(l, u)| format!(r#"<actions><action content="{}" activationType="protocol" arguments="{}" /></actions>"#, esc(l), esc(u))).unwrap_or_default();
    let xml = format!(r#"<toast><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual>{}</toast>"#, esc(title), esc(body), actions);
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(xml))?;
    let t = ToastNotification::CreateToastNotification(&doc)?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?.Show(&t)
}

/// Builds the notifier and a reminder toast without showing it (self-test). Registers nothing:
/// the self-test must not write the shared FlashCal.App key.
#[cfg(feature = "proof")]
pub fn check() -> windows::core::Result<()> {
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(r#"<toast scenario="reminder"><visual><binding template="ToastGeneric"><text>a</text><text>b</text></binding></visual><actions><action content="Join" activationType="protocol" arguments="https://teams.microsoft.com/" /></actions></toast>"#))?;
    let _t = ToastNotification::CreateToastNotification(&doc)?;
    let _n = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))?;
    Ok(())
}

pub fn autostart_enabled() -> bool {
    let k = wide(&run_key());
    let v = wide(RUN_VALUE);
    unsafe { RegGetValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(v.as_ptr()), RRF_RT_REG_SZ, None, None, None).is_ok() }
}

/// v1.3 AutoStartManager.Apply, run at every start: the entry follows the setting and points
/// at this exe (so a zip over the 1.3 folder keeps the same entry). The preview entry goes.
/// Off only removes an entry that points at this exe: after a rollback to 1.3, the entry is v1.3's.
pub fn apply_autostart(on: bool) -> bool {
    set_run_value(PREVIEW_RUN_VALUE, None);
    let me = std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    let cur = run_value(RUN_VALUE);
    if on {
        if cur.as_deref() == Some(format!("\"{me}\" --background").as_str()) { return true; }
        return set_autostart(true);
    }
    match cur { Some(v) if !me.is_empty() && v.to_lowercase().contains(&me.to_lowercase()) => set_autostart(false), _ => true }
}

pub fn set_autostart(on: bool) -> bool {
    let path = wide(&run_key());
    unsafe {
        let mut k = HKEY::default();
        if RegCreateKeyExW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr()), None, None, REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut k, None).is_err() { return false; }
        let ok = if on {
            // no path of this exe: no entry (an empty command would start nothing)
            match std::env::current_exe() { Ok(p) => set_str(k, RUN_VALUE, &format!("\"{}\" --background", p.to_string_lossy())), Err(_) => false }
        } else {
            let v = wide(RUN_VALUE);
            let r = RegDeleteValueW(k, PCWSTR(v.as_ptr()));
            r.is_ok() || r == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND
        };
        let _ = RegCloseKey(k);
        ok
    }
}

// ---- start-with-Windows entry ----
/// A Run value read: Ok(true) found, Ok(false) really absent, Err for any other failure
pub fn run_read(code: windows::Win32::Foundation::WIN32_ERROR) -> Result<bool, String> {
    if code == windows::Win32::Foundation::ERROR_SUCCESS { Ok(true) } else if code == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND { Ok(false) } else { Err(format!("start entry not readable (error {})", code.0)) }
}

/// A Run value, None when absent; a value that cannot be read (access, too long) is an error,
/// never "absent"
pub fn run_value_checked(name: &str) -> Result<Option<String>, String> {
    let k = wide(&run_key());
    let v = wide(name);
    let mut buf = vec![0u16; 2048];
    let mut len = (buf.len() * 2) as u32;
    let code = unsafe { RegGetValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(v.as_ptr()), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut len)) };
    if !run_read(code)? { return Ok(None); }
    let n = (len as usize / 2).saturating_sub(1);
    Ok(Some(String::from_utf16_lossy(&buf[..n])))
}

pub fn run_value(name: &str) -> Option<String> { run_value_checked(name).ok().flatten() }
pub fn set_run_value(name: &str, val: Option<&str>) -> bool {
    let path = wide(&run_key());
    unsafe {
        let mut k = HKEY::default();
        if RegCreateKeyExW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr()), None, None, REG_OPTION_NON_VOLATILE, KEY_SET_VALUE, None, &mut k, None).is_err() { return false; }
        let ok = match val {
            Some(v) => set_str(k, name, v),
            None => { let v = wide(name); let r = RegDeleteValueW(k, PCWSTR(v.as_ptr())); r.is_ok() || r == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND }
        };
        let _ = RegCloseKey(k);
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r210_install_path_for_the_command_palette_is_written_only_when_it_differs() {
        // the Store extension finds FlashCal.exe through HKCU\Software\WissiW\FlashCal\InstallPath
        // (a folder). Unit tests write under the sandbox root only, never the real key.
        assert_eq!(reg_path_in(None, INSTALL_KEY), r"Software\WissiW\FlashCal");
        let root = format!(r"Software\FlashCal-Sandbox\unit-{}", std::process::id());
        let key = reg_path_in(Some(format!("unit-{}", std::process::id())), INSTALL_KEY);
        assert_eq!(key, format!(r"{root}\WissiW\FlashCal"));
        let (a, b) = (r"C:\Users\<user>\AppData\Local\FlashCal-Rust", r"D:\Apps\FlashCal");
        assert_eq!(write_install_path_at(&key, a), Ok(true), "first start: written");
        assert_eq!(read_str(&key, "InstallPath").as_deref(), Some(a));
        assert_eq!(write_install_path_at(&key, a), Ok(false), "same folder: nothing written");
        assert_eq!(write_install_path_at(&key, &a.to_uppercase()), Ok(false), "same folder, other case");
        assert_eq!(write_install_path_at(&key, b), Ok(true), "moved: written");
        assert_eq!(read_str(&key, "InstallPath").as_deref(), Some(b));
        delete_tree(&root);
        assert!(read_str(&key, "InstallPath").is_none());
    }
}
