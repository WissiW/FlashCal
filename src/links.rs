//! Join links that only sit in the invitation text (2.0.3).
//!
//! Many invitations carry no online-meeting metadata: large internal events, forwarded
//! invites, Zoom or Meet calls ("Join via Teams details below" in the location). Their link is
//! in the location or in the HTML body. The location is read for free; the body costs one Work
//! IQ request per event (`/me/events/{id}?$select=body`), so it is asked only for events that
//! hint at an online meeting in the next 48 hours (after a sync, never during one) or when
//! their detail sheet opens. Only the link found is kept (links.json), never the text.

use crate::mcp::{BATCH, Fetcher, fetch_all};
use crate::model::{Cache, Event, log, own_dir};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Background lookups per sync (the sheet asks for one event at a time on top of that)
pub const MAX_PER_SYNC: usize = 10;
/// The background lookup covers events that start within this window (banner, reminders)
pub const HORIZON_S: i64 = 48 * 3600;
/// A stored answer is asked again when the event changed in Outlook or after this long
pub const RECHECK_S: i64 = 6 * 3600;
/// A label counts for a link that starts at most this many text characters after it
const LABEL_REACH: usize = 300;
/// Teams' own join labels: "Join", "Rejoindre" (contains "join"), "Unirse", "Participar" /
/// "Ingressar" (es, pt), "Deelnemen", "Teilnehmen". Not "participate": "How to participate:
/// submit your questions at ..." is not a join link.
const LABELS: [&str; 6] = ["join", "unirse", "participar", "ingressar", "deelnemen", "teilnehmen"];
/// Location or title words that make a body lookup worth one request
const HINTS: [&str; 10] = ["teams", "zoom", "webex", "meet.google", "google meet", "join", "online", "en ligne", "virtual", "https://"];

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Kind { Meeting, Weak }

/// A meeting link we accept, normalised (https only, known meeting hosts; aka.ms is a weak
/// candidate kept only right after a "Join" label when nothing better is there)
pub fn classify(raw: &str) -> Option<(String, Kind)> {
    let raw = unwrap_safelinks(raw.trim());
    let u = crate::ics::parse_url(&raw)?;
    if u.scheme != "https" || u.userinfo { return None; }
    let h = u.host.as_str();
    let p = u.path_query.to_ascii_lowercase();
    let teams = h == "teams.microsoft.com" || h == "teams.live.com" || h.ends_with(".teams.microsoft.us");
    let zoom = h == "zoom.us" || h.ends_with(".zoom.us");
    let webex = h == "webex.com" || h.ends_with(".webex.com");
    let meeting = (teams && (p.starts_with("/l/meetup-join/") || p.starts_with("/meet/")))
        || (zoom && ["/j/", "/w/", "/my/", "/s/"].iter().any(|x| p.starts_with(x)))
        || (h == "meet.google.com" && p.len() > 1 && !p.starts_with("/_") && !p.starts_with("/?"))
        || (webex && (p.contains("j.php") || p.starts_with("/meet/") || p.starts_with("/join/") || p.contains("/joinservice/")));
    if meeting { return crate::ics::sanitize_https_url(&raw).map(|s| (s, Kind::Meeting)); }
    if h == "aka.ms" && p.len() > 1 { return Some((u.absolute(), Kind::Weak)); }
    None
}

/// Outlook SafeLinks wrapper -> the URL it protects (its `url=` parameter)
pub fn unwrap_safelinks(raw: &str) -> String {
    let Some(u) = crate::ics::parse_url(raw) else { return raw.to_string() };
    if !u.host.ends_with(".safelinks.protection.outlook.com") { return raw.to_string(); }
    let q = u.path_query.split_once('?').map(|x| x.1).unwrap_or("");
    for kv in q.split('&') {
        if let Some(v) = kv.strip_prefix("url=") { return pct_decode(v); }
    }
    raw.to_string()
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(x), Some(y)) = ((b[i + 1] as char).to_digit(16), (b[i + 2] as char).to_digit(16)) { out.push((x * 16 + y) as u8); i += 3; continue; }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Largest char boundary <= i
fn floor(s: &str, i: usize) -> usize { let mut i = i.min(s.len()); while !s.is_char_boundary(i) { i -= 1; } i }

fn decode_entities(s: &str) -> String {
    if !s.contains('&') { return s.to_string(); }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(k) = rest.find('&') {
        out.push_str(&rest[..k]);
        let tail = &rest[k..];
        let end = tail[1..].find(|c: char| c == ';' || c == '&' || c.is_whitespace() || c == '<').map(|x| x + 1);
        let (ent, len) = match end { Some(e) if tail[e..].starts_with(';') && e <= 10 => (&tail[1..e], e + 1), _ => ("", 0) };
        let ch = match ent {
            "amp" => Some('&'), "lt" => Some('<'), "gt" => Some('>'), "quot" => Some('"'), "apos" => Some('\''), "nbsp" => Some(' '),
            e if e.starts_with("#x") || e.starts_with("#X") => u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32),
            e if e.starts_with('#') => e[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch { Some(c) if len > 0 => { out.push(c); rest = &tail[len..]; } _ => { out.push('&'); rest = &tail[1..]; } }
    }
    out.push_str(rest);
    out
}

struct Anchor { urls: Vec<String>, title: String, start: usize, end: usize }

/// HTML (or plain text) -> visible text and the <a> tags with their text range
fn scan(src: &str) -> (String, Vec<Anchor>) {
    let src = &src[..floor(src, 512 * 1024)];
    let mut text = String::with_capacity(src.len() / 3);
    let mut anchors: Vec<Anchor> = vec![];
    let mut open: Option<usize> = None;
    let mut i = 0;
    while i < src.len() {
        let rest = &src[i..];
        if rest.starts_with('<') && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!') {
            // tag end, quotes respected
            let (mut q, mut j) = (None::<u8>, 1);
            let b = rest.as_bytes();
            while j < b.len() { match (q, b[j]) { (None, b'"') | (None, b'\'') => q = Some(b[j]), (Some(x), y) if x == y => q = None, (None, b'>') => break, _ => {} } j += 1; }
            let tag = &rest[1..j.min(rest.len())];
            let name: String = tag.chars().take_while(|c| !c.is_whitespace() && *c != '>' && !(*c == '/' && !tag.starts_with('/'))).collect::<String>().to_ascii_lowercase();
            match name.as_str() {
                "a" => {
                    let urls: Vec<String> = ["originalsrc", "href"].iter().filter_map(|k| attr(tag, k)).collect();
                    anchors.push(Anchor { urls, title: attr(tag, "title").unwrap_or_default().to_ascii_lowercase(), start: text.len(), end: text.len() });
                    open = Some(anchors.len() - 1);
                }
                "/a" => { if let Some(k) = open.take() { anchors[k].end = text.len(); } }
                "script" | "style" | "head" => {
                    let close = format!("</{name}");
                    let low = rest.to_ascii_lowercase();
                    let skip = low.find(&close).map(|k| k + close.len()).unwrap_or(rest.len());
                    i += skip;
                    continue;
                }
                "br" | "p" | "/p" | "div" | "/div" | "tr" | "/tr" | "li" | "hr" | "td" | "/td" | "table" | "/table" => text.push('\n'),
                _ => {}
            }
            i += (j + 1).min(rest.len());
            continue;
        }
        let k = rest.as_bytes()[1..].iter().position(|&b| b == b'<').map(|x| x + 1).unwrap_or(rest.len());
        text.push_str(&decode_entities(&rest[..k]));
        i += k;
    }
    if let Some(k) = open { anchors[k].end = text.len(); }
    (text, anchors)
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let low = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(k) = low[from..].find(name) {
        let s = from + k;
        from = s + name.len();
        let before_ok = s == 0 || low.as_bytes()[s - 1].is_ascii_whitespace();
        let after = low[from..].trim_start();
        if !before_ok || !after.starts_with('=') { continue; }
        let vstart = tag.len() - after.len() + 1;
        let v = tag[vstart..].trim_start();
        let val = match v.chars().next() {
            Some(q @ ('"' | '\'')) => v[1..].split(q).next().unwrap_or(""),
            _ => v.split(|c: char| c.is_whitespace() || c == '>').next().unwrap_or(""),
        };
        let val = decode_entities(val.trim());
        if !val.is_empty() { return Some(val); }
    }
    None
}

fn has_label(s: &str) -> bool { LABELS.iter().any(|l| s.contains(l)) }

/// Where the nearest label before `pos` ends, if it is within reach
fn label_distance(text: &str, pos: usize) -> Option<usize> {
    let from = floor(text, pos.saturating_sub(LABEL_REACH));
    let win = &text[from..floor(text, pos)];
    LABELS.iter().filter_map(|l| win.rfind(l).map(|k| win.len() - k)).min()
}

/// The meeting link of an invitation (HTML body or plain location text): meeting hosts only,
/// SafeLinks unwrapped with the original URL preferred, the link right after a "Join" label
/// (or whose own text or tooltip says Join) first; aka.ms only after a "Join" label and only
/// when no meeting host is there. None when nothing qualifies.
pub fn find_join_link(src: &str) -> Option<String> {
    let (text, anchors) = scan(src);
    // ASCII lower case keeps every byte offset of `text`
    let low = text.to_ascii_lowercase();
    // (kind, label class: 0 own text says join, 1 after a label, 2 none; distance; position)
    let mut best: Option<((Kind, u8, usize, usize), String)> = None;
    let mut consider = |url: &str, pos: usize, own_label: bool| {
        let Some((link, kind)) = classify(url) else { return };
        let (class, dist) = if own_label { (0, 0) } else { match label_distance(&low, pos) { Some(d) => (1, d), None => (2, 0) } };
        if kind == Kind::Weak && class == 2 { return; }
        let key = (kind, class, dist, pos);
        if best.as_ref().map(|(k, _)| key < *k).unwrap_or(true) { best = Some((key, link)); }
    };
    for a in &anchors {
        // originalsrc (the real URL behind a SafeLinks href) first, then the href
        let Some(url) = a.urls.iter().find(|u| classify(u).is_some()) else { continue };
        let own = has_label(&a.title) || has_label(&low[a.start..a.end.max(a.start)]);
        consider(url, a.start, own);
    }
    // links written as plain text (locations, text bodies, pasted URLs)
    let mut from = 0;
    while let Some(k) = low[from..].find("https://") {
        let s = from + k;
        let e = text[s..].find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '\\')).map(|x| s + x).unwrap_or(text.len());
        let raw = text[s..e].trim_end_matches(['>', ')', ']', '"', '\'', '.', ',', ';', '!']);
        consider(raw, s, false);
        from = e.max(s + 8);
        if from >= text.len() { break; }
    }
    best.map(|(_, l)| l)
}

/// Link written in the location ("Join the call at: https://...", a Zoom or Meet URL). The
/// location says where the meeting is, so an aka.ms link there counts as labelled.
pub fn from_location(loc: &str) -> Option<(String, Kind)> {
    let l = find_join_link(&format!("Join: {}", loc.replace('<', " ").replace('>', " ")))?;
    let k = classify(&l).map(|x| x.1).unwrap_or(Kind::Weak);
    Some((l, k))
}

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Found {
    /// the link found in the invitation, None when it has none
    pub link: Option<String>,
    /// the event's lastModifiedDateTime when it was read (a change means read it again)
    pub modified: Option<String>,
    /// unix seconds
    pub checked_at: i64,
}
pub type LinkMap = BTreeMap<String, Found>;

fn path() -> std::path::PathBuf { own_dir().join("links.json") }

pub fn load() -> LinkMap {
    std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Saves the map, keeping only events still in the cache (or read in the last 2 days)
pub fn save(m: &mut LinkMap, c: &Cache, now: i64) {
    let ids: std::collections::HashSet<&str> = c.events.iter().map(|e| e.id.as_str()).collect();
    m.retain(|id, f| ids.contains(id.as_str()) || now - f.checked_at < 2 * 86400);
    let dir = own_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = crate::model::write_atomic(&path(), &serde_json::to_vec(m).unwrap_or_default());
}

/// Puts the found link (or the location's) on an event that has none from Outlook: a meeting
/// host from the invitation first, then the location's link, then an aka.ms link from the
/// invitation. Idempotent: a link set by an earlier pass is recomputed, so a link that left
/// the invitation goes away.
pub fn apply_one(e: &mut Event, found: Option<&str>) {
    if e.join_found { e.join_url = None; e.teams_deep_link = None; e.join_found = false; }
    if e.join_url.is_some() { return; }
    let body = found.and_then(|f| classify(f).map(|(_, k)| (f.to_string(), k)));
    let loc = e.location.as_deref().and_then(from_location);
    let link = match (body, loc) {
        (Some((b, Kind::Meeting)), _) => Some(b),
        (_, Some((l, _))) => Some(l),
        (b, None) => b.map(|x| x.0),
    };
    if let Some(l) = link {
        e.teams_deep_link = crate::ics::teams_deep_link(&l);
        e.join_url = Some(l);
        e.join_found = true;
    }
}

/// What Join opens (button, banner, reminder): the event's link checked again with the meeting
/// rules, as the Teams app link when it is a Teams meeting. None when the link does not pass.
pub fn join_target(e: &Event) -> Option<String> {
    let (link, _) = classify(e.join_url.as_deref()?)?;
    Some(crate::ics::teams_deep_link(&link).unwrap_or(link))
}

/// Applied after every sync, before the cache is saved: links survive a sync that replaces
/// the event with Outlook's copy (which has no link)
pub fn apply(c: &mut Cache, m: &LinkMap) {
    for e in &mut c.events { let f = m.get(&e.id).and_then(|f| f.link.clone()); apply_one(e, f.as_deref()); }
}

fn is_workiq(e: &Event) -> bool { !e.id.is_empty() && !e.calendar_id.as_deref().unwrap_or("").starts_with(crate::ics::ID_PREFIX) }
fn no_outlook_link(e: &Event) -> bool { e.join_url.is_none() || e.join_found }
fn location_meeting(e: &Event) -> bool { e.location.as_deref().and_then(from_location).map(|x| x.1 == Kind::Meeting).unwrap_or(false) }

/// Worth one request: a Work IQ event (not all-day, not cancelled) with no link from Outlook
/// nor a meeting link in its location, whose location, title or online flag hints at one
pub fn needs_body(e: &Event) -> bool {
    is_workiq(e) && !e.is_cancelled && !e.is_all_day && no_outlook_link(e) && hinted(e) && !location_meeting(e)
}

/// The location, title or online flag suggests an online meeting
pub fn hinted(e: &Event) -> bool {
    if e.is_online_meeting && e.join_url.is_none() { return true; }
    let t = format!("{} {}", e.location.as_deref().unwrap_or(""), e.title).to_lowercase();
    HINTS.iter().any(|h| t.contains(h))
}

fn stale(f: Option<&Found>, e: &Event, now: i64) -> bool {
    match f {
        None => true,
        Some(f) => (f.modified.is_some() && e.last_modified.is_some() && f.modified != e.last_modified) || now - f.checked_at >= RECHECK_S,
    }
}

/// Events whose invitation is read in the background after a sync: next 48 h (ongoing
/// included), no link from Outlook or the location, a hint of an online meeting, not read
/// since the event last changed (or for 6 h). Soonest first, at most MAX_PER_SYNC.
pub fn due(c: &Cache, m: &LinkMap, now: i64) -> Vec<String> {
    let mut v: Vec<&Event> = c.events.iter().filter(|e| needs_body(e) && e.e > now && e.s < now + HORIZON_S && stale(m.get(&e.id), e, now)).collect();
    v.sort_by_key(|e| e.s);
    let mut ids: Vec<String> = vec![];
    for e in v { if !ids.contains(&e.id) { ids.push(e.id.clone()); } if ids.len() >= MAX_PER_SYNC { break; } }
    ids
}

/// The detail sheet of an event without a link reads its invitation (any Work IQ event)
pub fn sheet_due(e: &Event, m: &LinkMap, now: i64) -> bool {
    is_workiq(e) && !e.is_cancelled && e.join_url.is_none() && stale(m.get(&e.id), e, now)
}

pub fn body_url(id: &str) -> String { format!("/me/events/{id}?$select=body,lastModifiedDateTime") }

/// Reads the invitations of `ids` (BATCH per Work IQ call, 429 Retry-After honoured by fetch_all)
/// and records what each holds. `interrupted` is asked before every call: a sync waiting in
/// the worker's queue stops the lookup there (the rest waits for the next pass). Returns
/// (event id, link) for every invitation read.
pub fn lookup<F: Fetcher + ?Sized>(m: &mut F, ids: &[String], c: &Cache, map: &mut LinkMap, now: i64, interrupted: &mut dyn FnMut() -> bool) -> Vec<(String, Option<String>)> {
    let mut out = vec![];
    let mut stopped = false;
    for chunk in ids.chunks(BATCH) {
        if interrupted() { stopped = true; break; }
        let urls: Vec<String> = chunk.iter().map(|id| body_url(id)).collect();
        let items = match fetch_all(m, &urls) { Ok(x) => x, Err(_) => { log("[links] lookup failed (Work IQ)"); break; } };
        for (id, it) in chunk.iter().zip(items.iter()) {
            if !(200..=299).contains(&it.code) { continue; }
            let Some(d) = &it.data else { continue };
            let body = d.pointer("/body/content").and_then(|x| x.as_str()).unwrap_or("");
            let link = find_join_link(body);
            let modified = d.get("lastModifiedDateTime").and_then(|x| x.as_str()).map(String::from)
                .or_else(|| c.events.iter().find(|e| &e.id == id).and_then(|e| e.last_modified.clone()));
            map.insert(id.clone(), Found { link: link.clone(), modified, checked_at: now });
            out.push((id.clone(), link));
        }
    }
    let found = out.iter().filter(|x| x.1.is_some()).count();
    log(&format!("[links] read {} invitation(s), found a link for {}{}", out.len(), found, if stopped { ", stopped for a sync" } else { "" }));
    out
}

#[cfg(test)]
mod tests;
