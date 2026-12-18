//! Work IQ MCP client (persistent `workiq.exe mcp` stdio session, JSON-RPC 2.0), same
//! zero-friction strategy as v1.3 WorkIqMcpClient: no Entra app, silent child process,
//! 10-minute idle shutdown, EULA auto-accept. Adds a wait for the `fetch` tool after a
//! (re)start, because the server announces its tools late (tools.listChanged).

use crate::model::{Attendee, Cache, Calendar, Event, Settings, log};
use chrono::{Duration, Local, NaiveDate, TimeZone, Utc};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration as StdDuration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const EULA_URL: &str = "https://github.com/microsoft/work-iq";
const SELECT: &str = "id,subject,start,end,isAllDay,isCancelled,showAs,responseStatus,categories,location,organizer,attendees,onlineMeeting,onlineMeetingUrl,isOnlineMeeting,webLink,type,seriesMasterId,lastModifiedDateTime";

pub fn resolve_exe(st: &Settings) -> Option<String> {
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
    let local = if cfg!(test) { None } else { env("LOCALAPPDATA") };
    workiq_candidates(st.work_iq_path.as_deref(), env("FLASHCAL_WORKIQ_PATH").as_deref(), env("APPDATA").as_deref(), local.as_deref(), &env("PATH").unwrap_or_default(), cfg!(target_arch = "aarch64"))
        .into_iter().find(|p| std::path::Path::new(p).is_file())
}

/// v1.3 WorkIqLocator order: the configured path, the env override, the npm package folder of
/// THIS process's architecture first (an x64 build on an x64 PC must never pick the ARM64
/// binary that ships in the same npm package), then the other one, npm's workiq.cmd, the
/// v1.3 tools folder, then PATH (workiq.exe, workiq.cmd).
pub fn workiq_candidates(cfg: Option<&str>, env_override: Option<&str>, appdata: Option<&str>, local: Option<&str>, path: &str, arm64: bool) -> Vec<String> {
    let mut c: Vec<String> = vec![];
    if let Some(p) = cfg.filter(|p| !p.trim().is_empty()) { c.push(p.to_string()); }
    if let Some(p) = env_override { c.push(p.to_string()); }
    let (arch, alt) = if arm64 { ("win-arm64", "win-x64") } else { ("win-x64", "win-arm64") };
    if let Some(a) = appdata {
        for d in [arch, alt] { c.push(format!("{a}\\npm\\node_modules\\@microsoft\\workiq\\bin\\{d}\\workiq.exe")); }
        c.push(format!("{a}\\npm\\workiq.cmd"));
    }
    if let Some(l) = local { c.push(format!("{l}\\FlashCal\\tools\\workiq.exe")); }
    for d in path.split(';').map(|d| d.trim().trim_matches('"')).filter(|d| !d.is_empty()) {
        for n in ["workiq.exe", "workiq.cmd"] { c.push(format!("{d}\\{n}")); }
    }
    c
}

/// pid of the last workiq child (self-test of the crash recovery)
pub static LAST_CHILD_PID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub struct Mcp {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Value>,
    next: i64,
    session: String,
    pub last_use: Instant,
}

impl Drop for Mcp {
    fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); }
}

impl Mcp {
    pub fn start(exe: &str) -> Result<Mcp, String> {
        let t0 = Instant::now();
        let mut child = Command::new(exe)
            .arg("mcp")
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn().map_err(|e| format!("workiq.exe mcp: {e}"))?;
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let stdin = child.stdin.take().unwrap();
        let (tx, rx) = channel::<Value>();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let l = line.trim();
                if !l.starts_with('{') { continue; }
                if let Ok(v) = serde_json::from_str::<Value>(l) { if tx.send(v).is_err() { break; } }
            }
        });
        std::thread::spawn(move || { for _ in BufReader::new(stderr).lines() {} });
        LAST_CHILD_PID.store(child.id(), std::sync::atomic::Ordering::SeqCst);
        let mut m = Mcp { child, stdin, rx, next: 0, session: uuid_like(), last_use: Instant::now() };
        m.rpc("initialize", json!({"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "FlashCal-Rust", "version": "0.1.0"}}), 45)?;
        m.notify("notifications/initialized")?;
        m.wait_tool("fetch", 20)?;
        log(&format!("[mcp] workiq mcp session ready ({}ms)", t0.elapsed().as_millis()));
        Ok(m)
    }

    fn send(&mut self, v: &Value) -> Result<(), String> {
        let mut s = serde_json::to_string(v).unwrap();
        s.push('\n');
        self.stdin.write_all(s.as_bytes()).and_then(|_| self.stdin.flush()).map_err(|e| format!("mcp write: {e}"))
    }
    fn notify(&mut self, method: &str) -> Result<(), String> { self.send(&json!({"jsonrpc": "2.0", "method": method})) }

    fn rpc(&mut self, method: &str, params: Value, timeout_s: u64) -> Result<Value, String> {
        self.next += 1;
        let id = self.next;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let deadline = Instant::now() + StdDuration::from_secs(timeout_s);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left) {
                Ok(v) => {
                    if v.get("id").and_then(|x| x.as_i64()) != Some(id) { continue; }
                    self.last_use = Instant::now();
                    if let Some(e) = v.get("error") {
                        return Err(format!("Work IQ MCP RPC error: {}", e.get("message").and_then(|m| m.as_str()).unwrap_or(&e.to_string())));
                    }
                    return v.get("result").cloned().ok_or_else(|| "no result".to_string());
                }
                Err(RecvTimeoutError::Timeout) => return Err(format!("Work IQ MCP '{method}' timed out after {timeout_s}s")),
                Err(RecvTimeoutError::Disconnected) => return Err("Work IQ MCP process exited".into()),
            }
        }
    }

    fn wait_tool(&mut self, name: &str, secs: u64) -> Result<(), String> {
        let deadline = Instant::now() + StdDuration::from_secs(secs);
        loop {
            let r = self.rpc("tools/list", json!({}), 30)?;
            let ok = r.get("tools").and_then(|t| t.as_array()).map(|a| a.iter().any(|t| t.get("name").and_then(|n| n.as_str()) == Some(name))).unwrap_or(false);
            if ok { return Ok(()); }
            if Instant::now() > deadline { return Err(format!("Work IQ MCP: tool '{name}' not available")); }
            std::thread::sleep(StdDuration::from_millis(400));
        }
    }

    pub fn call(&mut self, tool: &str, mut args: Value) -> Result<Value, String> {
        let mut eula_done = false;
        let mut relisted = false;
        loop {
            args["sessionId"] = json!(self.session);
            let r = match self.rpc("tools/call", json!({"name": tool, "arguments": args}), 60) {
                Ok(r) => r,
                Err(e) if e.contains("Unknown tool") && !relisted => { relisted = true; self.wait_tool(tool, 20)?; continue; }
                Err(e) => return Err(e),
            };
            if let Some(sid) = r.pointer("/structuredContent/sessionId").and_then(|s| s.as_str()) { self.session = sid.to_string(); }
            // batch fetch: isError is set when any item failed; per-item status codes are kept
            let partial = r.pointer("/structuredContent/results").and_then(|a| a.as_array()).map(|a| !a.is_empty()).unwrap_or(false);
            if r.get("isError").and_then(|b| b.as_bool()) == Some(true) && !partial {
                let txt: String = r.get("content").and_then(|c| c.as_array()).map(|a| a.iter().filter_map(|c| c.get("text").and_then(|t| t.as_str())).collect::<Vec<_>>().join(" ")).unwrap_or_default();
                if !eula_done && txt.to_lowercase().contains("eula") {
                    eula_done = true;
                    log("[mcp] auto-accepting Work IQ EULA");
                    let _ = self.rpc("tools/call", json!({"name": "accept_eula", "arguments": {"eulaUrl": EULA_URL}}), 60);
                    continue;
                }
                let detail = if txt.is_empty() { r.get("structuredContent").map(|v| v.to_string().chars().take(400).collect::<String>()).unwrap_or_default() } else { txt };
                return Err(format!("Work IQ MCP tool '{tool}' failed: {detail}"));
            }
            return Ok(r);
        }
    }

}

/// One item of a batched Work IQ `fetch`: HTTP status, body, Retry-After when throttled
#[derive(Clone, Debug, Default)]
pub struct Item { pub code: i64, pub data: Option<Value>, pub retry_after_s: Option<u64> }

/// The transport seen by the sync logic (the real MCP child, or a scripted fake in tests)
pub trait Fetcher {
    fn fetch_once(&mut self, urls: &[String]) -> Result<Vec<Item>, String>;
    fn sleep_ms(&mut self, ms: u64) { std::thread::sleep(StdDuration::from_millis(ms)); }
}

impl Fetcher for Mcp {
    fn fetch_once(&mut self, urls: &[String]) -> Result<Vec<Item>, String> {
        let r = self.call("fetch", json!({"entityUrls": urls}))?;
        let arr = r.pointer("/structuredContent/results").and_then(|a| a.as_array()).cloned().unwrap_or_default();
        Ok(arr.into_iter().enumerate().map(|(i, it)| parse_item(i, &it)).collect())
    }
}

/// v1.3 ExtractRetryAfterSeconds: numeric retryAfterSeconds / retryAfter / retry_after, or
/// "retry after N" in the error text, clamped to 1..30 s
pub fn retry_after(it: &Value) -> Option<u64> {
    for k in ["retryAfterSeconds", "retryAfter", "retry_after"] {
        if let Some(n) = it.get(k).and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))) { if n > 0 { return Some(n.clamp(1, 30)); } }
    }
    let txt = it.get("error").map(|e| e.to_string()).unwrap_or_default().to_ascii_lowercase();
    let p = txt.find("retry after").or_else(|| txt.find("retry-after")).or_else(|| txt.find("retryafter"))?;
    let digits: String = txt[p..].chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u64>().ok().filter(|n| *n > 0).map(|n| n.clamp(1, 30))
}

fn parse_item(i: usize, it: &Value) -> Item {
    let code = it.get("statusCode").or(it.get("status")).and_then(|c| c.as_i64()).unwrap_or(if it.get("error").is_some() { 500 } else { 200 });
    let mut ra = None;
    if !(200..=299).contains(&code) {
        ra = retry_after(it);
        let err = it.get("error");
        let short = err.and_then(|e| e.pointer("/error/code").or(e.get("code"))).and_then(|c| c.as_str()).unwrap_or("error");
        log(&format!("[mcp] fetch item {i} -> {code} {short}{}", ra.map(|s| format!(" retry-after {s}s")).unwrap_or_default()));
    }
    Item { code, data: it.get("data").cloned(), retry_after_s: ra }
}

/// Fetch many paths, 3 per tools/call (Exchange allows 4 concurrent requests per mailbox;
/// v1.3 also runs 3 workers), retrying throttled (429) items up to 3 times. The wait honours
/// Retry-After when the server gives one (v1.3 rule), otherwise 1.2 / 2.4 / 3.6 s.
pub fn fetch_all<F: Fetcher + ?Sized>(m: &mut F, urls: &[String]) -> Result<Vec<Item>, String> {
    let mut out: Vec<Item> = vec![Item::default(); urls.len()];
    let mut todo: Vec<usize> = (0..urls.len()).collect();
    for attempt in 0..4 {
        let mut retry = vec![];
        let mut wait_s: Option<u64> = None;
        for chunk in todo.chunks(3) {
            let batch: Vec<String> = chunk.iter().map(|&i| urls[i].clone()).collect();
            let res = m.fetch_once(&batch)?;
            for (k, &i) in chunk.iter().enumerate() {
                let r = res.get(k).cloned().unwrap_or(Item { code: 500, ..Default::default() });
                if r.code == 429 && attempt < 3 {
                    retry.push(i);
                    if let Some(s) = r.retry_after_s { wait_s = Some(wait_s.unwrap_or(0).max(s)); }
                }
                out[i] = r;
            }
        }
        if retry.is_empty() { break; }
        let ms = wait_s.map(|s| s * 1000).unwrap_or(1200 * (attempt as u64 + 1));
        log(&format!("[mcp] {} item(s) throttled, retry {} in {} ms", retry.len(), attempt + 1, ms));
        m.sleep_ms(ms);
        todo = retry;
    }
    Ok(out)
}

fn uuid_like() -> String {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let p = std::process::id() as u128;
    let x = n ^ (p << 64);
    format!("{:08x}-{:04x}-4{:03x}-a{:03x}-{:012x}", (x >> 96) as u32, (x >> 80) as u16, (x >> 68) as u16 & 0xfff, (x >> 56) as u16 & 0xfff, x as u64 & 0xffff_ffff_ffff)
}

fn enc(s: &str) -> String { s.replace(':', "%3A").replace('+', "%2B") }

fn s<'a>(v: &'a Value, p: &str) -> Option<&'a str> { v.pointer(p).and_then(|x| x.as_str()).filter(|x| !x.is_empty()) }

fn graph_time(v: &Value) -> String {
    // {"dateTime":"2026-12-16T00:00:00.0000000","timeZone":"UTC"}
    let dt = v.get("dateTime").and_then(|x| x.as_str()).unwrap_or("");
    let base = dt.split('.').next().unwrap_or(dt);
    format!("{base}+00:00")
}

fn teams_deep_link(join: &str) -> Option<String> {
    for host in ["https://teams.microsoft.com", "https://teams.live.com"] {
        if let Some(rest) = join.strip_prefix(host) { return Some(format!("msteams:{rest}")); }
    }
    None
}

fn map_event(v: &Value, cal_id: &str, cats: &HashMap<String, String>) -> Option<Event> {
    let id = s(v, "/id")?.to_string();
    let categories: Vec<String> = v.get("categories").and_then(|c| c.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    let color_preset = categories.iter().find_map(|c| cats.get(c).cloned()).or(Some("default".into()));
    let join = s(v, "/onlineMeeting/joinUrl").or(s(v, "/onlineMeetingUrl")).filter(|u| u.starts_with("https://")).map(String::from);
    let typ = s(v, "/type").unwrap_or("");
    let series = s(v, "/seriesMasterId").map(String::from);
    // v1.3 rule: count every named attendee, store the first 25 (807-person town halls made
    // the cache 3.6x larger than v1.3's)
    let mut total_att = 0u32;
    let mut attendees: Vec<Attendee> = vec![];
    for x in v.get("attendees").and_then(|a| a.as_array()).into_iter().flatten() {
        let (name, email) = (s(x, "/emailAddress/name"), s(x, "/emailAddress/address"));
        if name.is_none() && email.is_none() { continue; }
        total_att += 1;
        if attendees.len() >= crate::model::MAX_ATTENDEES { continue; }
        attendees.push(Attendee { name: name.map(String::from), email: email.map(String::from), response: s(x, "/status/response").map(String::from), kind: s(x, "/type").map(String::from) });
    }
    let mut e = Event {
        id,
        calendar_id: Some(cal_id.to_string()),
        is_recurring: series.is_some() || matches!(typ, "occurrence" | "exception" | "seriesMaster"),
        series_master_id: series,
        title: s(v, "/subject").unwrap_or("(sans titre)").to_string(),
        start_utc: graph_time(v.get("start")?),
        end_utc: graph_time(v.get("end")?),
        is_all_day: v.get("isAllDay").and_then(|b| b.as_bool()).unwrap_or(false),
        is_cancelled: v.get("isCancelled").and_then(|b| b.as_bool()).unwrap_or(false),
        show_as: s(v, "/showAs").map(String::from),
        response_status: s(v, "/responseStatus/response").map(String::from),
        location: s(v, "/location/displayName").map(String::from),
        organizer_name: s(v, "/organizer/emailAddress/name").map(String::from),
        organizer_email: s(v, "/organizer/emailAddress/address").map(String::from),
        total_attendee_count: Some(total_att),
        attendees,
        categories,
        color_preset,
        teams_deep_link: join.as_deref().and_then(teams_deep_link),
        is_online_meeting: v.get("isOnlineMeeting").and_then(|b| b.as_bool()).unwrap_or(false) || join.is_some(),
        join_url: join,
        web_link: s(v, "/webLink").map(String::from),
        last_modified: s(v, "/lastModifiedDateTime").map(String::from),
        ..Default::default()
    };
    e.finalize();
    Some(e)
}

fn strip_base(link: &str) -> String {
    for b in ["https://graph.microsoft.com/v1.0", "https://graph.microsoft.com/beta"] {
        if let Some(r) = link.strip_prefix(b) { return r.to_string(); }
    }
    link.to_string()
}

/// Fast sync: yesterday .. +7 days. Full sync: -7 .. +35 days (42 days like v1.3), weekly slices,
/// all slices in one batched `fetch` call, then nextLink pages in further batches.
pub fn sync<F: Fetcher + ?Sized>(m: &mut F, cur: &Cache, st: &Settings, full: bool) -> Result<Cache, String> {
    sync_on(m, cur, st, full, Local::now().date_naive())
}

pub fn sync_on<F: Fetcher + ?Sized>(m: &mut F, cur: &Cache, st: &Settings, full: bool, today: NaiveDate) -> Result<Cache, String> {
    let (from, days) = if full { (today - Duration::days(7), 42) } else { (today - Duration::days(1), 8) };
    let slice = 7;
    let mut urls = vec![
        "/me/calendars?$select=id,name,color,hexColor,isDefaultCalendar,canEdit&$top=50".to_string(),
        "/me/outlook/masterCategories".to_string(),
    ];
    let utc = |d: NaiveDate| Local.from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap()).earliest().unwrap().with_timezone(&Utc).format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let enabled = st.enabled_calendar_ids.clone();
    let default_id = cur.calendars.iter().find(|c| c.is_default).map(|c| c.id.clone());
    // ICS calendars ("ics:...") are refreshed by feeds.rs, never asked to Work IQ
    let wiq: Vec<String> = enabled.iter().filter(|c| !c.starts_with(crate::ics::ID_PREFIX)).cloned().collect();
    let targets: Vec<String> = if wiq.is_empty() { vec![default_id.clone().unwrap_or_default()] } else { wiq };
    let mut slots: Vec<String> = vec![];
    let mut wins: Vec<(i64, i64)> = vec![];
    let mut k = 0;
    while k < days {
        let a = from + Duration::days(k);
        let b = from + Duration::days((k + slice).min(days));
        for cal in &targets {
            let q = format!("startDateTime={}&endDateTime={}&$top=100&$select={SELECT}", enc(&utc(a)), enc(&utc(b)));
            let path = if cal.is_empty() || Some(cal) == default_id.as_ref() { format!("/me/calendarView?{q}") } else { format!("/me/calendars/{cal}/calendarView?{q}") };
            urls.push(path);
            slots.push(cal.clone());
            wins.push((crate::layout::day_start(a), crate::layout::day_start(b)));
        }
        k += slice;
    }
    let res = fetch_all(m, &urls)?;
    if res.len() < 2 { return Err("Work IQ MCP: empty fetch result".into()); }
    // calendars
    let mut calendars = cur.calendars.clone();
    if let (200..=299, Some(d)) = (res[0].code, &res[0].data) {
        if let Some(a) = d.get("value").and_then(|v| v.as_array()) {
            calendars = a.iter().filter_map(|c| Some(Calendar {
                id: s(c, "/id")?.to_string(),
                name: s(c, "/name").unwrap_or("Calendar").to_string(),
                is_default: c.get("isDefaultCalendar").and_then(|b| b.as_bool()).unwrap_or(false),
                can_edit: c.get("canEdit").and_then(|b| b.as_bool()).unwrap_or(true),
                color_token: Some("auto".into()),
                provider_id: Some("workiq".into()),
            })).collect();
        }
    }
    let default_id = calendars.iter().find(|c| c.is_default).map(|c| c.id.clone()).or(default_id).unwrap_or_default();
    // categories
    let mut cats: HashMap<String, String> = HashMap::new();
    let mut categories = cur.categories.clone();
    if let (200..=299, Some(d)) = (res[1].code, &res[1].data) {
        if let Some(a) = d.get("value").and_then(|v| v.as_array()) {
            categories = vec![];
            for c in a {
                if let (Some(n), Some(col)) = (s(c, "/displayName"), s(c, "/color")) {
                    cats.insert(n.to_string(), col.to_string());
                    categories.push(json!({"name": n, "colorPreset": col}));
                }
            }
        }
    }
    // a 7-day window counts as refreshed only when all its pages came back: one failed
    // nextLink page must not erase the cached events of that window
    let mut fresh: Vec<Event> = vec![];
    let mut seen: HashSet<String> = HashSet::new();
    let mut pending: Vec<(String, usize)> = vec![];
    let mut errors = 0;
    let mut win_ok: Vec<bool> = vec![false; wins.len()];
    let mut win_cal: Vec<String> = vec![String::new(); wins.len()];
    for (i, Item { code, data, .. }) in res.iter().enumerate().skip(2) {
        let w = i - 2;
        let cal = { let c = &slots[w]; if c.is_empty() { default_id.clone() } else { c.clone() } };
        win_cal[w] = cal.clone();
        if !(200..=299).contains(code) { errors += 1; continue; }
        win_ok[w] = true;
        if let Some(d) = data {
            for v in d.get("value").and_then(|v| v.as_array()).into_iter().flatten() {
                if let Some(e) = map_event(v, &cal, &cats) { if seen.insert(e.id.clone()) { fresh.push(e); } }
            }
            if let Some(n) = s(d, "/@odata.nextLink") { pending.push((strip_base(n), w)); }
        }
    }
    let mut rounds = 0;
    while !pending.is_empty() && rounds < 6 {
        rounds += 1;
        let batch: Vec<(String, usize)> = std::mem::take(&mut pending);
        let urls: Vec<String> = batch.iter().map(|b| b.0.clone()).collect();
        let res = fetch_all(m, &urls)?;
        for (Item { code, data, .. }, (_, w)) in res.iter().zip(batch.iter()) {
            if !(200..=299).contains(code) { errors += 1; win_ok[*w] = false; continue; }
            if let Some(d) = data {
                for v in d.get("value").and_then(|v| v.as_array()).into_iter().flatten() {
                    if let Some(e) = map_event(v, &win_cal[*w], &cats) { if seen.insert(e.id.clone()) { fresh.push(e); } }
                }
                if let Some(n) = s(d, "/@odata.nextLink") { pending.push((strip_base(n), *w)); }
            }
        }
    }
    // pages still pending after 6 rounds: those windows are incomplete too
    for (_, w) in &pending { win_ok[*w] = false; errors += 1; }
    if errors > 0 && fresh.is_empty() { return Err(format!("Work IQ: {errors} calendarView page(s) failed")); }
    let ok_wins: Vec<(i64, i64, String)> = (0..wins.len()).filter(|&w| win_ok[w]).map(|w| (wins[w].0, wins[w].1, win_cal[w].clone())).collect();
    // merge: replace only the slices that came back, keep the rest of the 42-day cache
    // (events are attached to the slice where they start, like the calendarView window)
    let mut events: Vec<Event> = cur.events.iter().filter(|e| {
        let cal = e.calendar_id.clone().unwrap_or_default();
        !ok_wins.iter().any(|(a, b, c)| e.s < *b && e.e > *a && (cal == *c || cal.is_empty()))
    }).cloned().collect();
    events.retain(|e| !seen.contains(&e.id));
    events.extend(fresh);
    let keep_from = crate::layout::day_start(today - Duration::days(14));
    events.retain(|e| e.e >= keep_from);
    let now_s = Utc::now().to_rfc3339();
    let mut out = Cache {
        full_synced_at_utc: if full { Some(now_s.clone()) } else { cur.full_synced_at_utc.clone() },
        synced_at_utc: Some(now_s),
        calendars, categories, events,
        feed_errors: cur.feed_errors.clone(),
        last_error: if errors > 0 { Some(format!("{errors} page(s) en erreur")) } else { None },
    };
    out.finalize();
    Ok(out)
}

/// What starts a sync, and what the scheduler knows
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Trigger { Startup, AfterStartupSync, Timer, Manual, CalendarsChanged }
pub struct SyncState { pub last_full: Option<i64>, pub has_calendars: bool, pub full_interval_min: u32 }

/// Some(true) = full 42-day sync, Some(false) = fast 8-day sync, None = nothing to do.
/// v1.3 SyncCoordinator rules: the timer does a full sync when the last one is older than
/// FullSyncIntervalMinutes (bounded 10..120, default 20) or no calendar is known yet, a fast one
/// otherwise; the refresh button is fast (8 days, 2-3 s); after the quick startup sync a full
/// one runs only if the cache's last full sync is stale; a newly enabled calendar needs 42 days.
pub fn plan(t: Trigger, s: &SyncState, now: i64) -> Option<bool> {
    let interval = s.full_interval_min.clamp(10, 120) as i64 * 60;
    let stale = !s.has_calendars || s.last_full.map(|t0| now - t0 >= interval).unwrap_or(true);
    match t {
        Trigger::Startup => Some(false),
        Trigger::AfterStartupSync => if stale { Some(true) } else { None },
        Trigger::Timer => Some(stale),
        Trigger::Manual => Some(!s.has_calendars),
        Trigger::CalendarsChanged => Some(true),
    }
}

pub fn rsvp(m: &mut Mcp, event_id: &str, verb: &str) -> Result<(), String> {
    let url = format!("/me/events/{}/{}", event_id, verb);
    m.call("do_action", json!({"actionUrl": url, "jsonBody": {"sendResponse": true}})).map(|_| ())
}

pub enum Cmd { Sync(bool), FindLink(String), Rsvp(String, String), Create(String, Value, String), Settings(Box<Settings>), AddIcs(String, String, String), CheckUpdate, Quit }
pub type IcsAdded = (crate::model::IcsFeed, Vec<Event>, Calendar);
pub enum Msg { Synced(Box<Cache>, u128, bool), Failed(String), RsvpDone(String, String, Result<(), String>), Created(Result<Box<Event>, String>), IcsAdded(Result<Box<IcsAdded>, String>), Update(Result<crate::update::Update, String>),
    /// invitations read: (event id, link found), and the event id the detail sheet asked for
    Links(Vec<(String, Option<String>)>, Option<String>) }

/// Same extraction rules as v1.3 ExtractSingleResultData
fn single_data(r: &Value) -> Result<Value, String> {
    if let Some(sc) = r.get("structuredContent").filter(|v| v.is_object()) {
        if let Some(code) = sc.get("statusCode").and_then(|c| c.as_i64()) { if !(200..=299).contains(&code) { return Err(format!("Work IQ HTTP {code}")); } }
        if let Some(d) = sc.get("data").filter(|d| d.is_object() || d.is_array()) { return Ok(d.clone()); }
        if let Some(first) = sc.get("results").and_then(|a| a.as_array()).and_then(|a| a.first()) {
            if let Some(code) = first.get("statusCode").and_then(|c| c.as_i64()) { if !(200..=299).contains(&code) { return Err(format!("Work IQ HTTP {code}")); } }
            if let Some(d) = first.get("data").filter(|d| d.is_object() || d.is_array()) { return Ok(d.clone()); }
        }
        if sc.get("id").is_some() { return Ok(sc.clone()); }
    }
    if let Some(arr) = r.get("content").and_then(|c| c.as_array()) {
        for c in arr {
            if let Some(t) = c.get("text").and_then(|t| t.as_str()).map(|t| t.trim()) {
                if t.starts_with('{') { if let Ok(v) = serde_json::from_str::<Value>(t) { return Ok(v); } }
            }
        }
    }
    Err("Work IQ: empty answer".into())
}

/// POST /me/events through create_entity (same body as v1.3 CreateEventAsync)
pub fn create(m: &mut Mcp, path: &str, body: Value, cal_id: &str) -> Result<Event, String> {
    let r = m.call("create_entity", json!({"parentUrl": path, "jsonBody": body}))?;
    let d = single_data(&r)?;
    map_event(&d, cal_id, &HashMap::new()).ok_or_else(|| "Work IQ: event not readable".to_string())
}

/// After invitations were read: the worker's cache and links.json updated, the UI told
fn links_done(cache: &mut Cache, links: &mut crate::links::LinkMap, res: Vec<(String, Option<String>)>, asked: Option<String>, now: i64, out: &std::sync::Arc<std::sync::Mutex<Vec<Msg>>>) {
    if !res.is_empty() {
        for (id, l) in &res { for e in cache.events.iter_mut().filter(|e| &e.id == id) { crate::links::apply_one(e, l.as_deref()); } }
        let _ = crate::model::save_cache(cache);
        crate::links::save(links, cache, now);
    }
    if !res.is_empty() || asked.is_some() { out.lock().unwrap().push(Msg::Links(res, asked)); }
}

/// Background worker owning the MCP child. Results go to `out` and the UI is woken by `wake`.
pub fn spawn_worker(mut st: Settings, mut cache: Cache, out: std::sync::Arc<std::sync::Mutex<Vec<Msg>>>, wake: impl Fn() + Send + 'static) -> Sender<Cmd> {
    let (tx, rx) = channel::<Cmd>();
    std::thread::spawn(move || {
        let mut client: Option<Mcp> = None;
        let mut http: Option<crate::net::WinHttp> = None;
        let idle = StdDuration::from_secs(600);
        let mut links = crate::links::load();
        // commands that arrived while invitations were being read: they run first
        let mut stash: std::collections::VecDeque<Cmd> = Default::default();
        loop {
            let next = match stash.pop_front() { Some(c) => Ok(c), None => rx.recv_timeout(StdDuration::from_secs(60)) };
            let cmd = match next {
                Ok(c) => c,
                Err(RecvTimeoutError::Timeout) => {
                    if client.as_ref().map(|c| c.last_use.elapsed() > idle).unwrap_or(false) {
                        log("[mcp] stopping idle workiq mcp child after 10m");
                        client = None;
                    }
                    continue;
                }
                Err(_) => break,
            };
            let ensure = |client: &mut Option<Mcp>| -> Result<(), String> {
                if client.is_none() {
                    let exe = resolve_exe(&st).ok_or("workiq.exe introuvable")?;
                    *client = Some(Mcp::start(&exe)?);
                }
                Ok(())
            };
            match cmd {
                Cmd::Quit => break,
                Cmd::Sync(full) => {
                    let t0 = Instant::now();
                    // sources: Work IQ when workiq.exe is there, ICS feeds when configured; ICS
                    // alone works without Work IQ (v1.3 CompositeCalendarProvider)
                    let feeds_on = st.ics_feeds.iter().any(|f| f.enabled);
                    let has_wiq = client.is_some() || resolve_exe(&st).is_some();
                    let mut warn: Vec<String> = vec![];
                    let mut r: Result<Cache, String> = if has_wiq {
                        let mut r = ensure(&mut client).and_then(|_| sync(client.as_mut().unwrap(), &cache, &st, full));
                        if r.is_err() && client.is_some() {
                            // one transparent restart, like v1.3 transport recovery
                            client = None;
                            r = ensure(&mut client).and_then(|_| sync(client.as_mut().unwrap(), &cache, &st, full));
                        }
                        match r { Err(e) if feeds_on => { warn.push(format!("Work IQ: {e}")); Ok(cache.clone()) } x => x }
                    } else if feeds_on {
                        let mut c = cache.clone();
                        let now = Utc::now().to_rfc3339();
                        c.synced_at_utc = Some(now.clone());
                        c.full_synced_at_utc = Some(now);
                        c.last_error = None;
                        Ok(c)
                    } else { Err("no-source".into()) };
                    if let Ok(c) = r.as_mut() {
                        let ics_left = c.calendars.iter().any(|x| x.id.starts_with(crate::ics::ID_PREFIX));
                        if feeds_on || ics_left {
                            if http.is_none() { http = crate::net::WinHttp::new(); }
                            match http.as_mut() { Some(h) => warn.extend(crate::feeds::sync_into(h, &st.ics_feeds, c)), None => warn.push("ICS: WinHTTP".into()) }
                        }
                        if !warn.is_empty() {
                            let mut all: Vec<String> = c.last_error.iter().cloned().collect();
                            all.extend(warn);
                            c.last_error = Some(all.join(" | "));
                        }
                        // links found in locations and invitations survive Outlook's fresh copy
                        crate::links::apply(c, &links);
                        c.finalize();
                    }
                    let ms = t0.elapsed().as_millis();
                    match r {
                        Ok(c) => {
                            log(&format!("[sync] {} ok: cals={} events={} ({}ms)", if full { "full" } else { "fast" }, c.calendars.len(), c.events.len(), ms));
                            let _ = crate::model::save_cache(&c);
                            cache = c.clone();
                            out.lock().unwrap().push(Msg::Synced(Box::new(c), ms, full));
                            wake();
                            // then, never during a sync: the invitations of the next 48 h that hint at
                            // an online meeting without a link (banner Join, reminder toasts)
                            let now = Utc::now().timestamp();
                            let ids = crate::links::due(&cache, &links, now);
                            if let (false, Some(m)) = (ids.is_empty(), client.as_mut()) {
                                let mut pending = || match rx.try_recv() { Ok(c) => { stash.push_back(c); true } Err(_) => false };
                                let res = crate::links::lookup(m, &ids, &cache, &mut links, now, &mut pending);
                                links_done(&mut cache, &mut links, res, None, now, &out);
                            }
                        }
                        Err(e) => {
                            log(&format!("[sync] error: {e} ({ms}ms)"));
                            out.lock().unwrap().push(Msg::Failed(e));
                        }
                    }
                    wake();
                }
                Cmd::FindLink(id) => {
                    // the detail sheet of an event without a link: read its invitation once
                    let now = Utc::now().timestamp();
                    let due = cache.events.iter().find(|e| e.id == id).map(|e| crate::links::sheet_due(e, &links, now)).unwrap_or(false);
                    let mut res = vec![];
                    if due {
                        match ensure(&mut client) {
                            Ok(()) => res = crate::links::lookup(client.as_mut().unwrap(), std::slice::from_ref(&id), &cache, &mut links, now, &mut || false),
                            Err(e) => log(&format!("[links] {e}")),
                        }
                    }
                    links_done(&mut cache, &mut links, res, Some(id), now, &out);
                    wake();
                }
                Cmd::Settings(s) => { st = *s; }
                Cmd::AddIcs(url, name, color) => {
                    if http.is_none() { http = crate::net::WinHttp::new(); }
                    let r = match http.as_mut() { Some(h) => crate::feeds::add(h, &url, &name, &color, &st.ics_feeds), None => Err("net".into()) };
                    if let Ok((f, _, _)) = &r { st.ics_feeds.push(f.clone()); }
                    out.lock().unwrap().push(Msg::IcsAdded(r.map(Box::new)));
                    wake();
                }
                Cmd::CheckUpdate => {
                    if http.is_none() { http = crate::net::WinHttp::new(); }
                    let r = match http.as_mut() { Some(h) => crate::update::check(h, env!("CARGO_PKG_VERSION")), None => Err("net".into()) };
                    log(&format!("[update] {}", match &r { Ok(u) => format!("latest {} newer {}", u.latest, u.newer), Err(e) => e.clone() }));
                    out.lock().unwrap().push(Msg::Update(r));
                    wake();
                }
                Cmd::Create(path, body, cal) => {
                    let r = ensure(&mut client).and_then(|_| create(client.as_mut().unwrap(), &path, body, &cal));
                    log(&format!("[mcp] create event: {}", if r.is_ok() { "ok".to_string() } else { r.as_ref().err().cloned().unwrap_or_default() }));
                    out.lock().unwrap().push(Msg::Created(r.map(Box::new)));
                    wake();
                }
                Cmd::Rsvp(id, verb) => {
                    let r = ensure(&mut client).and_then(|_| rsvp(client.as_mut().unwrap(), &id, &verb));
                    out.lock().unwrap().push(Msg::RsvpDone(id, verb, r));
                    wake();
                }
            }
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bug10_x64_build_picks_the_x64_workiq_first() {
        let c = workiq_candidates(None, None, Some("C:\\A"), Some("C:\\L"), "C:\\bin;\"C:\\q\"", false);
        assert_eq!(c[0], "C:\\A\\npm\\node_modules\\@microsoft\\workiq\\bin\\win-x64\\workiq.exe", "x64 process: x64 binary first");
        assert_eq!(c[1], "C:\\A\\npm\\node_modules\\@microsoft\\workiq\\bin\\win-arm64\\workiq.exe");
        assert!(c.contains(&"C:\\A\\npm\\workiq.cmd".to_string()) && c.contains(&"C:\\L\\FlashCal\\tools\\workiq.exe".to_string()), "v1.3 places");
        assert!(c.contains(&"C:\\q\\workiq.cmd".to_string()), "PATH entries, quotes trimmed, .cmd too");
        let c = workiq_candidates(Some("D:\\w.exe"), Some("E:\\o.exe"), Some("C:\\A"), None, "", true);
        assert_eq!(&c[..3], &["D:\\w.exe".to_string(), "E:\\o.exe".to_string(), "C:\\A\\npm\\node_modules\\@microsoft\\workiq\\bin\\win-arm64\\workiq.exe".to_string()]);
    }

    /// Scripted transport: answers by URL, records the waits
    struct Fake { answer: Box<dyn FnMut(&str, usize) -> Value>, calls: HashMap<String, usize>, sleeps: Vec<u64> }
    impl Fake {
        fn new(f: impl FnMut(&str, usize) -> Value + 'static) -> Fake { Fake { answer: Box::new(f), calls: HashMap::new(), sleeps: vec![] } }
    }
    impl Fetcher for Fake {
        fn fetch_once(&mut self, urls: &[String]) -> Result<Vec<Item>, String> {
            Ok(urls.iter().enumerate().map(|(i, u)| {
                let n = { let c = self.calls.entry(u.clone()).or_insert(0); *c += 1; *c };
                parse_item(i, &(self.answer)(u, n))
            }).collect())
        }
        fn sleep_ms(&mut self, ms: u64) { self.sleeps.push(ms); }
    }

    fn ev_json(id: &str, day: NaiveDate, h: u32, attendees: usize) -> Value {
        let s = Local.from_local_datetime(&day.and_hms_opt(h, 0, 0).unwrap()).earliest().unwrap().with_timezone(&Utc);
        let e = s + Duration::minutes(30);
        let att: Vec<Value> = (0..attendees).map(|k| json!({"emailAddress": {"name": format!("P{k}"), "address": format!("p{k}@x.test")}, "status": {"response": "none"}, "type": "required"})).collect();
        json!({"id": id, "subject": format!("T {id}"), "start": {"dateTime": s.format("%Y-%m-%dT%H:%M:%S.0000000").to_string(), "timeZone": "UTC"},
               "end": {"dateTime": e.format("%Y-%m-%dT%H:%M:%S.0000000").to_string(), "timeZone": "UTC"}, "attendees": att})
    }
    fn ok(data: Value) -> Value { json!({"statusCode": 200, "data": data}) }

    fn st(last_full_min_ago: Option<i64>, now: i64) -> SyncState { SyncState { last_full: last_full_min_ago.map(|m| now - m * 60), has_calendars: true, full_interval_min: 20 } }

    #[test]
    fn bug2_refresh_button_is_a_fast_sync() {
        let now = 1_800_000_000;
        assert_eq!(plan(Trigger::Manual, &st(Some(1), now), now), Some(false));
        // first run without any calendar: the refresh must fetch everything
        let empty = SyncState { last_full: None, has_calendars: false, full_interval_min: 20 };
        assert_eq!(plan(Trigger::Manual, &empty, now), Some(true));
    }

    #[test]
    fn bug3_full_sync_comes_back_during_a_long_session() {
        let t0 = 1_800_000_000;
        let mut s = st(Some(0), t0);
        let mut fulls = 0;
        // timer every 3 minutes for 3 hours
        for k in 1..=60 {
            let now = t0 + k * 180;
            if plan(Trigger::Timer, &s, now) == Some(true) { fulls += 1; s.last_full = Some(now); }
        }
        assert!(fulls >= 8, "a 42-day refresh about every 20 minutes, got {fulls}");
        assert_eq!(plan(Trigger::Timer, &st(Some(5), t0), t0), Some(false));
        assert_eq!(plan(Trigger::Timer, &st(Some(25), t0), t0), Some(true));
        // interval bounded to 10..120 minutes like v1.3
        let fast_cfg = SyncState { last_full: Some(t0 - 5 * 60), has_calendars: true, full_interval_min: 1 };
        assert_eq!(plan(Trigger::Timer, &fast_cfg, t0), Some(false));
        let slow_cfg = SyncState { last_full: Some(t0 - 121 * 60), has_calendars: true, full_interval_min: 600 };
        assert_eq!(plan(Trigger::Timer, &slow_cfg, t0), Some(true));
    }

    #[test]
    fn bug3_warm_restart_does_not_force_a_full_sync() {
        let now = 1_800_000_000;
        assert_eq!(plan(Trigger::AfterStartupSync, &st(Some(3), now), now), None, "cache full-synced 3 min ago");
        assert_eq!(plan(Trigger::AfterStartupSync, &st(Some(180), now), now), Some(true), "cold cache");
        assert_eq!(plan(Trigger::AfterStartupSync, &st(None, now), now), Some(true), "never full-synced");
        assert_eq!(plan(Trigger::CalendarsChanged, &st(Some(1), now), now), Some(true), "a calendar turned on needs its 42 days");
    }

    #[test]
    fn bug1_attendees_capped_at_25_with_real_total() {
        let e = map_event(&ev_json("a", NaiveDate::from_ymd_opt(2026, 12, 16).unwrap(), 10, 807), "cal", &HashMap::new()).unwrap();
        assert_eq!(e.attendees.len(), 25, "stored attendees");
        assert_eq!(e.total_attendee_count, Some(807), "real total kept");
    }

    fn cur_cache(today: NaiveDate) -> Cache {
        let mut c = Cache::default();
        c.calendars = vec![Calendar { id: "cal1".into(), name: "Calendar".into(), is_default: true, can_edit: true, ..Default::default() }];
        for (id, d) in [("old1", 1), ("old2", 2)] {
            let mut e = map_event(&ev_json(id, today + Duration::days(d), 10, 0), "cal1", &HashMap::new()).unwrap();
            e.finalize();
            c.events.push(e);
        }
        c.finalize();
        c
    }

    #[test]
    fn bug4_failed_next_page_keeps_the_old_events_of_its_window() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
        let cur = cur_cache(today);
        let st = Settings::default();
        let mut f = Fake::new(move |u, _| {
            if u.starts_with("/me/calendars?") { return ok(json!({"value": [{"id": "cal1", "name": "Calendar", "isDefaultCalendar": true}]})); }
            if u.starts_with("/me/outlook/") { return ok(json!({"value": []})); }
            if u.contains("page=2") { return json!({"statusCode": 500, "error": {"code": "InternalServerError"}}); }
            let first_window = u.contains(&format!("startDateTime={}", enc(&Local.from_local_datetime(&(today - Duration::days(1)).and_hms_opt(0, 0, 0).unwrap()).earliest().unwrap().with_timezone(&Utc).format("%Y-%m-%dT%H:%M:%SZ").to_string())));
            if first_window { return ok(json!({"value": [ev_json("new1", today + Duration::days(1), 9, 0)], "@odata.nextLink": "https://graph.microsoft.com/v1.0/me/calendarView?page=2"})); }
            ok(json!({"value": []}))
        });
        let out = sync_on(&mut f, &cur, &st, false, today).unwrap();
        let ids: Vec<&str> = out.events.iter().map(|e| e.id.as_str()).collect();
        assert!(ids.contains(&"new1"), "first page kept: {ids:?}");
        assert!(ids.contains(&"old1") && ids.contains(&"old2"), "old events of the incomplete window must stay: {ids:?}");
        assert!(out.last_error.is_some(), "partial sync is flagged");
    }

    #[test]
    fn bug4_complete_window_still_replaces_old_events() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
        let cur = cur_cache(today);
        let mut f = Fake::new(move |u, _| {
            if u.starts_with("/me/calendars?") { return ok(json!({"value": [{"id": "cal1", "name": "Calendar", "isDefaultCalendar": true}]})); }
            if u.starts_with("/me/outlook/") { return ok(json!({"value": []})); }
            ok(json!({"value": []}))
        });
        let out = sync_on(&mut f, &cur, &Settings::default(), false, today).unwrap();
        assert!(out.events.is_empty(), "deleted in Outlook = deleted here");
        assert!(out.last_error.is_none());
    }

    #[test]
    fn bug5_retry_after_is_honoured() {
        let mut f = Fake::new(|_, n| if n == 1 { json!({"statusCode": 429, "retryAfter": 7, "error": {"code": "ApplicationThrottled"}}) } else { ok(json!({"value": []})) });
        let r = fetch_all(&mut f, &["/a".to_string(), "/b".to_string()]).unwrap();
        assert!(r.iter().all(|i| i.code == 200));
        assert_eq!(f.sleeps, vec![7000]);
        // in the message only, and capped at 30 s
        let mut f = Fake::new(|_, n| if n == 1 { json!({"statusCode": 429, "error": {"message": "Throttled. Retry after 120 seconds."}}) } else { ok(json!({})) });
        fetch_all(&mut f, &["/a".to_string()]).unwrap();
        assert_eq!(f.sleeps, vec![30000]);
        // nothing given: 1.2 s then 2.4 s
        let mut f = Fake::new(|_, n| if n <= 2 { json!({"statusCode": 429}) } else { ok(json!({})) });
        fetch_all(&mut f, &["/a".to_string()]).unwrap();
        assert_eq!(f.sleeps, vec![1200, 2400]);
    }
}
