//! HTTPS GET through WinHTTP (system proxy, TLS, gzip) with redirects handled by the caller,
//! so every hop can be checked (ICS feeds, update check). No extra crate.

use std::ffi::c_void;
use windows::Win32::Networking::WinHttp::*;
use windows::core::PCWSTR;

#[derive(Debug, Default, Clone)]
pub struct Resp { pub status: u32, pub etag: Option<String>, pub last_modified: Option<String>, pub location: Option<String>, pub content_type: Option<String>, pub body: Vec<u8> }

/// The transport seen by feeds and updates (WinHTTP, or a scripted fake in tests)
pub trait Http {
    /// one request, no redirect following; `max` bytes at most ("too-big" past that)
    fn get(&mut self, url: &str, headers: &[(&str, String)], max: usize) -> Result<Resp, String>;
}

struct H(*mut c_void);
impl Drop for H { fn drop(&mut self) { if !self.0.is_null() { unsafe { let _ = WinHttpCloseHandle(self.0); } } } }

fn wz(s: &str) -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() }

pub struct WinHttp { session: H }
impl WinHttp {
    pub fn new() -> Option<WinHttp> {
        let ua = wz(&format!("FlashCal/{}", env!("CARGO_PKG_VERSION")));
        unsafe {
            let mut s = WinHttpOpen(PCWSTR(ua.as_ptr()), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
            if s.is_null() { s = WinHttpOpen(PCWSTR(ua.as_ptr()), WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, PCWSTR::null(), PCWSTR::null(), 0); }
            if s.is_null() { return None; }
            let _ = WinHttpSetTimeouts(s, 10_000, 10_000, 20_000, 20_000);
            let dec: u32 = WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE;
            let _ = WinHttpSetOption(Some(s), WINHTTP_OPTION_DECOMPRESSION, Some(&dec.to_ne_bytes()));
            Some(WinHttp { session: H(s) })
        }
    }
}

unsafe fn header(req: *mut c_void, level: u32) -> Option<String> {
    let mut len: u32 = 0;
    let mut idx: u32 = 0;
    unsafe {
        let _ = WinHttpQueryHeaders(req, level, PCWSTR::null(), None, &mut len, &mut idx);
        if len == 0 { return None; }
        let mut buf = vec![0u16; (len as usize / 2) + 1];
        idx = 0;
        WinHttpQueryHeaders(req, level, PCWSTR::null(), Some(buf.as_mut_ptr() as *mut c_void), &mut len, &mut idx).ok()?;
        let s = String::from_utf16_lossy(&buf[..len as usize / 2]);
        Some(s.trim().to_string()).filter(|x| !x.is_empty())
    }
}

impl Http for WinHttp {
    fn get(&mut self, url: &str, headers: &[(&str, String)], max: usize) -> Result<Resp, String> {
        let u = crate::ics::parse_url(url).ok_or("bad-url")?;
        if u.scheme != "https" { return Err("bad-url".into()); }
        let host = wz(u.host.trim_start_matches('[').trim_end_matches(']'));
        let path = wz(&u.path_query);
        let verb = wz("GET");
        unsafe {
            let conn = H(WinHttpConnect(self.session.0, PCWSTR(host.as_ptr()), u.port.unwrap_or(443), 0));
            if conn.0.is_null() { return Err("net".into()); }
            let req = H(WinHttpOpenRequest(conn.0, PCWSTR(verb.as_ptr()), PCWSTR(path.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE));
            if req.0.is_null() { return Err("net".into()); }
            let off: u32 = WINHTTP_DISABLE_REDIRECTS;
            let _ = WinHttpSetOption(Some(req.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&off.to_ne_bytes()));
            let mut hs = String::new();
            for (k, v) in headers { hs.push_str(&format!("{k}: {v}\r\n")); }
            let hw: Vec<u16> = hs.encode_utf16().collect();
            WinHttpSendRequest(req.0, if hw.is_empty() { None } else { Some(&hw) }, None, 0, 0, 0).map_err(|e| if e.code().0 as u32 & 0xFFFF == 12002 { "timeout".to_string() } else { "net".to_string() })?;
            WinHttpReceiveResponse(req.0, std::ptr::null_mut()).map_err(|e| if e.code().0 as u32 & 0xFFFF == 12002 { "timeout".to_string() } else { "net".to_string() })?;
            let status = header(req.0, WINHTTP_QUERY_STATUS_CODE).and_then(|s| s.parse().ok()).unwrap_or(0);
            let mut r = Resp { status, etag: header(req.0, WINHTTP_QUERY_ETAG), last_modified: header(req.0, WINHTTP_QUERY_LAST_MODIFIED), location: header(req.0, WINHTTP_QUERY_LOCATION), content_type: header(req.0, WINHTTP_QUERY_CONTENT_TYPE), body: vec![] };
            if let Some(n) = header(req.0, WINHTTP_QUERY_CONTENT_LENGTH).and_then(|s| s.parse::<usize>().ok()) { if n > max { return Err("too-big".into()); } }
            if (200..300).contains(&status) {
                loop {
                    let mut avail: u32 = 0;
                    WinHttpQueryDataAvailable(req.0, &mut avail).map_err(|_| "net".to_string())?;
                    if avail == 0 { break; }
                    let at = r.body.len();
                    if at + avail as usize > max { return Err("too-big".into()); }
                    r.body.resize(at + avail as usize, 0);
                    let mut got: u32 = 0;
                    WinHttpReadData(req.0, r.body[at..].as_mut_ptr() as *mut c_void, avail, &mut got).map_err(|_| "net".to_string())?;
                    r.body.truncate(at + got as usize);
                    if got == 0 { break; }
                }
            }
            Ok(r)
        }
    }
}
