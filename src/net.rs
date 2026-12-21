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

/// `deadline`: the whole request (connect, send, every read) ends after this long, so a server
/// that drips one byte under the per-read timeout cannot hold the worker thread
pub struct WinHttp { session: H, pub deadline: std::time::Duration }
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
            Some(WinHttp { session: H(s), deadline: std::time::Duration::from_secs(60) })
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
        let bare = u.host.trim_start_matches('[').trim_end_matches(']').to_string();
        let t_end = std::time::Instant::now() + self.deadline;
        // the URL text was checked (ics::normalize_feed_url); the name must not lead inside the
        // network either: refused when DNS gives a private, loopback or link-local address. When
        // the name does not resolve here (a proxy resolves it), the address check after the
        // connection below still runs.
        let resolved: Vec<std::net::IpAddr> = std::net::ToSocketAddrs::to_socket_addrs(&(bare.as_str(), u.port.unwrap_or(443))).map(|a| a.map(|x| x.ip()).collect()).unwrap_or_default();
        if resolved.iter().any(|ip| crate::ics::ip_is_private(*ip)) { return Err("private-host".into()); }
        let host = wz(&bare);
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
            // the address actually connected: private only through a direct connection to a name
            // that (re)resolved inside (a proxy's own address is not ours to judge)
            if let Some(ip) = connected_ip(req.0) { if !connection_allowed(ip, &resolved) { return Err("private-host".into()); } }
            let status = header(req.0, WINHTTP_QUERY_STATUS_CODE).and_then(|s| s.parse().ok()).unwrap_or(0);
            let mut r = Resp { status, etag: header(req.0, WINHTTP_QUERY_ETAG), last_modified: header(req.0, WINHTTP_QUERY_LAST_MODIFIED), location: header(req.0, WINHTTP_QUERY_LOCATION), content_type: header(req.0, WINHTTP_QUERY_CONTENT_TYPE), body: vec![] };
            if let Some(n) = header(req.0, WINHTTP_QUERY_CONTENT_LENGTH).and_then(|s| s.parse::<usize>().ok()) { if n > max { return Err("too-big".into()); } }
            if (200..300).contains(&status) {
                struct Req(*mut c_void);
                impl Chunks for Req {
                    fn avail(&mut self) -> Result<usize, String> { let mut a: u32 = 0; unsafe { WinHttpQueryDataAvailable(self.0, &mut a) }.map_err(|_| "net".to_string())?; Ok(a as usize) }
                    fn read(&mut self, buf: &mut [u8]) -> Result<usize, String> { let mut got: u32 = 0; unsafe { WinHttpReadData(self.0, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut got) }.map_err(|_| "net".to_string())?; Ok(got as usize) }
                }
                r.body = read_body(&mut Req(req.0), max, Some(t_end), &std::time::Instant::now)?;
            }
            Ok(r)
        }
    }
}

/// Remote address of the request's connection (WINHTTP_OPTION_CONNECTION_INFO)
fn connected_ip(req: *mut c_void) -> Option<std::net::IpAddr> {
    let mut info = WINHTTP_CONNECTION_INFO::default();
    let mut len = std::mem::size_of::<WINHTTP_CONNECTION_INFO>() as u32;
    unsafe { WinHttpQueryOption(req, WINHTTP_OPTION_CONNECTION_INFO, Some(&mut info as *mut _ as *mut c_void), &mut len).ok()?; }
    sockaddr_ip(&info.RemoteAddress)
}

fn sockaddr_ip(sa: &windows::Win32::Networking::WinSock::SOCKADDR_STORAGE) -> Option<std::net::IpAddr> {
    use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, SOCKADDR_IN, SOCKADDR_IN6};
    unsafe {
        if sa.ss_family == AF_INET {
            let a = &*(sa as *const _ as *const SOCKADDR_IN);
            Some(std::net::IpAddr::V4(std::net::Ipv4Addr::from(u32::from_be(a.sin_addr.S_un.S_addr))))
        } else if sa.ss_family == AF_INET6 {
            let a = &*(sa as *const _ as *const SOCKADDR_IN6);
            Some(std::net::IpAddr::V6(std::net::Ipv6Addr::from(a.sin6_addr.u.Byte)))
        } else { None }
    }
}

/// After the connection: a private, loopback or link-local address is refused when the name
/// itself resolves to it here (a direct connection inside). Any other address is the proxy's
/// (a corporate proxy or a local agent): the request went out through it.
pub fn connection_allowed(connected: std::net::IpAddr, resolved: &[std::net::IpAddr]) -> bool {
    !(crate::ics::ip_is_private(connected) && resolved.contains(&connected))
}

/// A response body read chunk by chunk (WinHTTP, or a scripted fake in tests)
pub trait Chunks {
    fn avail(&mut self) -> Result<usize, String>;
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, String>;
}

/// The body, `max` bytes at most ("too-big" past that)
pub fn read_body(src: &mut dyn Chunks, max: usize, deadline: Option<std::time::Instant>, now: &dyn Fn() -> std::time::Instant) -> Result<Vec<u8>, String> {
    let mut body: Vec<u8> = vec![];
    loop {
        if deadline.map(|d| now() > d).unwrap_or(false) { return Err("timeout".into()); }
        let avail = src.avail()?;
        if avail == 0 { break; }
        let at = body.len();
        if at + avail > max { return Err("too-big".into()); }
        body.resize(at + avail, 0);
        let got = src.read(&mut body[at..])?;
        body.truncate(at + got);
        if got == 0 { break; }
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::time::{Duration, Instant};

    /// one byte every 19 s (under the 20 s per-read timeout), 100 times
    struct Drip<'a> { left: u32, clock: &'a Cell<Instant> }
    impl Chunks for Drip<'_> {
        fn avail(&mut self) -> Result<usize, String> { Ok(if self.left > 0 { 1 } else { 0 }) }
        fn read(&mut self, buf: &mut [u8]) -> Result<usize, String> { self.left -= 1; self.clock.set(self.clock.get() + Duration::from_secs(19)); buf[0] = b'x'; Ok(1) }
    }

    #[test]
    fn bug20_a_slow_drip_server_hits_the_overall_deadline() {
        let t0 = Instant::now();
        let clock = Cell::new(t0);
        let now = || clock.get();
        let r = read_body(&mut Drip { left: 100, clock: &clock }, 1 << 20, Some(t0 + Duration::from_secs(60)), &now);
        assert_eq!(r, Err("timeout".to_string()));
        // a fast server is unaffected
        let clock2 = Cell::new(t0);
        struct Fast(u32);
        impl Chunks for Fast { fn avail(&mut self) -> Result<usize, String> { Ok(if self.0 > 0 { 4 } else { 0 }) } fn read(&mut self, b: &mut [u8]) -> Result<usize, String> { self.0 -= 1; b[..4].copy_from_slice(b"abcd"); Ok(4) } }
        assert_eq!(read_body(&mut Fast(3), 1 << 20, Some(t0 + Duration::from_secs(60)), &|| clock2.get()).map(|b| b.len()), Ok(12));
        assert_eq!(read_body(&mut Fast(3), 8, None, &|| clock2.get()), Err("too-big".to_string()));
    }

    #[test]
    fn bug18_connected_address_check() {
        let ip = |s: &str| s.parse::<std::net::IpAddr>().unwrap();
        // the name resolved to an internal address and we connected there: refused
        assert!(!connection_allowed(ip("10.0.0.5"), &[ip("10.0.0.5")]));
        assert!(!connection_allowed(ip("127.0.0.1"), &[ip("93.184.216.34"), ip("127.0.0.1")]), "one of its addresses is inside");
        // public name, public address
        assert!(connection_allowed(ip("93.184.216.34"), &[ip("93.184.216.34")]));
        // a proxy: connected to an address the name does not resolve to, or the name resolves only at the proxy
        assert!(connection_allowed(ip("10.1.2.3"), &[ip("93.184.216.34")]));
        assert!(connection_allowed(ip("127.0.0.1"), &[]), "local proxy agent");
    }
}
