//! ICS subscriptions: download (conditional GET, checked redirects, 10 MB cap), on-disk feed
//! cache named by feed id (never by URL), expansion into the event cache, add / validate.
//! A feed that fails keeps its previous events and is reported, so a broken feed never
//! passes for free time (ics-calendar plugin rule).

use crate::ics;
use crate::model::{Cache, Calendar, Event, IcsFeed, log, own_dir};
use crate::net::{Http, Resp};
use chrono::{Duration, Utc};

const MAX_REDIRECTS: usize = 5;

#[derive(Debug, PartialEq)]
pub enum Got { Fresh(String, Option<String>, Option<String>), NotModified }

/// GET with up to 5 redirects, each one re-checked (https, public host), like v1.3
pub fn download(h: &mut dyn Http, url: &str, etag: Option<&str>, last_mod: Option<&str>) -> Result<Got, String> {
    let mut cur = ics::normalize_feed_url(url).ok_or("bad-url")?;
    let host = ics::host_hint(&cur);
    for hop in 0..=MAX_REDIRECTS {
        let mut hd: Vec<(&str, String)> = vec![("Accept", "text/calendar, text/plain;q=0.9, */*;q=0.1".into())];
        if hop == 0 {
            if let Some(e) = etag { hd.push(("If-None-Match", e.to_string())); }
            if let Some(m) = last_mod { hd.push(("If-Modified-Since", m.to_string())); }
        }
        let r: Resp = h.get(&cur, &hd, ics::MAX_FEED_BYTES).map_err(|e| if e == "net" || e == "timeout" { format!("{e}:{host}") } else { e })?;
        if matches!(r.status, 301 | 302 | 303 | 307 | 308) {
            if hop == MAX_REDIRECTS { return Err("redirects".into()); }
            let loc = r.location.ok_or("redirects")?;
            let next = resolve_location(&cur, loc.trim()).ok_or("bad-url")?;
            cur = ics::normalize_feed_url(&next).ok_or("unsafe-redirect")?;
            continue;
        }
        if r.status == 304 && (etag.is_some() || last_mod.is_some()) { return Ok(Got::NotModified); }
        if !(200..300).contains(&r.status) { return Err(format!("http:{}", r.status)); }
        let charset = r.content_type.as_deref().and_then(|c| c.to_ascii_lowercase().split("charset=").nth(1).map(|x| x.trim().trim_matches('"').to_string()));
        let text = match charset.as_deref() {
            Some("iso-8859-1") | Some("latin1") | Some("windows-1252") => r.body.iter().map(|&b| b as char).collect(),
            _ => String::from_utf8_lossy(r.body.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&r.body)).to_string(),
        };
        if !text.to_ascii_uppercase().contains("BEGIN:VCALENDAR") { return Err("not-cal".into()); }
        return Ok(Got::Fresh(text, r.etag, r.last_modified));
    }
    Err("redirects".into())
}

/// Location header against the current URL (RFC 3986 references): absolute only when it starts
/// with a scheme, "//host/..." keeps https, "/path" and "?query" keep the host and its port
pub fn resolve_location(cur: &str, loc: &str) -> Option<String> {
    let has_scheme = loc.split_once("://").map(|(s, _)| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))).unwrap_or(false);
    if has_scheme { return Some(loc.to_string()); }
    let u = ics::parse_url(cur)?;
    let origin = { let abs = u.absolute(); abs[..abs.len() - u.path_query.len()].to_string() };
    if let Some(rest) = loc.strip_prefix("//") { return Some(format!("https://{rest}")); }
    if loc.starts_with('/') { return Some(format!("{origin}{loc}")); }
    let path = u.path_query.split('?').next().unwrap_or("/");
    if loc.starts_with('?') { return Some(format!("{origin}{path}{loc}")); }
    let dir = path.rsplit_once('/').map(|x| x.0).unwrap_or("");
    Some(format!("{origin}{dir}/{loc}"))
}

/// readable URL of a feed (ours DPAPI, v1.3 legacy plain `url`)
pub fn feed_url(f: &IcsFeed) -> Option<String> {
    f.protected_url.as_deref().and_then(|p| crate::util::unprotect(p, crate::util::OWN_ENTROPY)).or_else(|| f.url.clone()).and_then(|u| ics::normalize_feed_url(&u))
}

fn store_dir() -> std::path::PathBuf { own_dir().join("ics") }
/// file name from the feed id ("ics:3f2a..." -> "3f2a..."), never from the URL
fn key(id: &str) -> String { id.trim_start_matches(ics::ID_PREFIX).chars().filter(|c| c.is_ascii_alphanumeric()).collect() }

#[derive(serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Meta { url_hash: String, etag: Option<String>, last_modified: Option<String> }

fn load_stored(id: &str, url: &str) -> (Option<String>, Option<Meta>) {
    let d = store_dir();
    let meta: Option<Meta> = std::fs::read(d.join(format!("{}.json", key(id)))).ok().and_then(|b| serde_json::from_slice(&b).ok());
    let meta = meta.filter(|m| m.url_hash == crate::util::hash16(url));
    let raw = meta.as_ref().and_then(|_| std::fs::read_to_string(d.join(format!("{}.ics", key(id)))).ok());
    (raw, meta)
}
fn save_stored(id: &str, url: &str, raw: &str, etag: Option<String>, lm: Option<String>) {
    let d = store_dir();
    let _ = std::fs::create_dir_all(&d);
    let _ = std::fs::write(d.join(format!("{}.ics", key(id))), raw);
    let _ = std::fs::write(d.join(format!("{}.json", key(id))), serde_json::to_vec(&Meta { url_hash: crate::util::hash16(url), etag, last_modified: lm }).unwrap_or_default());
}
pub fn forget(id: &str) {
    let d = store_dir();
    let _ = std::fs::remove_file(d.join(format!("{}.ics", key(id))));
    let _ = std::fs::remove_file(d.join(format!("{}.json", key(id))));
}

/// the 42-day window of v1.3 (UTC days, -7 .. +35)
pub fn window() -> (i64, i64) {
    let d = Utc::now().date_naive();
    ((d - Duration::days(7)).and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp(), (d + Duration::days(35)).and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp())
}

pub fn calendar_of(f: &IcsFeed) -> Calendar {
    Calendar { id: f.id.clone(), name: if f.name.trim().is_empty() { "ICS Calendar".into() } else { f.name.trim().to_string() }, is_default: false, can_edit: false,
        color_token: Some(if f.color_preset.is_empty() { "preset4".into() } else { f.color_preset.clone() }), provider_id: Some("ics".into()) }
}

/// Refresh every enabled feed into `cache`: ICS calendars listed after Work IQ's, each good
/// feed's events replaced, a failed feed's events kept. Returns "name (host): error" lines.
pub fn sync_into(h: &mut dyn Http, feeds: &[IcsFeed], cache: &mut Cache) -> Vec<String> {
    let (start, end) = window();
    let on: Vec<&IcsFeed> = feeds.iter().filter(|f| f.enabled && !f.id.is_empty()).collect();
    cache.calendars.retain(|c| c.provider_id.as_deref() != Some("ics") && !c.id.starts_with(ics::ID_PREFIX));
    cache.calendars.extend(on.iter().map(|f| calendar_of(f)));
    cache.events.retain(|e| !e.calendar_id.as_deref().unwrap_or("").starts_with(ics::ID_PREFIX) || on.iter().any(|f| Some(f.id.as_str()) == e.calendar_id.as_deref()));
    let mut errors = vec![];
    cache.feed_errors.clear();
    for f in on {
        let name = calendar_of(f).name;
        let Some(url) = feed_url(f) else {
            cache.feed_errors.insert(f.id.clone(), "bad-url".into());
            errors.push(format!("{name}: bad-url"));
            continue;
        };
        let host = ics::host_hint(&url);
        let (stored, meta) = load_stored(&f.id, &url);
        let got = download(h, &url, meta.as_ref().and_then(|m| m.etag.as_deref()).filter(|_| stored.is_some()), meta.as_ref().and_then(|m| m.last_modified.as_deref()).filter(|_| stored.is_some()));
        let (text, fresh_meta) = match got {
            Ok(Got::NotModified) => (stored, None),
            Ok(Got::Fresh(t, et, lm)) => (Some(t), Some((et, lm))),
            Err(e) => { log(&format!("[ics] feed {} ({host}) failed: {e}", key(&f.id))); cache.feed_errors.insert(f.id.clone(), e.clone()); errors.push(format!("{name} ({host}): {e}")); (None, None) }
        };
        let Some(text) = text else { continue };
        match ics::parse(&text) {
            Ok(feed) => {
                // stored only once readable: a corrupt download never replaces a good copy
                if let Some((et, lm)) = fresh_meta { save_stored(&f.id, &url, &text, et, lm); }
                let preset = calendar_of(f).color_token.unwrap_or_default();
                let fresh: Vec<Event> = ics::expand(&feed, &f.id, &preset, start, end);
                log(&format!("[ics] feed {} ({host}): {} events", key(&f.id), fresh.len()));
                cache.events.retain(|e| e.calendar_id.as_deref() != Some(f.id.as_str()));
                cache.events.extend(fresh);
            }
            Err(e) => { log(&format!("[ics] feed {} ({host}) unreadable: {e}", key(&f.id))); cache.feed_errors.insert(f.id.clone(), "not-cal".into()); errors.push(format!("{name} ({host}): not-cal")); }
        }
    }
    errors
}

/// v1.3 AddIcsFeedAsync: validate, name it, protect the URL. Errors are codes for the UI:
/// bad-url, dup, not-cal, too-big, net:<host>, timeout:<host>, http:<code>, redirects, unsafe-redirect
pub fn add(h: &mut dyn Http, raw: &str, name: &str, color: &str, existing: &[IcsFeed]) -> Result<(IcsFeed, Vec<Event>, Calendar), String> {
    let url = ics::normalize_feed_url(raw).ok_or("bad-url")?;
    if existing.iter().filter_map(feed_url).any(|u| u.eq_ignore_ascii_case(&url)) { return Err("dup".into()); }
    let host = ics::host_hint(&url);
    let Got::Fresh(text, et, lm) = download(h, &url, None, None)? else { return Err("net".into()) };
    let feed = ics::parse(&text).map_err(|_| "not-cal".to_string())?;
    let mut nm: String = if name.trim().is_empty() { ics::calendar_name(&feed).unwrap_or_else(|| ics::fallback_name(&host)) } else { name.trim().to_string() };
    if nm.chars().count() > 60 { nm = nm.chars().take(60).collect::<String>().trim().to_string(); }
    let id = format!("{}{}", ics::ID_PREFIX, crate::util::hash16(&format!("{}{:?}{}", url, std::time::SystemTime::now(), std::process::id()))[..12].to_ascii_lowercase());
    let cfg = IcsFeed { id: id.clone(), name: nm, protected_url: Some(crate::util::protect(&url).ok_or("dpapi")?), url: None, color_preset: if color.is_empty() { "preset4".into() } else { color.into() }, enabled: true };
    save_stored(&id, &url, &text, et, lm);
    let (start, end) = window();
    let evs = ics::expand(&feed, &id, &cfg.color_preset, start, end);
    log(&format!("[ics] added feed {} ({host}): {} events", key(&id), evs.len()));
    let cal = calendar_of(&cfg);
    Ok((cfg, evs, cal))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Fake { routes: HashMap<String, Resp>, seen: Vec<(String, Vec<(String, String)>)> }
    impl Http for Fake {
        fn get(&mut self, url: &str, headers: &[(&str, String)], _max: usize) -> Result<Resp, String> {
            self.seen.push((url.to_string(), headers.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()));
            self.routes.get(url).cloned().ok_or_else(|| "net".to_string())
        }
    }
    fn ok(body: &str, etag: Option<&str>) -> Resp { Resp { status: 200, body: body.as_bytes().to_vec(), etag: etag.map(String::from), ..Default::default() } }
    fn redirect(to: &str) -> Resp { Resp { status: 302, location: Some(to.into()), ..Default::default() } }
    const CAL: &str = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:x\r\nDTSTART:20261216T090000Z\r\nDTEND:20261216T100000Z\r\nSUMMARY:A\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn bug9d_redirects_are_checked_at_every_hop() {
        let mut f = Fake { routes: HashMap::new(), seen: vec![] };
        f.routes.insert("https://a.example/c.ics".into(), redirect("https://b.example/c2.ics"));
        f.routes.insert("https://b.example/c2.ics".into(), ok(CAL, None));
        assert!(matches!(download(&mut f, "webcal://a.example/c.ics", None, None), Ok(Got::Fresh(..))));
        // to a private address: refused
        f.routes.insert("https://a.example/evil.ics".into(), redirect("https://169.254.169.254/latest/meta-data"));
        assert_eq!(download(&mut f, "https://a.example/evil.ics", None, None), Err("unsafe-redirect".into()));
        f.routes.insert("https://a.example/down.ics".into(), redirect("http://a.example/plain.ics"));
        assert_eq!(download(&mut f, "https://a.example/down.ics", None, None), Err("unsafe-redirect".into()));
        // loop: stops after 5 hops
        f.routes.insert("https://a.example/loop.ics".into(), redirect("/loop.ics"));
        assert_eq!(download(&mut f, "https://a.example/loop.ics", None, None), Err("redirects".into()));
        // not a calendar (a login page)
        f.routes.insert("https://a.example/login".into(), ok("<html>sign in</html>", None));
        assert_eq!(download(&mut f, "https://a.example/login", None, None), Err("not-cal".into()));
        f.routes.insert("https://a.example/gone".into(), Resp { status: 404, ..Default::default() });
        assert_eq!(download(&mut f, "https://a.example/gone", None, None), Err("http:404".into()));
    }

    #[test]
    fn relative_redirects_keep_the_port_and_read_queries_as_queries() {
        let mut f = Fake { routes: HashMap::new(), seen: vec![] };
        f.routes.insert("https://a.example:8443/c.ics".into(), redirect("/d.ics"));
        f.routes.insert("https://a.example:8443/d.ics".into(), ok(CAL, None));
        assert!(matches!(download(&mut f, "https://a.example:8443/c.ics", None, None), Ok(Got::Fresh(..))), "{:?}", f.seen.iter().map(|s| &s.0).collect::<Vec<_>>());
        f.routes.insert("https://a.example/q.ics".into(), redirect("/x?next=https://b.example/y"));
        f.routes.insert("https://a.example/x?next=https://b.example/y".into(), ok(CAL, None));
        assert!(matches!(download(&mut f, "https://a.example/q.ics", None, None), Ok(Got::Fresh(..))), "a URL inside the query is not a new host");
        assert_eq!(resolve_location("https://a.example/dir/c.ics", "d.ics").as_deref(), Some("https://a.example/dir/d.ics"));
        assert_eq!(resolve_location("https://a.example/c.ics", "//b.example/e.ics").as_deref(), Some("https://b.example/e.ics"));
    }

    #[test]
    fn etag_is_sent_and_304_reuses_the_stored_feed() {
        let mut f = Fake { routes: HashMap::new(), seen: vec![] };
        f.routes.insert("https://a.example/c.ics".into(), Resp { status: 304, ..Default::default() });
        assert_eq!(download(&mut f, "https://a.example/c.ics", Some("\"v1\""), None), Ok(Got::NotModified));
        assert!(f.seen[0].1.iter().any(|(k, v)| k == "If-None-Match" && v == "\"v1\""));
    }

    #[test]
    fn bug9b_failed_feed_keeps_its_events_and_reports() {
        let mut cache = Cache::default();
        let feed = IcsFeed { id: "ics:aaaa11112222".into(), name: "Home".into(), protected_url: None, url: Some("https://a.example/home.ics".into()), color_preset: "preset8".into(), enabled: true };
        let mut f = Fake { routes: HashMap::new(), seen: vec![] };
        f.routes.insert("https://a.example/home.ics".into(), ok(CAL, None));
        let errs = sync_into(&mut f, std::slice::from_ref(&feed), &mut cache);
        assert!(errs.is_empty());
        let n = cache.events.iter().filter(|e| e.calendar_id.as_deref() == Some("ics:aaaa11112222")).count();
        // the feed now fails (server error, then a corrupt body): its events stay, the error is reported
        f.routes.insert("https://a.example/home.ics".into(), Resp { status: 503, ..Default::default() });
        // only this feed's stored copy: tests run in parallel and share the store folder
        forget(&feed.id);
        let errs = sync_into(&mut f, std::slice::from_ref(&feed), &mut cache);
        assert_eq!(errs.len(), 1);
        assert!(errs[0].contains("http:503") && !errs[0].contains("home.ics"), "host only, never the URL: {}", errs[0]);
        assert_eq!(cache.events.iter().filter(|e| e.calendar_id.as_deref() == Some("ics:aaaa11112222")).count(), n);
        f.routes.insert("https://a.example/home.ics".into(), ok("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nDTSTART:2026", None));
        let errs = sync_into(&mut f, std::slice::from_ref(&feed), &mut cache);
        assert_eq!(errs.len(), 1, "corrupt feed reported");
        assert_eq!(cache.events.iter().filter(|e| e.calendar_id.as_deref() == Some("ics:aaaa11112222")).count(), n);
        assert!(cache.calendars.iter().any(|c| c.id == "ics:aaaa11112222" && c.color_token.as_deref() == Some("preset8")));
        // removed feed: its events and calendar go
        sync_into(&mut f, &[], &mut cache);
        assert!(cache.events.iter().all(|e| e.calendar_id.as_deref() != Some("ics:aaaa11112222")));
        assert!(cache.calendars.iter().all(|c| c.id != "ics:aaaa11112222"));
    }

    #[test]
    fn bug9e_feed_url_never_in_file_names() {
        let id = "ics:abcdef123456";
        save_stored(id, "https://secret.example/private-token-xyz/basic.ics", CAL, None, None);
        for e in std::fs::read_dir(store_dir()).unwrap() {
            let n = e.unwrap().file_name().to_string_lossy().to_string();
            assert!(!n.contains("secret") && !n.contains("token") && !n.contains("basic"), "{n}");
        }
        let meta = std::fs::read_to_string(store_dir().join("abcdef123456.json")).unwrap();
        assert!(!meta.contains("secret"), "{meta}");
        forget(id);
    }
}
