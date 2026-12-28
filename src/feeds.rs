//! ICS subscriptions: download (conditional GET, checked redirects, 10 MB cap), on-disk feed
//! cache named by feed id (never by URL), expansion into the event cache, add / validate.
//! A feed that fails keeps its previous events and is reported, so a broken feed never
//! passes for free time (ics-calendar plugin rule).

use crate::ics;
use crate::model::{Cache, Calendar, IcsFeed, log, own_dir};
use crate::net::{Http, Resp};
use chrono::{Duration, Utc};

const MAX_REDIRECTS: usize = 5;
/// a download (every hop) ends after this long
const DOWNLOAD_DEADLINE: std::time::Duration = std::time::Duration::from_secs(60);

#[derive(Debug, PartialEq)]
pub enum Got { Fresh(String, Option<String>, Option<String>), NotModified }

/// GET with up to 5 redirects, each one re-checked (https, public host), like v1.3
pub fn download(h: &mut dyn Http, url: &str, etag: Option<&str>, last_mod: Option<&str>) -> Result<Got, String> {
    // one deadline for the whole chain of redirects, not one per hop
    h.set_deadline(Some(std::time::Instant::now() + DOWNLOAD_DEADLINE));
    let r = download_hops(h, url, etag, last_mod);
    h.set_deadline(None);
    r
}

fn download_hops(h: &mut dyn Http, url: &str, etag: Option<&str>, last_mod: Option<&str>) -> Result<Got, String> {
    let mut cur = ics::normalize_feed_url(url).ok_or("bad-url")?;
    for hop in 0..=MAX_REDIRECTS {
        // an error names the host that failed, not the first one of the chain
        let host = ics::host_hint(&cur);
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

/// readable URL of a feed (DPAPI, ours)
pub fn feed_url(f: &IcsFeed) -> Option<String> {
    // DPAPI-protected only: a plain `url` in settings.json (v1.3's legacy field, converted by
    // the import) is refused, so a URL written there by hand or by another program is not used
    f.protected_url.as_deref().and_then(|p| crate::util::unprotect(p, crate::util::OWN_ENTROPY)).and_then(|u| ics::normalize_feed_url(&u))
}

fn store_dir() -> std::path::PathBuf { own_dir().join("ics") }
/// file name from the feed id ("ics:3f2a..." -> "3f2a..."), never from the URL
pub fn key(id: &str) -> String { id.trim_start_matches(ics::ID_PREFIX).chars().filter(|c| c.is_ascii_alphanumeric()).collect() }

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
    // the copy first, then its meta, each whole (temp + rename): an exit mid-write never leaves
    // an etag next to a cut file
    if crate::model::write_atomic(&d.join(format!("{}.ics", key(id))), raw.as_bytes()).is_err() { return; }
    let _ = crate::model::write_atomic(&d.join(format!("{}.json", key(id))), &serde_json::to_vec(&Meta { url_hash: crate::util::hash16(url), etag, last_modified: lm }).unwrap_or_default());
}
/// The ICS folder holds the stored copies of the feeds in the settings only (a feed deleted
/// while its download ran, or before an exit, is removed here). Returns the files removed.
pub fn sweep_store(dir: &std::path::Path, keep: &[IcsFeed]) -> usize {
    let keys: Vec<String> = keep.iter().map(|f| key(&f.id)).collect();
    let mut n = 0;
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some((stem, rest)) = name.split_once('.') else { continue };
        let ours = !stem.is_empty() && stem.chars().all(|c| c.is_ascii_alphanumeric()) && (rest.starts_with("ics") || rest.starts_with("json") || rest.starts_with("tmp-"));
        if ours && !keys.iter().any(|k| k.eq_ignore_ascii_case(stem)) && std::fs::remove_file(e.path()).is_ok() { n += 1; }
    }
    n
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

/// The local dates a feed read in full vouches for: its UTC window as whole local days, inward
pub fn covered_days((a, b): (i64, i64)) -> (chrono::NaiveDate, chrono::NaiveDate) {
    use chrono::TimeZone;
    let la = chrono::Local.timestamp_opt(a, 0).single().unwrap_or_else(chrono::Local::now);
    let from = if la.time() == chrono::NaiveTime::MIN { la.date_naive() } else { la.date_naive() + Duration::days(1) };
    let to = chrono::Local.timestamp_opt(b, 0).single().map(|t| t.date_naive()).unwrap_or(from);
    (from, to)
}

/// The local dates a parsed feed vouches for: none when a work limit cut it; up to the local
/// date of the first occurrence the 1,000 cap dropped (a busy calendar is known that far)
pub fn feed_days(win: (i64, i64), cut: bool, capped_at: Option<i64>) -> Option<(chrono::NaiveDate, chrono::NaiveDate)> {
    use chrono::TimeZone;
    if cut { return None; }
    let (lo, hi) = covered_days(win);
    let hi = capped_at.map(|t| chrono::Local.timestamp_opt(t, 0).single().map(|t| t.date_naive()).unwrap_or(lo).min(hi)).unwrap_or(hi);
    Some((lo, hi))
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
    cache.coverage.retain(|id, _| !id.starts_with(ics::ID_PREFIX) || on.iter().any(|f| f.id == *id));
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
                let (fresh, cut, capped) = ics::expand_checked(&feed, &f.id, &preset, start, end);
                log(&format!("[ics] feed {} ({host}): {} events{}", key(&f.id), fresh.len(), if cut { ", cut by a work limit" } else if capped.is_some() { ", 1000 kept" } else { "" }));
                // a feed cut by a work limit is incomplete: reported, so its gaps never read as free
                if cut { cache.feed_errors.insert(f.id.clone(), "too-complex".into()); errors.push(format!("{name} ({host}): too-complex")); }
                cache.events.retain(|e| e.calendar_id.as_deref() != Some(f.id.as_str()));
                cache.events.extend(fresh);
                // read in full (a copy, or 304 with the stored one): its window is known
                cache.coverage.remove(&f.id);
                if let Some((a, b)) = feed_days((start, end), cut, capped) { cache.add_coverage(&f.id, a, b); }
            }
            Err(e) => { log(&format!("[ics] feed {} ({host}) unreadable: {e}", key(&f.id))); cache.feed_errors.insert(f.id.clone(), "not-cal".into()); errors.push(format!("{name} ({host}): not-cal")); }
        }
    }
    errors
}

/// v1.3 AddIcsFeedAsync: validate, name it, protect the URL. Errors are codes for the UI:
/// bad-url, dup, not-cal, too-big, net:<host>, timeout:<host>, http:<code>, redirects, unsafe-redirect
pub fn add(h: &mut dyn Http, raw: &str, name: &str, color: &str, existing: &[IcsFeed]) -> Result<crate::mcp::IcsAdded, String> {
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
    // the same check as a refresh: a feed cut by a work limit is added, known for no date
    let (evs, cut, capped) = ics::expand_checked(&feed, &id, &cfg.color_preset, start, end);
    log(&format!("[ics] added feed {} ({host}): {} events{}", key(&id), evs.len(), if cut { ", cut by a work limit" } else if capped.is_some() { ", 1000 kept" } else { "" }));
    let cal = calendar_of(&cfg);
    Ok((cfg, evs, cal, feed_days((start, end), cut, capped)))
}

/// settings.json unreadable at start: the feed list holds only the feeds added in this session,
/// so the older feeds' calendars, events, known dates and errors of `prev` are kept (sync_into
/// drops every feed it was not given), except the feeds deleted in this session
pub fn keep_other_feeds(c: &mut Cache, prev: &Cache, feeds: &[IcsFeed], deleted: &[String]) {
    let other = |id: &str| id.starts_with(ics::ID_PREFIX) && !feeds.iter().any(|f| f.id == id) && !deleted.iter().any(|d| d == id);
    for x in prev.calendars.iter().filter(|x| other(&x.id)) { if !c.calendars.iter().any(|y| y.id == x.id) { c.calendars.push(x.clone()); } }
    let have: std::collections::HashSet<String> = c.events.iter().map(|e| e.id.clone()).collect();
    c.events.extend(prev.events.iter().filter(|e| e.calendar_id.as_deref().map(other).unwrap_or(false) && !have.contains(&e.id)).cloned());
    for (id, r) in prev.coverage.iter().filter(|(id, _)| other(id)) { c.coverage.entry(id.clone()).or_insert_with(|| r.clone()); }
    for (id, e) in prev.feed_errors.iter().filter(|(id, _)| other(id)) { c.feed_errors.entry(id.clone()).or_insert_with(|| e.clone()); }
}

/// What an added feed's read vouches for, in both copies of the cache (worker and UI)
pub fn note_added(cache: &mut Cache, id: &str, days: Option<(chrono::NaiveDate, chrono::NaiveDate)>) {
    match days {
        Some((a, b)) => {
            // the first and only source (never synced, or no source before it): the data is
            // from now, not "Data from -"; another source (a calendar in the cache, or one that
            // failed) keeps its own time and state
            let no_source = cache.last_error.as_deref() == Some("no-source");
            let other = cache.calendars.iter().any(|c| c.id != id) || cache.last_error.as_deref().is_some_and(|e| !e.is_empty() && e != "no-source");
            if no_source || (cache.synced_at_utc.is_none() && !other) { cache.synced_at_utc = Some(Utc::now().to_rfc3339()); }
            cache.add_coverage(id, a, b)
        }
        None => { cache.feed_errors.insert(id.to_string(), "too-complex".into()); }
    }
    // a source now exists: the "no source" failure the worker saved is over (other errors stay)
    if cache.last_error.as_deref() == Some("no-source") { cache.last_error = None; cache.sync_failed = false; }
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
        let feed = IcsFeed { id: "ics:aaaa11112222".into(), name: "Home".into(), protected_url: crate::util::protect("https://a.example/home.ics"), url: None, color_preset: "preset8".into(), enabled: true };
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

    #[test]
    fn tek2_only_a_feed_that_was_read_is_known() {
        let mut cache = Cache::default();
        let mk = |id: &str, url: &str| IcsFeed { id: id.into(), name: "F".into(), protected_url: crate::util::protect(url), url: None, color_preset: "preset4".into(), enabled: true };
        let good = mk("ics:bbbb11112222", "https://b.example/good.ics");
        let bad = mk("ics:cccc11112222", "https://c.example/bad.ics");
        forget(&good.id); forget(&bad.id);
        let mut f = Fake { routes: HashMap::new(), seen: vec![] };
        f.routes.insert("https://b.example/good.ics".into(), ok(CAL, None));
        f.routes.insert("https://c.example/bad.ics".into(), Resp { status: 503, ..Default::default() });
        let errs = sync_into(&mut f, &[good.clone(), bad.clone()], &mut cache);
        assert_eq!(errs.len(), 1);
        let today = chrono::Local::now().date_naive();
        assert!(cache.is_covered(&good.id, today) && cache.is_covered(&good.id, today + Duration::days(20)), "the feed that was read is known");
        assert!(!cache.is_covered(&bad.id, today), "a feed that never came back is not");
        forget(&good.id);
    }

    #[test]
    fn tek2_the_store_keeps_only_the_feeds_of_the_settings() {
        let dir = std::env::temp_dir().join(format!("fc-sweep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for n in ["aaaa11112222.ics", "aaaa11112222.json", "dddd11112222.ics", "dddd11112222.json", "dddd11112222.ics.tmp-1-2-3", "notes.txt"] { std::fs::write(dir.join(n), "x").unwrap(); }
        let keep = IcsFeed { id: "ics:aaaa11112222".into(), protected_url: Some("dpapi:x".into()), enabled: false, ..Default::default() };
        let n = sweep_store(&dir, std::slice::from_ref(&keep));
        let left: std::collections::BTreeSet<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(n, 3, "{left:?}");
        assert!(left.contains("aaaa11112222.ics") && left.contains("aaaa11112222.json"), "a feed turned off keeps its copy: {left:?}");
        assert!(!left.iter().any(|f| f.starts_with("dddd")), "a deleted feed's calendar does not stay on disk: {left:?}");
        assert!(left.contains("notes.txt"), "only feed files are touched");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn final_the_store_matches_file_names_whatever_their_case() {
        // Windows disks ignore case: a feed's copy written under another case is still its own
        let dir = std::env::temp_dir().join(format!("fc-sweep-case-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for n in ["dup111112222.ics", "dup111112222.json"] { std::fs::write(dir.join(n), "x").unwrap(); }
        let keep = IcsFeed { id: "ics:Dup111112222".into(), protected_url: Some("dpapi:x".into()), enabled: false, ..Default::default() };
        assert_eq!(sweep_store(&dir, std::slice::from_ref(&keep)), 0);
        assert!(dir.join("dup111112222.ics").exists() && dir.join("dup111112222.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tek2_a_network_error_names_the_host_that_failed() {
        let mut f = Fake { routes: HashMap::new(), seen: vec![] };
        f.routes.insert("https://a.example/c.ics".into(), redirect("https://b.example/c.ics"));
        assert_eq!(download(&mut f, "https://a.example/c.ics", None, None), Err("net:b.example".into()));
    }

    /// 1,100 one-off meetings over the 42-day window (26 a day): a busy team or room calendar
    fn busy_feed() -> String {
        let d0 = Utc::now().date_naive() - Duration::days(7);
        let mut body = String::from("BEGIN:VCALENDAR\r\n");
        for k in 0..1100 { let d = (d0 + Duration::days((k % 42) as i64)).format("%Y%m%d"); let h = 7 + (k / 42) % 14; body.push_str(&format!("BEGIN:VEVENT\r\nUID:m{k}\r\nDTSTART:{d}T{h:02}0000Z\r\nDTEND:{d}T{h:02}3000Z\r\nSUMMARY:m\r\nEND:VEVENT\r\n")); }
        body + "END:VCALENDAR\r\n"
    }

    #[test]
    fn r3_a_busy_feed_is_known_up_to_the_cap_not_too_complex() {
        let feed = IcsFeed { id: "ics:ffff11112222".into(), name: "Busy".into(), protected_url: crate::util::protect("https://busy.example/c.ics"), url: None, color_preset: "preset4".into(), enabled: true };
        forget(&feed.id);
        let mut f = Fake { routes: HashMap::new(), seen: vec![] };
        f.routes.insert("https://busy.example/c.ics".into(), ok(&busy_feed(), None));
        let mut cache = Cache::default();
        let errs = sync_into(&mut f, std::slice::from_ref(&feed), &mut cache);
        forget(&feed.id);
        assert!(errs.is_empty() && cache.feed_errors.is_empty(), "1,000 meetings kept is not a work limit: {errs:?}");
        assert_eq!(cache.events.len(), ics::MAX_OCCURRENCES);
        let today = chrono::Local::now().date_naive();
        assert!(cache.is_covered(&feed.id, today) && cache.is_covered(&feed.id, today + Duration::days(29)), "known up to the cap");
        assert!(!cache.is_covered(&feed.id, today + Duration::days(32)), "the days the cap dropped stay unknown");
    }

    #[test]
    fn r3_known_dates_come_from_the_window_the_feed_was_read_for() {
        use chrono::TimeZone;
        let day = |y, m, d| chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap();
        let ts = |d: chrono::NaiveDate| chrono::Local.from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap()).earliest().unwrap().timestamp();
        let win = (ts(day(2026, 12, 15)), ts(day(2027, 1, 26)));
        assert_eq!(feed_days(win, false, None), Some((day(2026, 12, 15), day(2027, 1, 26))));
        assert_eq!(feed_days(win, false, Some(ts(day(2027, 1, 10)) + 3600)), Some((day(2026, 12, 15), day(2027, 1, 10))), "up to the cap's date");
        assert_eq!(feed_days(win, true, None), None, "a work limit: nothing known");
    }

    #[test]
    fn r3_an_added_feed_brings_its_cut_and_its_known_dates() {
        let today = chrono::Local::now().date_naive();
        let mut f = Fake { routes: HashMap::new(), seen: vec![] };
        f.routes.insert("https://busy.example/c.ics".into(), ok(&busy_feed(), None));
        let (cfg, evs, _, days) = add(&mut f, "https://busy.example/c.ics", "", "", &[]).unwrap();
        forget(&cfg.id);
        assert_eq!(evs.len(), ics::MAX_OCCURRENCES);
        let (lo, hi) = days.expect("a busy feed is known up to its cap");
        assert!(lo <= today && hi > today + Duration::days(29) && hi < today + Duration::days(32), "{lo}..{hi}");
        // cut by a work limit (a rule stopped by its budget): added, no date known, too complex
        let list = |n: u32| (0..n).map(|x| x.to_string()).collect::<Vec<_>>().join(",");
        let mut body = String::from("BEGIN:VCALENDAR\r\n");
        for k in 0..12 { body.push_str(&format!("BEGIN:VEVENT\r\nUID:c{k}\r\nDTSTART:19000101T000000Z\r\nDTEND:19000101T000001Z\r\nRRULE:FREQ=DAILY;COUNT=2000000000;BYHOUR={};BYMINUTE={};BYSECOND={}\r\nSUMMARY:x\r\nEND:VEVENT\r\n", list(24), list(60), list(60))); }
        body.push_str("END:VCALENDAR\r\n");
        f.routes.insert("https://cut.example/c.ics".into(), ok(&body, None));
        let (cfg, _, cal, days) = add(&mut f, "https://cut.example/c.ics", "", "", &[]).unwrap();
        forget(&cfg.id);
        assert_eq!(days, None, "a feed cut by a work limit vouches for no date");
        let mut cache = Cache::default();
        note_added(&mut cache, &cal.id, days);
        assert!(!cache.is_covered(&cal.id, today) && cache.feed_errors.get(&cal.id).map(String::as_str) == Some("too-complex"));
    }

    #[test]
    fn tek2_a_plain_text_url_in_settings_is_refused() {
        // 2.0 only stores feed URLs DPAPI-protected; a plain `url` (v1.3's legacy field) is read
        // once by the v1.3 import, never used from settings.json
        let f = IcsFeed { id: "ics:eeee11112222".into(), url: Some("https://a.example/home.ics".into()), enabled: true, ..Default::default() };
        assert_eq!(feed_url(&f), None);
        let p = IcsFeed { protected_url: crate::util::protect("https://a.example/home.ics"), ..f.clone() };
        assert_eq!(feed_url(&p).as_deref(), Some("https://a.example/home.ics"));
    }
    #[test]
    fn r210_a_feed_added_after_no_source_ends_the_saved_failure() {
        // 2.0.10: the worker saves "no-source" as a failed sync; the feed added next is a source,
        // so cache.json (the Command Palette reads it) must not keep saying "failed"
        let d = chrono::NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        for days in [Some((d, d + chrono::Duration::days(30))), None] {
            let mut c = Cache { last_error: Some("no-source".into()), sync_failed: true, ..Default::default() };
            note_added(&mut c, "ics:first1112222", days);
            assert!(c.last_error.is_none() && !c.sync_failed, "{days:?}: {:?}", c.last_error);
        }
        // a Work IQ failure is not ended by a feed
        let mut c = Cache { last_error: Some("workiq:exited".into()), sync_failed: true, ..Default::default() };
        note_added(&mut c, "ics:first1112222", Some((d, d + chrono::Duration::days(30))));
        assert!(c.sync_failed && c.last_error.as_deref() == Some("workiq:exited"));
    }

    #[test]
    fn l205_the_first_feed_added_gives_the_data_its_time() {
        let d = chrono::NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        let days = Some((d, d + chrono::Duration::days(30)));
        // the first and only source: its read is the data's time (not "Data from -")
        let mut c = Cache::default();
        note_added(&mut c, "ics:first1112222", days);
        assert!(c.synced_local().is_some());
        let mut c = Cache { synced_at_utc: Some("2026-12-20T08:00:00+00:00".into()), last_error: Some("no-source".into()), ..Default::default() };
        note_added(&mut c, "ics:first1112222", days);
        assert_ne!(c.synced_at_utc.as_deref(), Some("2026-12-20T08:00:00+00:00"), "after no source at all, the feed is the data");
        // another source's time and state are its own
        let mut c = Cache { synced_at_utc: Some("2026-12-20T08:00:00+00:00".into()), last_error: Some("workiq:pages:1".into()), ..Default::default() };
        note_added(&mut c, "ics:second112222", days);
        assert_eq!(c.synced_at_utc.as_deref(), Some("2026-12-20T08:00:00+00:00"));
        // a feed cut by a work limit vouches for nothing
        let mut c = Cache::default();
        note_added(&mut c, "ics:cut011112222", None);
        assert!(c.synced_at_utc.is_none());
    }

    #[test]
    fn l205_a_feed_added_while_settings_are_unreadable_keeps_the_older_feeds() {
        // settings.json unreadable: the feed list holds only the feed added in this session. Its
        // sync keeps the older feed's calendar, meetings, known dates and error
        let old = IcsFeed { id: "ics:old011112222".into(), name: "Old".into(), protected_url: None, url: None, color_preset: "preset4".into(), enabled: true };
        let new = IcsFeed { id: "ics:new011112222".into(), name: "New".into(), protected_url: crate::util::protect("https://n.example/new.ics"), url: None, color_preset: "preset8".into(), enabled: true };
        let mut cache = Cache::default();
        cache.calendars.push(calendar_of(&old));
        cache.events.push(crate::model::Event { id: "o1".into(), calendar_id: Some(old.id.clone()), start_utc: "2026-12-16T09:00:00Z".into(), end_utc: "2026-12-16T10:00:00Z".into(), ..Default::default() });
        cache.add_coverage(&old.id, chrono::NaiveDate::from_ymd_opt(2026, 12, 15).unwrap(), chrono::NaiveDate::from_ymd_opt(2027, 1, 20).unwrap());
        cache.feed_errors.insert(old.id.clone(), "http:503".into());
        let prev = cache.clone();
        let mut f = Fake { routes: HashMap::new(), seen: vec![] };
        // a meeting tomorrow: a fixed date fell out of the sync window days after it was written
        let d = (chrono::Utc::now() + chrono::Duration::days(1)).format("%Y%m%d").to_string();
        let cal = CAL.replace("20261216T09", &format!("{d}T09")).replace("20261216T10", &format!("{d}T10"));
        f.routes.insert("https://n.example/new.ics".into(), ok(&cal, None));
        sync_into(&mut f, std::slice::from_ref(&new), &mut cache);
        keep_other_feeds(&mut cache, &prev, std::slice::from_ref(&new), &[]);
        forget(&new.id);
        assert!(cache.calendars.iter().any(|c| c.id == old.id) && cache.calendars.iter().any(|c| c.id == new.id));
        assert_eq!(cache.events.iter().filter(|e| e.id == "o1").count(), 1, "the older feed's meeting, once");
        assert!(cache.events.iter().any(|e| e.calendar_id.as_deref() == Some(new.id.as_str())));
        assert!(cache.coverage.contains_key(&old.id) && cache.feed_errors.get(&old.id).map(|e| e.as_str()) == Some("http:503"));
        keep_other_feeds(&mut cache, &prev, std::slice::from_ref(&new), &[]);
        assert_eq!(cache.calendars.iter().filter(|c| c.id == old.id).count(), 1, "kept once");
    }

    #[test]
    fn last_a_feed_deleted_this_session_is_not_kept_when_settings_are_unreadable() {
        let old = IcsFeed { id: "ics:old011112222".into(), name: "Old".into(), enabled: true, ..Default::default() };
        let gone = IcsFeed { id: "ics:gone11112222".into(), name: "Gone".into(), enabled: true, ..Default::default() };
        let mut prev = Cache::default();
        for f in [&old, &gone] {
            prev.calendars.push(calendar_of(f));
            prev.events.push(crate::model::Event { id: format!("{}::e", f.id), calendar_id: Some(f.id.clone()), ..Default::default() });
        }
        let mut c = Cache::default();
        keep_other_feeds(&mut c, &prev, &[], std::slice::from_ref(&gone.id));
        assert!(c.calendars.iter().any(|x| x.id == old.id), "an older feed is kept");
        assert!(!c.calendars.iter().any(|x| x.id == gone.id) && !c.events.iter().any(|e| e.calendar_id.as_deref() == Some(gone.id.as_str())), "a deleted one stays deleted");
    }

    #[test]
    fn last_an_added_feed_stamps_the_data_time_only_when_it_is_the_only_source() {
        let d = chrono::NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        let days = Some((d, d + chrono::Duration::days(30)));
        // Work IQ never synced and failed: its state is its own, the feed does not hide it
        let mut c = Cache { last_error: Some("workiq:stopped".into()), ..Default::default() };
        note_added(&mut c, "ics:first1112222", days);
        assert!(c.synced_at_utc.is_none(), "a failed source is not fresh data");
        // a Work IQ calendar is in the cache, never synced in this file
        let mut c = Cache::default();
        c.calendars.push(crate::model::Calendar { id: "cal1".into(), ..Default::default() });
        note_added(&mut c, "ics:first1112222", days);
        assert!(c.synced_at_utc.is_none(), "another source keeps its own time");
        // alone: the feed's read is the data's time
        let mut c = Cache::default();
        c.calendars.push(calendar_of(&IcsFeed { id: "ics:first1112222".into(), ..Default::default() }));
        note_added(&mut c, "ics:first1112222", days);
        assert!(c.synced_at_utc.is_some());
    }
}
