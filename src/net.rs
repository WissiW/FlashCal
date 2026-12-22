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
    /// one deadline for several requests (every hop of a download); None: per request
    fn set_deadline(&mut self, _until: Option<std::time::Instant>) {}
}

struct H(*mut c_void);
impl Drop for H { fn drop(&mut self) { if !self.0.is_null() { unsafe { let _ = WinHttpCloseHandle(self.0); } } } }

fn wz(s: &str) -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() }

/// `deadline`: the whole request (name lookup, connect, send, headers, every read) ends after
/// this long, so a server that drips bytes cannot hold the worker thread; `until` replaces it
/// with one deadline shared by several requests (every hop of a download)
pub struct WinHttp { session: H, pub deadline: std::time::Duration, until: Option<std::time::Instant> }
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
            Some(WinHttp { session: H(s), deadline: std::time::Duration::from_secs(60), until: None })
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

/// Request timeouts from the time left (ms): resolve, connect and send share a third each (so
/// together they end by the deadline), a read waits at most 20 s and never past it, the headers
/// at most the time left (WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, checked as bytes arrive)
pub fn timeouts_for(left: std::time::Duration) -> [i32; 5] {
    let l = left.as_millis().min(i32::MAX as u128) as i32;
    let third = l / 3;
    [10_000.min(third).max(1), 10_000.min(third).max(1), 20_000.min(third).max(1), 20_000.min(l).max(1), l.max(1)]
}

/// Name lookup that gives up when the time is over (the OS call itself cannot be cancelled: it
/// finishes on its own thread)
fn resolve_within(host: &str, port: u16, left: std::time::Duration) -> Result<Vec<std::net::IpAddr>, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let h = host.to_string();
    std::thread::spawn(move || { let r: Vec<std::net::IpAddr> = std::net::ToSocketAddrs::to_socket_addrs(&(h.as_str(), port)).map(|a| a.map(|x| x.ip()).collect()).unwrap_or_default(); let _ = tx.send(r); });
    rx.recv_timeout(left).map_err(|_| "timeout".to_string())
}

fn net_err(e: windows::core::Error) -> String { if e.code().0 as u32 & 0xFFFF == 12002 { "timeout".to_string() } else { "net".to_string() } }

impl Http for WinHttp {
    fn set_deadline(&mut self, until: Option<std::time::Instant>) { self.until = until; }
    fn get(&mut self, url: &str, headers: &[(&str, String)], max: usize) -> Result<Resp, String> {
        let u = crate::ics::parse_url(url).ok_or("bad-url")?;
        // one plain ASCII host (2.0.5): WinHTTP maps full-width letters and ideographic dots to
        // names the checks below would never see
        if u.scheme != "https" || !crate::ics::host_ok(&u.host) { return Err("bad-url".into()); }
        let bare = u.host.trim_start_matches('[').trim_end_matches(']').to_string();
        let port = u.port.unwrap_or(443);
        let t_end = self.until.unwrap_or_else(|| std::time::Instant::now() + self.deadline);
        let left = || t_end.saturating_duration_since(std::time::Instant::now());
        if left().is_zero() { return Err("timeout".into()); }
        // the URL text was checked (ics::normalize_feed_url); the name must not lead inside the
        // network either: refused when DNS gives a private, loopback or link-local address
        let resolved = resolve_within(&bare, port, left())?;
        if resolved.iter().any(|ip| crate::ics::ip_is_private(*ip)) { return Err("private-host".into()); }
        let host = wz(&bare);
        let path = wz(&u.path_query);
        let verb = wz("GET");
        unsafe {
            let conn = H(WinHttpConnect(self.session.0, PCWSTR(host.as_ptr()), port, 0));
            if conn.0.is_null() { return Err("net".into()); }
            let req = H(WinHttpOpenRequest(conn.0, PCWSTR(verb.as_ptr()), PCWSTR(path.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE));
            if req.0.is_null() { return Err("net".into()); }
            let off: u32 = WINHTTP_DISABLE_REDIRECTS;
            let _ = WinHttpSetOption(Some(req.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&off.to_ne_bytes()));
            let t = timeouts_for(left());
            let _ = WinHttpSetTimeouts(req.0, t[0], t[1], t[2], t[3]);
            let mut hs = String::new();
            for (k, v) in headers { hs.push_str(&format!("{k}: {v}\r\n")); }
            let hw: Vec<u16> = hs.encode_utf16().collect();
            if left().is_zero() { return Err("timeout".into()); }
            WinHttpSendRequest(req.0, if hw.is_empty() { None } else { Some(&hw) }, None, 0, 0, 0).map_err(net_err)?;
            // the headers: no longer than the time left, even when they drip in
            let t = timeouts_for(left());
            if left().is_zero() { return Err("timeout".into()); }
            let _ = WinHttpSetOption(Some(req.0), WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, Some(&(t[4] as u32).to_ne_bytes()));
            let _ = WinHttpSetOption(Some(req.0), WINHTTP_OPTION_RECEIVE_TIMEOUT, Some(&(t[3] as u32).to_ne_bytes()));
            WinHttpReceiveResponse(req.0, std::ptr::null_mut()).map_err(net_err)?;
            // the address actually connected (2.0.5): a private one only when it is a proxy this
            // URL is configured to use, on its port. Never inferred from DNS: an empty lookup or
            // another answer (DNS rebinding) is not a proxy. The request line left only after TLS
            // proved the URL's host, so an internal host saw a TLS hello at most.
            let Some(peer) = connected_addr(req.0) else { log_once("[net] connection info unavailable: refused"); return Err("net".into()) };
            if crate::ics::ip_is_private(peer.ip().to_canonical()) {
                let proxies = proxy_endpoints(self.session.0, url, t_end);
                if !proxy_allows(peer, &proxies) { return Err("private-host".into()); }
            }
            let status = header(req.0, WINHTTP_QUERY_STATUS_CODE).and_then(|s| s.parse().ok()).unwrap_or(0);
            let mut r = Resp { status, etag: header(req.0, WINHTTP_QUERY_ETAG), last_modified: header(req.0, WINHTTP_QUERY_LAST_MODIFIED), location: header(req.0, WINHTTP_QUERY_LOCATION), content_type: header(req.0, WINHTTP_QUERY_CONTENT_TYPE), body: vec![] };
            if let Some(n) = header(req.0, WINHTTP_QUERY_CONTENT_LENGTH).and_then(|s| s.parse::<usize>().ok()) { if n > max { return Err("too-big".into()); } }
            if (200..300).contains(&status) {
                struct Req(*mut c_void);
                impl Chunks for Req {
                    fn avail(&mut self) -> Result<usize, String> { let mut a: u32 = 0; unsafe { WinHttpQueryDataAvailable(self.0, &mut a) }.map_err(|_| "net".to_string())?; Ok(a as usize) }
                    fn read(&mut self, buf: &mut [u8]) -> Result<usize, String> { let mut got: u32 = 0; unsafe { WinHttpReadData(self.0, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut got) }.map_err(|_| "net".to_string())?; Ok(got as usize) }
                    fn limit(&mut self, wait: std::time::Duration) { let ms = (wait.as_millis().min(u32::MAX as u128) as u32).max(1); let _ = unsafe { WinHttpSetOption(Some(self.0), WINHTTP_OPTION_RECEIVE_TIMEOUT, Some(&ms.to_ne_bytes())) }; }
                }
                r.body = read_body(&mut Req(req.0), max, Some(t_end), &std::time::Instant::now)?;
            }
            Ok(r)
        }
    }
}

fn log_once(m: &str) {
    static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !DONE.swap(true, std::sync::atomic::Ordering::SeqCst) { crate::model::log(m); }
}

/// Remote address and port of the request's connection (WINHTTP_OPTION_CONNECTION_INFO)
fn connected_addr(req: *mut c_void) -> Option<std::net::SocketAddr> {
    let mut info = WINHTTP_CONNECTION_INFO::default();
    let mut len = std::mem::size_of::<WINHTTP_CONNECTION_INFO>() as u32;
    unsafe { WinHttpQueryOption(req, WINHTTP_OPTION_CONNECTION_INFO, Some(&mut info as *mut _ as *mut c_void), &mut len).ok()?; }
    sockaddr(&info.RemoteAddress)
}

fn sockaddr(sa: &windows::Win32::Networking::WinSock::SOCKADDR_STORAGE) -> Option<std::net::SocketAddr> {
    use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, SOCKADDR_IN, SOCKADDR_IN6};
    unsafe {
        if sa.ss_family == AF_INET {
            let a = &*(sa as *const _ as *const SOCKADDR_IN);
            Some(std::net::SocketAddr::new(std::net::IpAddr::V4(std::net::Ipv4Addr::from(u32::from_be(a.sin_addr.S_un.S_addr))), u16::from_be(a.sin_port)))
        } else if sa.ss_family == AF_INET6 {
            let a = &*(sa as *const _ as *const SOCKADDR_IN6);
            Some(std::net::SocketAddr::new(std::net::IpAddr::V6(std::net::Ipv6Addr::from(a.sin6_addr.u.Byte)), u16::from_be(a.sin6_port)))
        } else { None }
    }
}

/// A private connected address passes only when it is one of `proxies` (address and port):
/// a corporate proxy or a local agent the system is configured to use. A public one is the
/// server itself (or its CDN).
pub fn proxy_allows(connected: std::net::SocketAddr, proxies: &[std::net::SocketAddr]) -> bool {
    let canon = |a: std::net::SocketAddr| std::net::SocketAddr::new(a.ip().to_canonical(), a.port());
    let c = canon(connected);
    !crate::ics::ip_is_private(c.ip()) || proxies.iter().any(|p| canon(*p) == c)
}

/// "a:8080;https=10.1.1.1:3128 http://b" -> [(a, 8080), (10.1.1.1, 3128), (b, 80)] (WinHTTP and
/// PAC proxy lists: entries split by ';' or spaces, an optional "scheme=" and "scheme://")
pub fn parse_proxy_list(s: &str) -> Vec<(String, u16)> {
    let mut out = vec![];
    for tok in s.split(|c: char| c == ';' || c.is_whitespace()).map(str::trim).filter(|t| !t.is_empty()) {
        let t = tok.split_once('=').map(|x| x.1).unwrap_or(tok);
        let t = t.split_once("://").map(|x| x.1).unwrap_or(t);
        let t = t.trim_end_matches('/');
        if t.is_empty() || t.eq_ignore_ascii_case("direct") { continue; }
        let (h, p) = if let Some(rest) = t.strip_prefix('[') {
            match rest.split_once(']') { Some((h, after)) => (h.to_string(), after.strip_prefix(':').and_then(|p| p.parse().ok()).unwrap_or(80)), None => continue }
        } else {
            match t.rsplit_once(':') { Some((h, p)) => (h.to_string(), p.parse().unwrap_or(80)), None => (t.to_string(), 80) }
        };
        if !h.is_empty() { out.push((h, p)); }
    }
    out
}

/// The proxies this URL is configured to go through: the user's settings (static list, or the
/// PAC / auto-detect answer for this URL) and WinHTTP's machine default, resolved. Asked only
/// when the connected address is private (rare), so a slow PAC costs nothing on normal requests.
fn proxy_endpoints(session: *mut c_void, url: &str, t_end: std::time::Instant) -> Vec<std::net::SocketAddr> {
    use windows::Win32::Foundation::{GlobalFree, HGLOBAL};
    unsafe fn take(p: windows::core::PWSTR, into: &mut String) {
        if p.is_null() { return; }
        unsafe {
            if let Ok(s) = p.to_string() { into.push(';'); into.push_str(&s); }
            let _ = GlobalFree(Some(HGLOBAL(p.0 as *mut c_void)));
        }
    }
    let mut list = String::new();
    unsafe {
        let mut ie = WINHTTP_CURRENT_USER_IE_PROXY_CONFIG::default();
        if WinHttpGetIEProxyConfigForCurrentUser(&mut ie).is_ok() {
            if ie.fAutoDetect.as_bool() || !ie.lpszAutoConfigUrl.is_null() {
                let mut o = WINHTTP_AUTOPROXY_OPTIONS { fAutoLogonIfChallenged: true.into(), ..Default::default() };
                if ie.fAutoDetect.as_bool() { o.dwFlags |= WINHTTP_AUTOPROXY_AUTO_DETECT; o.dwAutoDetectFlags = WINHTTP_AUTO_DETECT_TYPE_DHCP | WINHTTP_AUTO_DETECT_TYPE_DNS_A; }
                if !ie.lpszAutoConfigUrl.is_null() { o.dwFlags |= WINHTTP_AUTOPROXY_CONFIG_URL; o.lpszAutoConfigUrl = PCWSTR(ie.lpszAutoConfigUrl.0); }
                let mut info = WINHTTP_PROXY_INFO::default();
                let u = wz(url);
                if WinHttpGetProxyForUrl(session, PCWSTR(u.as_ptr()), &mut o, &mut info).is_ok() { take(info.lpszProxy, &mut list); take(info.lpszProxyBypass, &mut String::new()); }
            }
            take(ie.lpszProxy, &mut list);
            take(ie.lpszProxyBypass, &mut String::new());
            take(ie.lpszAutoConfigUrl, &mut String::new());
        }
        let mut def = WINHTTP_PROXY_INFO::default();
        if WinHttpGetDefaultProxyConfiguration(&mut def).is_ok() { take(def.lpszProxy, &mut list); take(def.lpszProxyBypass, &mut String::new()); }
    }
    let mut out = vec![];
    for (h, p) in parse_proxy_list(&list) {
        // one deadline for all the lookups, not the time left for each
        let left = t_end.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() { break; }
        for ip in resolve_within(&h, p, left).unwrap_or_default() { out.push(std::net::SocketAddr::new(ip, p)); }
    }
    out
}

/// A response body read chunk by chunk (WinHTTP, or a scripted fake in tests)
pub trait Chunks {
    fn avail(&mut self) -> Result<usize, String>;
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, String>;
    /// the next blocking step waits at most `wait`
    fn limit(&mut self, _wait: std::time::Duration) {}
}

/// The body, `max` bytes at most ("too-big" past that)
pub fn read_body(src: &mut dyn Chunks, max: usize, deadline: Option<std::time::Instant>, now: &dyn Fn() -> std::time::Instant) -> Result<Vec<u8>, String> {
    let mut body: Vec<u8> = vec![];
    // each blocking step waits at most the time left (and 20 s): a read started just before
    // the deadline cannot run past it
    let bound = |src: &mut dyn Chunks| -> Result<(), String> {
        let Some(d) = deadline else { return Ok(()) };
        let left = d.saturating_duration_since(now());
        if left.is_zero() { return Err("timeout".into()); }
        src.limit(left.min(std::time::Duration::from_secs(20)));
        Ok(())
    };
    loop {
        bound(src)?;
        let avail = src.avail()?;
        if avail == 0 { break; }
        let at = body.len();
        if at + avail > max { return Err("too-big".into()); }
        body.resize(at + avail, 0);
        bound(src)?;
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

    // ---- 2.0.5 ----

    /// the Drip server that also records how long each blocking step was allowed to wait
    struct Timed<'a> { d: Drip<'a>, limits: Vec<(Duration, Duration)>, deadline: Instant }
    impl Chunks for Timed<'_> {
        fn avail(&mut self) -> Result<usize, String> { self.d.avail() }
        fn read(&mut self, buf: &mut [u8]) -> Result<usize, String> { self.d.read(buf) }
        fn limit(&mut self, wait: Duration) { let left = self.deadline.saturating_duration_since(self.d.clock.get()); self.limits.push((wait, left)); }
    }

    #[test]
    fn l205_every_blocking_read_waits_no_longer_than_the_time_left() {
        // a read started 3 s before the deadline may wait 3 s, not the 20 s per-read timeout
        let t0 = Instant::now();
        let clock = Cell::new(t0);
        let deadline = t0 + Duration::from_secs(60);
        let mut src = Timed { d: Drip { left: 100, clock: &clock }, limits: vec![], deadline };
        let r = read_body(&mut src, 1 << 20, Some(deadline), &|| clock.get());
        assert_eq!(r, Err("timeout".to_string()));
        assert!(src.limits.len() >= 4, "each wait is bounded: {:?}", src.limits);
        assert!(src.limits.iter().all(|(w, left)| w <= left && *w <= Duration::from_secs(20)), "{:?}", src.limits);
    }

    #[test]
    fn tek2_a_private_connected_address_passes_only_as_a_configured_proxy() {
        let sa = |s: &str| s.parse::<std::net::SocketAddr>().unwrap();
        let proxy = [sa("127.0.0.1:8888"), sa("10.1.1.1:3128")];
        // direct (no proxy): any private address is refused, whatever DNS said
        assert!(!proxy_allows(sa("127.0.0.1:443"), &[]), "empty lookup is no proxy");
        assert!(!proxy_allows(sa("10.0.0.5:443"), &[]), "a rebound name is refused");
        assert!(!proxy_allows(sa("[::ffff:127.0.0.1]:443"), &[]));
        // the configured proxy, on its own port
        assert!(proxy_allows(sa("127.0.0.1:8888"), &proxy) && proxy_allows(sa("10.1.1.1:3128"), &proxy));
        assert!(!proxy_allows(sa("127.0.0.1:443"), &proxy), "same address, not the proxy's port");
        assert!(proxy_allows(sa("[::ffff:10.1.1.1]:3128"), &proxy), "IPv4 inside IPv6 compares as IPv4");
        // a public address: a CDN, fine
        assert!(proxy_allows(sa("93.184.216.34:443"), &[]));
        assert_eq!(parse_proxy_list("a.corp:8080;https=10.1.1.1:3128 http://b.corp  socks=s:1080"), vec![("a.corp".to_string(), 8080), ("10.1.1.1".to_string(), 3128), ("b.corp".to_string(), 80), ("s".to_string(), 1080)]);
        assert!(parse_proxy_list("").is_empty() && parse_proxy_list(";;  ").is_empty());
    }

    #[test]
    fn tek2_request_timeouts_never_exceed_the_time_left() {
        use std::time::Duration;
        let t = timeouts_for(Duration::from_secs(60));
        assert_eq!(t, [10_000, 10_000, 20_000, 20_000, 60_000]);
        let t = timeouts_for(Duration::from_millis(4_500));
        assert!(t[0] + t[1] + t[2] <= 4_500 && t[3] <= 4_500 && t[4] <= 4_500 && t.iter().all(|x| *x >= 1), "{t:?}");
        // nothing left: the request is not even started
        let mut h = WinHttp::new().unwrap();
        h.set_deadline(Some(std::time::Instant::now() - Duration::from_secs(1)));
        assert_eq!(h.get("https://flashcal-test.invalid/c.ics", &[], 1 << 20).map(|r| r.status), Err("timeout".to_string()));
    }

    #[test]
    fn tek2_full_width_and_percent_hosts_are_refused_on_every_hop() {
        let mut h = WinHttp::new().unwrap();
        for u in ["https://ｌｏｃａｌｈｏｓｔ/x", "https://127。0。0。1/x", "https://LOCALHOST。/x", "https://local%68ost/x", "https://[::1%25x]/x"] {
            assert_eq!(h.get(u, &[], 1 << 20).map(|r| r.status), Err("bad-url".to_string()), "{u}");
        }
    }
}
