//! Work IQ MCP client (persistent `workiq.exe mcp` stdio session, JSON-RPC 2.0), same
//! zero-friction strategy as v1.3 WorkIqMcpClient: no Entra app, silent child process, EULA
//! auto-accept. The child stays only while the user can act (keep_child), 10 minutes at most. Adds a wait for the `fetch` tool after a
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
        #[cfg(test)] { *tests::STARTS.lock().unwrap().get_or_insert_with(HashMap::new).entry(exe.to_string()).or_insert(0) += 1; }
        let mut child = Command::new(exe)
            .arg("mcp")
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn().map_err(|e| format!("workiq:start:{:?}", e.kind()))?;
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
        m.rpc("initialize", json!({"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": client_info()}), start_timeout_s(exe))?;
        m.notify("notifications/initialized")?;
        // 2.0.16: no tool list here (one round-trip on every start): Work IQ takes tools/call
        // right after initialized, and call() lists the tools once if one is not there yet
        log(&format!("[mcp] workiq mcp session ready ({}ms)", t0.elapsed().as_millis()));
        Ok(m)
    }

    fn send(&mut self, v: &Value) -> Result<(), String> {
        let mut s = serde_json::to_string(v).unwrap();
        s.push('\n');
        self.stdin.write_all(s.as_bytes()).and_then(|_| self.stdin.flush()).map_err(|e| format!("workiq:write:{:?}", e.kind()))
    }
    fn notify(&mut self, method: &str) -> Result<(), String> { self.send(&json!({"jsonrpc": "2.0", "method": method})) }

    fn rpc(&mut self, method: &str, params: Value, timeout_s: u64) -> Result<Value, String> { self.rpc_for(method, params, StdDuration::from_secs(timeout_s)) }

    fn rpc_for(&mut self, method: &str, params: Value, timeout: StdDuration) -> Result<Value, String> {
        self.next += 1;
        let id = self.next;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let deadline = Instant::now() + timeout;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(left) {
                Ok(v) => {
                    if v.get("id").and_then(|x| x.as_i64()) != Some(id) { continue; }
                    self.last_use = Instant::now();
                    if let Some(e) = v.get("error") { return Err(rpc_error(e)); }
                    return v.get("result").cloned().ok_or_else(|| "workiq:no-result".to_string());
                }
                Err(RecvTimeoutError::Timeout) => return Err(format!("workiq:timeout:{method}")),
                Err(RecvTimeoutError::Disconnected) => return Err("workiq:exited".into()),
            }
        }
    }

    fn wait_tool(&mut self, name: &str, secs: u64, limit: Option<Instant>) -> Result<(), String> {
        let deadline = Instant::now() + StdDuration::from_secs(secs);
        loop {
            let r = self.rpc_for("tools/list", json!({}), cap(limit, 30)?)?;
            let ok = r.get("tools").and_then(|t| t.as_array()).map(|a| a.iter().any(|t| t.get("name").and_then(|n| n.as_str()) == Some(name))).unwrap_or(false);
            if ok { return Ok(()); }
            if Instant::now() > deadline { return Err(format!("workiq:no-tool:{name}")); }
            std::thread::sleep(cap(limit, 1)?.min(StdDuration::from_millis(400)));
        }
    }

    pub fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> { self.call_until(tool, args, None) }

    /// call() that ends by `limit` (2.0.16: the live check before an answer), every wait inside
    /// it (the call, a tool list, the EULA) cut to the time left
    fn call_until(&mut self, tool: &str, mut args: Value, limit: Option<Instant>) -> Result<Value, String> {
        let mut eula_done = false;
        let mut relisted = false;
        loop {
            args["sessionId"] = json!(self.session);
            let r = match self.rpc_for("tools/call", json!({"name": tool, "arguments": args}), cap(limit, 60)?) {
                Ok(r) => r,
                // a Work IQ still loading its tools: listed once, then the call again
                Err(e) if (e == "workiq:unknown-tool" || e == "workiq:rpc:-32601") && !relisted => { relisted = true; self.wait_tool(tool, 20, limit)?; continue; }
                Err(e) => return Err(e),
            };
            if let Some(sid) = r.pointer("/structuredContent/sessionId").and_then(|s| s.as_str()) { self.session = sid.to_string(); }
            // batch fetch: isError is set when any item failed; per-item status codes are kept
            let partial = r.pointer("/structuredContent/results").and_then(|a| a.as_array()).map(|a| !a.is_empty()).unwrap_or(false);
            if r.get("isError").and_then(|b| b.as_bool()) == Some(true) && !partial {
                let txt: String = r.get("content").and_then(|c| c.as_array()).map(|a| a.iter().filter_map(|c| c.get("text").and_then(|t| t.as_str())).collect::<Vec<_>>().join(" ")).unwrap_or_default();
                if !relisted && txt.to_lowercase().contains("unknown tool") {
                    relisted = true;
                    self.wait_tool(tool, 20, limit)?;
                    continue;
                }
                if !eula_done && txt.to_lowercase().contains("eula") {
                    eula_done = true;
                    log("[mcp] auto-accepting Work IQ EULA");
                    let _ = self.rpc_for("tools/call", json!({"name": "accept_eula", "arguments": {"eulaUrl": EULA_URL}}), cap(limit, 60)?);
                    continue;
                }
                return Err(tool_error(tool, &r));
            }
            return Ok(r);
        }
    }

}

/// A wait of `s` seconds, cut to what is left before `limit` (none left: a timeout)
fn cap(limit: Option<Instant>, s: u64) -> Result<StdDuration, String> {
    let d = StdDuration::from_secs(s);
    let Some(t) = limit else { return Ok(d) };
    let left = t.saturating_duration_since(Instant::now());
    if left.is_zero() { Err("workiq:timeout:deadline".into()) } else { Ok(d.min(left)) }
}

/// How long Work IQ may take to answer its first request (tests: 1 s for the silent fake)
fn start_timeout_s(exe: &str) -> u64 { if cfg!(test) && exe.to_ascii_lowercase().ends_with("findstr.exe") { 1 } else { 45 } }

fn client_info() -> Value { json!({"name": "FlashCal-Rust", "version": env!("CARGO_PKG_VERSION")}) }

/// Errors are short codes ("workiq:<what>[:<detail>]"): Work IQ and Graph error texts can echo
/// paths, ids, subjects or request bodies, so they never reach the log, the UI or cache.json.
/// The UI turns the code into a sentence in the user's language.
fn rpc_error(e: &Value) -> String {
    let unknown_tool = e.get("message").and_then(|m| m.as_str()).map(|m| m.contains("Unknown tool")).unwrap_or(false);
    if unknown_tool { return "workiq:unknown-tool".into(); }
    format!("workiq:rpc:{}", e.get("code").and_then(|c| c.as_i64()).unwrap_or(0))
}

fn tool_error(tool: &str, r: &Value) -> String {
    let code = r.pointer("/structuredContent/statusCode").or(r.pointer("/structuredContent/status")).and_then(|c| c.as_i64());
    let tool: String = tool.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').take(32).collect();
    match code { Some(c) => format!("workiq:tool:{tool}:{c}"), None => format!("workiq:tool:{tool}") }
}

/// One item of a batched Work IQ `fetch`: HTTP status, body, Retry-After when throttled
#[derive(Clone, Debug, Default)]
pub struct Item { pub code: i64, pub data: Option<Value>, pub retry_after_s: Option<u64> }

/// The transport seen by the sync logic (the real MCP child, or a scripted fake in tests)
pub trait Fetcher {
    fn fetch_once(&mut self, urls: &[String]) -> Result<Vec<Item>, String>;
    /// fetch_once that ends within `limit` (fakes answer at once)
    fn fetch_within(&mut self, urls: &[String], _limit: StdDuration) -> Result<Vec<Item>, String> { self.fetch_once(urls) }
    fn sleep_ms(&mut self, ms: u64) { std::thread::sleep(StdDuration::from_millis(ms)); }
}

impl Fetcher for Mcp {
    fn fetch_once(&mut self, urls: &[String]) -> Result<Vec<Item>, String> { self.call("fetch", json!({"entityUrls": urls})).map(|r| items(&r)) }
    fn fetch_within(&mut self, urls: &[String], limit: StdDuration) -> Result<Vec<Item>, String> {
        self.call_until("fetch", json!({"entityUrls": urls}), Some(Instant::now() + limit)).map(|r| items(&r))
    }
}

fn items(r: &Value) -> Vec<Item> {
    r.pointer("/structuredContent/results").and_then(|a| a.as_array()).map(|a| a.iter().enumerate().map(|(i, it)| parse_item(i, it)).collect()).unwrap_or_default()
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

/// An item without a status code is a failure: only an explicit 2xx counts, so a malformed
/// answer can never pass for an empty week (which would delete its cached events)
fn parse_item(i: usize, it: &Value) -> Item {
    let code = it.get("statusCode").or(it.get("status")).and_then(|c| c.as_i64()).unwrap_or(500);
    let mut ra = None;
    if !(200..=299).contains(&code) {
        ra = retry_after(it);
        let err = it.get("error");
        let short = err.and_then(|e| e.pointer("/error/code").or(e.get("code"))).and_then(|c| c.as_str()).unwrap_or("error");
        log(&format!("[mcp] fetch item {i} -> {code} {short}{}", ra.map(|s| format!(" retry-after {s}s")).unwrap_or_default()));
    }
    Item { code, data: it.get("data").cloned(), retry_after_s: ra }
}

/// URLs per tools/call, under Graph's 20-request batch. Live A/B on the ARM64 dev PC (3 runs
/// each, one mailbox): fast sync 2.2 s with 3 per call, 1.4 s with 16; full sync 5.5 s and
/// 4.1 s; none of those runs was throttled. A busier mailbox can still get 429s: those items
/// are asked again SMALL per call (fetch_all_with)
pub const BATCH: usize = 16;
/// A batch Work IQ refuses whole is asked again this many per call (the 2.0.15 size)
const SMALL: usize = 3;

/// A dead or silent child: asking again in pieces would only wait longer, the worker restarts it
fn child_down(e: &str) -> bool { e == "workiq:exited" || e.starts_with("workiq:timeout") || e.starts_with("workiq:write") }

/// One batch; a batch refused whole (an RPC-level error, not a dead child, a missing tool or a
/// 429, which pieces cannot help) or answered with a different count (N9: answers are matched
/// to URLs by position) is asked again SMALL per call, each answer padded so item k still
/// belongs to URL k, and `interrupted` asked before each piece
fn fetch_batch<F: Fetcher + ?Sized>(m: &mut F, batch: &[String], interrupted: &mut dyn FnMut() -> bool) -> Result<Vec<Item>, String> {
    let why = match m.fetch_once(batch) {
        Ok(r) if r.len() == batch.len() || batch.len() <= SMALL => return Ok(r),
        Ok(r) => format!("{} answers", r.len()),
        Err(e) if batch.len() > SMALL && !child_down(&e) && !e.starts_with("workiq:no-tool") && !e.contains("429") => e,
        Err(e) => return Err(e),
    };
    log(&format!("[mcp] batch of {} refused ({why}), asking {SMALL} per call", batch.len()));
    let mut v = Vec::with_capacity(batch.len());
    for c in batch.chunks(SMALL) {
        if interrupted() { return Err(INTERRUPTED.into()); }
        let mut r = m.fetch_once(c)?;
        r.resize(c.len(), Item { code: 500, ..Default::default() });
        v.extend(r);
    }
    Ok(v)
}

/// sync_on_with's error when a user action stopped it: nothing failed, nothing was kept
pub const INTERRUPTED: &str = "sync:interrupted";

/// Fetch many paths, BATCH per tools/call, retrying throttled (429) items up to 3 times. The
/// wait honours Retry-After when the server gives one (v1.3 rule), otherwise 1.2 / 2.4 / 3.6 s.
pub fn fetch_all<F: Fetcher + ?Sized>(m: &mut F, urls: &[String]) -> Result<Vec<Item>, String> { fetch_all_with(m, urls, &mut || false) }

/// fetch_all that asks `interrupted` before every call and every 429 wait, and stops there
/// with INTERRUPTED (2.0.16: an answer or a new meeting clicked during a sync goes out after
/// the call in flight, not after the whole sync)
pub fn fetch_all_with<F: Fetcher + ?Sized>(m: &mut F, urls: &[String], interrupted: &mut dyn FnMut() -> bool) -> Result<Vec<Item>, String> {
    let mut out: Vec<Item> = vec![Item::default(); urls.len()];
    let mut todo: Vec<usize> = (0..urls.len()).collect();
    for attempt in 0..4 {
        let mut retry = vec![];
        let mut wait_s: Option<u64> = None;
        // N3: throttled items come back gently, SMALL per call
        for chunk in todo.chunks(if attempt == 0 { BATCH } else { SMALL }) {
            if interrupted() { return Err(INTERRUPTED.into()); }
            let batch: Vec<String> = chunk.iter().map(|&i| urls[i].clone()).collect();
            let res = fetch_batch(m, &batch, interrupted)?;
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
        if interrupted() { return Err(INTERRUPTED.into()); }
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

/// A calendarView page counts only when it carries its `value` array
fn page_values(data: &Option<Value>) -> Option<&Vec<Value>> { data.as_ref().and_then(|d| d.get("value")).and_then(|v| v.as_array()) }

fn map_event(v: &Value, cal_id: &str, cats: &HashMap<String, String>) -> Option<Event> {
    let id = s(v, "/id")?.to_string();
    let categories: Vec<String> = v.get("categories").and_then(|c| c.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).take(crate::model::MAX_CATEGORIES).collect()).unwrap_or_default();
    let color_preset = categories.iter().find_map(|c| cats.get(c).cloned()).or(Some("default".into()));
    // same rules as every other meeting link (links.rs): known meeting hosts and paths, https,
    // no credentials, SafeLinks unwrapped; the Outlook web link only on Outlook's own hosts
    let join = [s(v, "/onlineMeeting/joinUrl"), s(v, "/onlineMeetingUrl")].into_iter().flatten()
        .find_map(|u| crate::links::classify(u).filter(|(_, k)| *k == crate::links::Kind::Meeting).map(|(l, _)| l)).filter(|l| l.len() <= crate::model::MAX_LINK);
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
        let cap = |x: Option<&str>| x.map(|t| crate::model::cap_person(t.to_string()));
        attendees.push(Attendee { name: cap(name), email: cap(email), response: s(x, "/status/response").map(String::from), kind: s(x, "/type").map(String::from) });
    }
    let mut e = Event {
        id,
        calendar_id: Some(cal_id.to_string()),
        is_recurring: series.is_some() || matches!(typ, "occurrence" | "exception" | "seriesMaster"),
        series_master_id: series,
        title: crate::model::cap_text(s(v, "/subject").unwrap_or("(No title)").to_string()),
        start_utc: graph_time(v.get("start")?),
        end_utc: graph_time(v.get("end")?),
        is_all_day: v.get("isAllDay").and_then(|b| b.as_bool()).unwrap_or(false),
        is_cancelled: v.get("isCancelled").and_then(|b| b.as_bool()).unwrap_or(false),
        show_as: s(v, "/showAs").map(String::from),
        response_status: s(v, "/responseStatus/response").map(String::from),
        location: s(v, "/location/displayName").map(|l| crate::model::cap_text(l.to_string())),
        organizer_name: s(v, "/organizer/emailAddress/name").map(|x| crate::model::cap_person(x.to_string())),
        organizer_email: s(v, "/organizer/emailAddress/address").map(|x| crate::model::cap_person(x.to_string())),
        total_attendee_count: Some(total_att),
        attendees,
        categories,
        color_preset,
        teams_deep_link: join.as_deref().and_then(crate::ics::teams_deep_link),
        is_online_meeting: v.get("isOnlineMeeting").and_then(|b| b.as_bool()).unwrap_or(false) || join.is_some(),
        join_url: join,
        web_link: s(v, "/webLink").filter(|l| l.len() <= crate::model::MAX_LINK).and_then(crate::ics::sanitize_https_url),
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
    sync_on_with(m, cur, st, full, today, &mut || false)
}

/// sync_on that stops with INTERRUPTED (cache untouched) when `interrupted` says so before a call
pub fn sync_on_with<F: Fetcher + ?Sized>(m: &mut F, cur: &Cache, st: &Settings, full: bool, today: NaiveDate, interrupted: &mut dyn FnMut() -> bool) -> Result<Cache, String> {
    let (from, days) = if full { (today - Duration::days(7), 42) } else { (today - Duration::days(1), 8) };
    let slice = 7;
    let mut urls = vec![
        "/me/calendars?$select=id,name,color,hexColor,isDefaultCalendar,canEdit&$top=50".to_string(),
        "/me/outlook/masterCategories".to_string(),
    ];
    let utc = |d: NaiveDate| Local.from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap()).earliest().unwrap().with_timezone(&Utc).format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let enabled = st.enabled_calendar_ids.clone();
    let asked_default = cur.calendars.iter().find(|c| c.is_default).map(|c| c.id.clone());
    let default_id = asked_default.clone();
    // ICS calendars ("ics:...") are refreshed by feeds.rs, never asked to Work IQ
    // "default" (kept in a saved choice) is the default calendar: asked once, by its id
    let mut wiq: Vec<String> = vec![];
    for c in enabled.iter().filter(|c| !c.starts_with(crate::ics::ID_PREFIX)) {
        let c = if c.eq_ignore_ascii_case("default") { default_id.clone().unwrap_or_default() } else { c.clone() };
        if !wiq.contains(&c) { wiq.push(c); }
    }
    let targets: Vec<String> = if wiq.is_empty() { vec![default_id.clone().unwrap_or_default()] } else { wiq };
    let mut slots: Vec<String> = vec![];
    let mut wins: Vec<(i64, i64)> = vec![];
    let mut win_days: Vec<(NaiveDate, NaiveDate)> = vec![];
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
            win_days.push((a, b));
        }
        k += slice;
    }
    let res = fetch_all_with(m, &urls, interrupted)?;
    if res.len() < 2 { return Err("workiq:empty".into()); }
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
    // a calendar asked for that the list left out (past the first 50, deleted, or a gap) stays
    // listed, never as the default: its dates are waited for and it can still be turned off
    let left_out: Vec<Calendar> = targets.iter().filter(|id| !id.is_empty() && !calendars.iter().any(|x| x.id == **id)).map(|id| {
        let mut c = cur.calendars.iter().find(|c| c.id == *id).cloned().unwrap_or_else(|| Calendar { id: id.clone(), name: "Calendar".into(), color_token: Some("auto".into()), provider_id: Some("workiq".into()), ..Default::default() });
        c.is_default = false;
        c
    }).collect();
    calendars.extend(left_out);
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
        // /me/calendarView answers with the calendar that is the default now: after a change in
        // Outlook its meetings belong to the new default, not to the one the cache knew
        let cal = { let c = &slots[w]; if c.is_empty() || Some(c) == asked_default.as_ref() { default_id.clone() } else { c.clone() } };
        win_cal[w] = cal.clone();
        let Some(values) = page_values(data).filter(|_| (200..=299).contains(code)) else { errors += 1; continue; };
        win_ok[w] = true;
        for v in values {
            if let Some(e) = map_event(v, &cal, &cats) { if seen.insert(e.id.clone()) { fresh.push(e); } }
        }
        if let Some(n) = data.as_ref().and_then(|d| s(d, "/@odata.nextLink")) { pending.push((strip_base(n), w)); }
    }
    let mut rounds = 0;
    while !pending.is_empty() && rounds < 6 {
        rounds += 1;
        let batch: Vec<(String, usize)> = std::mem::take(&mut pending);
        let urls: Vec<String> = batch.iter().map(|b| b.0.clone()).collect();
        let res = fetch_all_with(m, &urls, interrupted)?;
        for (Item { code, data, .. }, (_, w)) in res.iter().zip(batch.iter()) {
            let Some(values) = page_values(data).filter(|_| (200..=299).contains(code)) else { errors += 1; win_ok[*w] = false; continue; };
            for v in values {
                if let Some(e) = map_event(v, &win_cal[*w], &cats) { if seen.insert(e.id.clone()) { fresh.push(e); } }
            }
            if let Some(n) = data.as_ref().and_then(|d| s(d, "/@odata.nextLink")) { pending.push((strip_base(n), *w)); }
        }
    }
    // pages still pending after 6 rounds: those windows are incomplete too
    for (_, w) in &pending { win_ok[*w] = false; errors += 1; }
    if errors > 0 && !win_ok.iter().any(|x| *x) { return Err(format!("workiq:pages:{errors}")); }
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
        last_error: if errors > 0 { Some(format!("workiq:pages:{errors}")) } else { None },
        sync_failed: false,
        coverage: cur.coverage.clone(),
    };
    // known dates: a Work IQ calendar this sync did not ask for stops being known (its events
    // no longer refresh); each window that came back whole adds its dates to its calendar, a
    // failed one adds nothing (ICS feeds keep theirs: feeds.rs)
    out.coverage.retain(|id, _| id.starts_with(crate::ics::ID_PREFIX) || win_cal.contains(id));
    for w in 0..wins.len() { if win_ok[w] { out.add_coverage(&win_cal[w], win_days[w].0, win_days[w].1); } }
    out.prune_coverage(today - Duration::days(14));
    out.finalize();
    Ok(out)
}

/// What starts a sync, and what the scheduler knows
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Trigger { Startup, AfterStartupSync, Timer, Manual, CalendarsChanged, Rsvp }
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
        // an answer sent: Outlook updates the meeting (title, free/busy), a fast sync shows it
        Trigger::Rsvp => Some(false),
    }
}

/// 2.0.8: an answer that waited longer than this in the queue (behind syncs, or Work IQ starts
/// that hang) is not sent: the flyout frees its buttons after ui::BUSY_LIMIT, and a send after
/// that could meet a second click
pub const RSVP_QUEUE_LIMIT: StdDuration = StdDuration::from_secs(3 * 60);
/// The longest a write can take once the worker takes it: a Work IQ start (initialize 45 s,
/// the tool list 20 s plus one 30 s request, now at the first call), 2.0.16 the live check of
/// the meeting (LIVE_CHECK, 15 s, an answer only), then the call (60 s), a tool list again (50 s),
/// the EULA (60 s) and the call again (60 s): about 6.7 minutes (checked against BUSY_LIMIT by a test)
#[cfg_attr(not(test), allow(dead_code))]
pub const WORST_WRITE: StdDuration = StdDuration::from_secs(45 + 50 + 15 + 60 + 50 + 60 + 60 + 60);
/// 2.0.16: the whole live check before an answer (its call, a tool list, the EULA) ends within this
pub const LIVE_CHECK: StdDuration = StdDuration::from_secs(15);

/// 2.0.8: an answer that waited in the queue (behind a sync) goes out only to the meeting the
/// button was drawn for, as the last sync left it: still there, not cancelled, same start.
/// Errors (the UI says why nothing was sent): rsvp:cancelled, rsvp:moved, rsvp:gone (not in
/// the calendar: removed, or moved out of the synced days) and, 2.0.9, rsvp:unchecked (not in
/// the calendar after a Work IQ sync that missed weeks: it may have moved into one of them)
pub fn rsvp_check(cache: &Cache, id: &str, start: i64) -> Result<(), String> {
    let same = || cache.events.iter().filter(|e| !id.is_empty() && e.id == id);
    let partial = || cache.last_error.as_deref().map(|e| e.split(" | ").any(|p| p.starts_with("workiq:"))).unwrap_or(false);
    if same().next().is_none() { return Err(if partial() { "rsvp:unchecked" } else { "rsvp:gone" }.into()); }
    if !same().any(|e| !e.is_cancelled) { return Err("rsvp:cancelled".into()); }
    if !same().any(|e| !e.is_cancelled && e.s == start) { return Err("rsvp:moved".into()); }
    Ok(())
}

/// 2.0.16: Exchange asked about this one meeting right before an answer goes out. The cache
/// above can be one sync old (an answer clicked mid-sync stops that sync), so a meeting moved or
/// cancelled since then is caught here: rsvp:gone (404), rsvp:cancelled, rsvp:moved (another
/// start), and rsvp:unchecked for any unclear or late reply (LIVE_CHECK): nothing is sent then
pub fn rsvp_check_live<F: Fetcher + ?Sized>(m: &mut F, id: &str, start: i64) -> Result<(), String> {
    let t0 = Instant::now();
    let r = m.fetch_within(&[format!("/me/events/{id}?$select=start,isCancelled")], LIVE_CHECK);
    if let Err(e) = &r { log(&format!("[mcp] live check failed: {e}")); }
    let v = r.ok().and_then(|v| v.into_iter().next()).map_or_else(|| Err("rsvp:unchecked".to_string()), |it| live_verdict(&it, start));
    log(&format!("[mcp] live check {}ms", t0.elapsed().as_millis()));
    v
}

/// Exchange's answer for one meeting: 404 gone, cancelled, moved, or fine; anything unclear
/// (another status, no start, a zone ICU does not know) is unchecked, so nothing is sent
fn live_verdict(it: &Item, start: i64) -> Result<(), String> {
    let unchecked = || "rsvp:unchecked".to_string();
    if it.code == 404 { return Err("rsvp:gone".into()); }
    if !(200..=299).contains(&it.code) { return Err(unchecked()); }
    let d = it.data.as_ref().ok_or_else(unchecked)?;
    if d.get("isCancelled").and_then(|b| b.as_bool()) == Some(true) { return Err("rsvp:cancelled".into()); }
    let s = d.get("start").ok_or_else(unchecked)?;
    let dt = s.get("dateTime").and_then(|x| x.as_str()).ok_or_else(unchecked)?;
    let wall = chrono::NaiveDateTime::parse_from_str(dt.split('.').next().unwrap_or(dt), "%Y-%m-%dT%H:%M:%S").map_err(|_| unchecked())?;
    // no zone: UTC, as graph_time reads every synced start
    let at = match s.get("timeZone").and_then(|z| z.as_str()) { None => Some(wall.and_utc().timestamp()), Some(z) => crate::tz::zone_to_utc(z, wall) };
    if at.ok_or_else(unchecked)? != start { return Err("rsvp:moved".into()); }
    Ok(())
}

pub fn rsvp(m: &mut Mcp, event_id: &str, verb: &str) -> Result<(), String> {
    let url = format!("/me/events/{}/{}", event_id, verb);
    m.call("do_action", json!({"actionUrl": url, "jsonBody": {"sendResponse": true}})).and_then(|r| answer_reply(&r))
}

/// The reply to an answer: refused when Work IQ flags an error or any status it gives (its own
/// or one item's) is not 2xx. `call` lets an error with per-item results through for batched
/// fetches; an answer must not read as sent then (2.0.10). Short codes only, never the reply text.
/// 2.0.14: a status given as text ("403") counts, an item that carries an error is refused, and
/// a reply given only as JSON text is read like structured content.
pub fn answer_reply(r: &Value) -> Result<(), String> {
    let code = |v: &Value| v.get("statusCode").or(v.get("status")).and_then(|c| c.as_i64().or_else(|| c.as_str().and_then(|s| s.trim().parse().ok())));
    let bad = |c: i64| !(200..=299).contains(&c);
    let has_error = |v: &Value| v.get("error").is_some_and(|e| !e.is_null());
    let text_json = r.get("content").and_then(|c| c.as_array()).and_then(|a| a.iter().filter_map(|c| c.get("text")?.as_str())
        .find_map(|t| { let t = t.trim(); if t.starts_with('{') { serde_json::from_str::<Value>(t).ok() } else { None } }));
    let sc = r.get("structuredContent").filter(|v| v.is_object()).or(text_json.as_ref());
    if let Some(c) = sc.and_then(code).filter(|c| bad(*c)) { return Err(format!("workiq:tool:do_action:{c}")); }
    let items = sc.and_then(|s| s.get("results")).and_then(|a| a.as_array()).cloned().unwrap_or_default();
    if let Some(c) = items.iter().filter_map(code).find(|c| bad(*c)) { return Err(format!("workiq:tool:do_action:{c}")); }
    if sc.is_some_and(has_error) || items.iter().any(has_error) { return Err("workiq:tool:do_action".into()); }
    if r.get("isError").and_then(|b| b.as_bool()) == Some(true) { return Err("workiq:tool:do_action".into()); }
    Ok(())
}

/// Create and AddIcs carry the session of the form that asked; the answer names it back
/// Rsvp: event id, verb, the start (UTC seconds) of the meeting the button was drawn for,
/// when it was clicked and its request number (named back by RsvpDone)
pub enum Cmd { Sync(bool), FindLink(String), Rsvp(String, String, i64, Instant, u64), Create(String, Value, String, u64), Settings(Box<Settings>), AddIcs(String, String, String, u64), CheckUpdate,
    /// the flyout opened: start Work IQ if it is closed, no request (2.0.7)
    Warm,
    /// 2.0.9: a refresh by hand: the next request may start Work IQ again at once
    Retry,
    /// stop; the sender (if any) is told once the cache is saved
    Quit(Option<Sender<()>>) }
/// a validated feed, its events, its calendar and the local dates it is known for (None: a
/// work limit cut it, the feed shows as too complex)
pub type IcsAdded = (crate::model::IcsFeed, Vec<Event>, Calendar, Option<(NaiveDate, NaiveDate)>);
pub enum Msg { Synced(Box<Cache>, u128, bool), Failed(String), RsvpDone(String, String, u64, Result<(), String>), Created(Result<Box<Event>, String>, u64), IcsAdded(Result<Box<IcsAdded>, String>, u64), Update(Result<crate::update::Update, String>),
    /// invitations read: (event id, link found), and the event id the detail sheet asked for
    Links(Vec<(String, Option<String>)>, Option<String>) }

/// Same extraction rules as v1.3 ExtractSingleResultData
fn single_data(r: &Value) -> Result<Value, String> {
    if let Some(sc) = r.get("structuredContent").filter(|v| v.is_object()) {
        if let Some(code) = sc.get("statusCode").and_then(|c| c.as_i64()) { if !(200..=299).contains(&code) { return Err(format!("workiq:http:{code}")); } }
        if let Some(d) = sc.get("data").filter(|d| d.is_object() || d.is_array()) { return Ok(d.clone()); }
        if let Some(first) = sc.get("results").and_then(|a| a.as_array()).and_then(|a| a.first()) {
            if let Some(code) = first.get("statusCode").and_then(|c| c.as_i64()) { if !(200..=299).contains(&code) { return Err(format!("workiq:http:{code}")); } }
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
    Err("workiq:empty".into())
}

/// POST /me/events through create_entity (same body as v1.3 CreateEventAsync)
pub fn create(m: &mut Mcp, path: &str, body: Value, cal_id: &str) -> Result<Event, String> {
    let r = m.call("create_entity", json!({"parentUrl": path, "jsonBody": body}))?;
    let d = single_data(&r)?;
    map_event(&d, cal_id, &HashMap::new()).ok_or_else(|| "workiq:unreadable".to_string())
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

/// Feeds of `old` that `new` no longer has (their stored copies go)
pub fn removed_feeds(old: &[crate::model::IcsFeed], new: &[crate::model::IcsFeed]) -> Vec<String> {
    old.iter().filter(|f| !new.iter().any(|n| n.id == f.id)).map(|f| f.id.clone()).collect()
}

/// Settings sent by the UI, applied by the worker; returns the feeds they removed. A feed the
/// worker added that the UI has not heard of yet (`pending`) stays: settings sent before the
/// UI got the answer are not a deletion. The UI's first settings with the feed end the wait.
pub fn apply_settings(st: &mut Settings, mut s: Settings, pending: &mut Vec<String>) -> Vec<String> {
    pending.retain(|id| !s.ics_feeds.iter().any(|f| f.id == *id));
    s.ics_feeds.extend(st.ics_feeds.iter().filter(|f| pending.contains(&f.id)).cloned());
    let gone = removed_feeds(&st.ics_feeds, &s.ics_feeds);
    *st = s;
    gone
}

/// 2.0.16: what the user waits on (an answer, a new meeting, a link, the flyout warm-up, a
/// quit) goes ahead of queued syncs, never ahead of settings or feeds sent before it (a quit
/// still follows the last settings); a sync joins a sync already waiting last (full wins)
fn enqueue(q: &mut std::collections::VecDeque<Cmd>, c: Cmd) {
    match c {
        Cmd::Sync(f) => match q.back_mut() {
            Some(Cmd::Sync(g)) => *g |= f,
            _ => q.push_back(c),
        },
        Cmd::Quit(_) | Cmd::Rsvp(..) | Cmd::Create(..) | Cmd::FindLink(_) | Cmd::Warm | Cmd::Retry => {
            let at = q.iter().rposition(|x| !matches!(x, Cmd::Sync(_))).map_or(0, |i| i + 1);
            q.insert(at, c);
        }
        _ => q.push_back(c),
    }
}

/// Moves what the channel holds into the queue; true when the user waits on something there
/// (an answer, a new meeting, a quit, a detail sheet whose invitation must be read): a sync
/// stops before its next call (sync_on_with) and runs again after it
fn user_waits(rx: &Receiver<Cmd>, q: &mut std::collections::VecDeque<Cmd>, c: &Cache, links: &crate::links::LinkMap, now: i64) -> bool {
    while let Ok(x) = rx.try_recv() { enqueue(q, x); }
    q.iter().any(|x| match x {
        Cmd::Quit(_) | Cmd::Rsvp(..) | Cmd::Create(..) => true,
        Cmd::FindLink(id) => c.events.iter().any(|e| e.id == *id && crate::links::sheet_due(e, links, now)),
        _ => false,
    })
}

/// The invitation reads after a sync stop for anything waiting (N7: also a command already
/// moved to the queue while the sync ran)
fn pending(rx: &Receiver<Cmd>, q: &mut std::collections::VecDeque<Cmd>) -> bool {
    while let Ok(c) = rx.try_recv() { enqueue(q, c); }
    !q.is_empty()
}

/// The flyout is on screen (set by the UI thread): the Work IQ child stays warm for clicks
pub static UI_VISIBLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// After an RSVP or a new event, the child stays warm at least this long (a second click, the
/// quick sync). The worker checks it when no command came for a minute, so a hidden flyout's
/// child closes 90 to 120 s after the write, about 2 minutes.
pub const WARM_AFTER_WRITE: StdDuration = StdDuration::from_secs(90);
/// Marks the cache as "last sync failed" with its code; false when it already said so (the
/// file is not written again on every failed timer sync)
pub fn record_failure(cache: &mut Cache, code: &str) -> bool {
    if cache.sync_failed && cache.last_error.as_deref() == Some(code) { return false; }
    cache.last_error = Some(code.to_string());
    cache.sync_failed = true;
    true
}

/// Keep the Work IQ child between commands? Only while the user can act: the flyout on screen,
/// or a write just done. Hidden, it closes after each sync (the next sync pays its start, unseen):
/// a 10-minute idle stop never fired, the 3-minute sync kept 40 to 100 MB resident all day.
pub fn keep_child(visible: bool, warm_until: Option<Instant>, now: Instant) -> bool {
    visible || warm_until.map(|t| now < t).unwrap_or(false)
}
/// 2.0.8: after a failed Work IQ start, requests within this time get its error at once instead
/// of another start (a hanging start costs 45 s each: three openings and an answer queued
/// behind it took 180 s to fail). A refresh by hand and an answer click lift it (2.0.9, 2.0.10).
pub const START_BACKOFF: StdDuration = StdDuration::from_secs(60);
/// 2.0.7: a warm-up asked when the flyout opened starts the child only if none runs and the
/// flyout is still on screen when the worker gets to it
pub fn warm_wanted(has_client: bool, visible: bool) -> bool { !has_client && visible }

/// Background worker owning the MCP child. Results go to `out` and the UI is woken by `wake`.
pub fn spawn_worker(mut st: Settings, mut cache: Cache, out: std::sync::Arc<std::sync::Mutex<Vec<Msg>>>, wake: impl Fn() + Send + 'static) -> Sender<Cmd> {
    let (tx, rx) = channel::<Cmd>();
    // settings.json unreadable at start: the settings here are defaults (no feed) and prove
    // nothing, so the feeds' calendars, events and stored copies are never dropped against them
    let settings_ok = !crate::model::settings_read_only();
    #[cfg(test)] let test_dir = crate::model::test_dir();
    std::thread::spawn(move || {
        #[cfg(test)] crate::model::set_test_dir(test_dir);
        let mut client: Option<Mcp> = None;
        let mut http: Option<crate::net::WinHttp> = None;
        let idle = StdDuration::from_secs(600);
        let mut warm_until: Option<Instant> = None;
        // the last failed Work IQ start, for START_BACKOFF
        let mut start_failed: Option<(Instant, String)> = None;
        let visible = || UI_VISIBLE.load(std::sync::atomic::Ordering::SeqCst);
        let mut links = crate::links::load();
        // queued commands (enqueue: what the user waits on goes ahead of syncs)
        let mut stash: std::collections::VecDeque<Cmd> = Default::default();
        // feeds added here that the UI has not acknowledged yet (apply_settings)
        let mut pending_adds: Vec<String> = vec![];
        // feeds deleted in this session: never kept back from an older cache (keep_other_feeds)
        let mut deleted: Vec<String> = vec![];
        // the ICS folder holds the feeds of the settings only (never when settings.json could
        // not be read: its defaults have no feed). Unit tests share one folder: not swept there.
        if !cfg!(test) && settings_ok {
            let n = crate::feeds::sweep_store(&crate::model::own_dir().join("ics"), &st.ics_feeds);
            if n > 0 { log(&format!("[ics] {n} stored file(s) of deleted feeds removed")); }
        }
        loop {
            while let Ok(c) = rx.try_recv() { enqueue(&mut stash, c); }
            let next = match stash.pop_front() { Some(c) => Ok(c), None => rx.recv_timeout(StdDuration::from_secs(60)) };
            let cmd = match next {
                Ok(c) => c,
                Err(RecvTimeoutError::Timeout) => {
                    if client.as_ref().map(|c| c.last_use.elapsed() > idle).unwrap_or(false) {
                        log("[mcp] stopping idle workiq mcp child after 10m");
                        client = None;
                    } else if client.is_some() && !keep_child(visible(), warm_until, Instant::now()) {
                        // hidden since the last command, or the warm time after a write is over
                        log("[mcp] workiq closed (flyout hidden)");
                        client = None;
                    }
                    continue;
                }
                Err(_) => break,
            };
            let ensure = |client: &mut Option<Mcp>, failed: &mut Option<(Instant, String)>| -> Result<(), String> {
                if client.is_none() {
                    let exe = resolve_exe(&st).ok_or("workiq:not-found")?;
                    // 2.0.8: a start that just failed (it can hang 45 s) is not tried again for
                    // each request queued behind it: they get its error at once
                    if let Some((_, e)) = failed.as_ref().filter(|(t, _)| t.elapsed() < START_BACKOFF) { return Err(e.clone()); }
                    match Mcp::start(&exe) {
                        Ok(m) => { *client = Some(m); *failed = None; }
                        Err(e) => { log(&format!("[mcp] workiq start failed: {e}; next try in {} s at the earliest", START_BACKOFF.as_secs())); *failed = Some((Instant::now(), e.clone())); return Err(e); }
                    }
                }
                Ok(())
            };
            match cmd {
                Cmd::Quit(ack) => {
                    // the last settings are in (the channel keeps order): the file follows them
                    let before = cache.events.len() + cache.calendars.len();
                    if settings_ok { crate::model::reconcile_feeds(&mut cache, &st.ics_feeds); }
                    if cache.events.len() + cache.calendars.len() != before { let _ = crate::model::save_cache(&cache); }
                    if let Some(a) = ack { let _ = a.send(()); }
                    break;
                }
                Cmd::Sync(full) => {
                    let t0 = Instant::now();
                    // sources: Work IQ when workiq.exe is there, ICS feeds when configured; ICS
                    // alone works without Work IQ (v1.3 CompositeCalendarProvider)
                    let feeds_on = st.ics_feeds.iter().any(|f| f.enabled);
                    let has_wiq = client.is_some() || resolve_exe(&st).is_some();
                    let mut warn: Vec<String> = vec![];
                    let mut r: Result<Cache, String> = if has_wiq {
                        let now = Utc::now().timestamp();
                        let today = Local::now().date_naive();
                        let stopped = |r: &Result<Cache, String>| r.as_ref().err().is_some_and(|e| e == INTERRUPTED);
                        let mut r = ensure(&mut client, &mut start_failed).and_then(|_| sync_on_with(client.as_mut().unwrap(), &cache, &st, full, today, &mut || user_waits(&rx, &mut stash, &cache, &links, now)));
                        if r.is_err() && client.is_some() && !stopped(&r) {
                            // one transparent restart, like v1.3 transport recovery
                            client = None;
                            r = ensure(&mut client, &mut start_failed).and_then(|_| sync_on_with(client.as_mut().unwrap(), &cache, &st, full, today, &mut || user_waits(&rx, &mut stash, &cache, &links, now)));
                        }
                        if stopped(&r) {
                            // 2.0.16: nothing failed and nothing is kept; the warm session serves
                            // the user first, then this sync runs again from the start
                            log(&format!("[sync] {} paused for a user action, queued again", if full { "full" } else { "fast" }));
                            enqueue(&mut stash, Cmd::Sync(full));
                            continue;
                        }
                        // the Work IQ error is in `warn`: the previous errors do not pile up
                    match r { Err(e) if feeds_on => { warn.push(e); let mut c = cache.clone(); c.last_error = None; Ok(c) } x => x }
                    } else if feeds_on {
                        let mut c = cache.clone();
                        let now = Utc::now().to_rfc3339();
                        c.synced_at_utc = Some(now.clone());
                        c.full_synced_at_utc = Some(now);
                        c.last_error = None;
                        // known dates come from each feed that was read (feeds::sync_into)
                        c.coverage.retain(|id, _| id.starts_with(crate::ics::ID_PREFIX));
                        Ok(c)
                    } else { Err("no-source".into()) };
                    if let Ok(c) = r.as_mut() {
                        if !settings_ok { crate::model::keep_feed_calendars(c, &cache); }
                        let ics_left = settings_ok && c.calendars.iter().any(|x| x.id.starts_with(crate::ics::ID_PREFIX));
                        if feeds_on || ics_left {
                            if http.is_none() { http = crate::net::WinHttp::new(); }
                            match http.as_mut() { Some(h) => warn.extend(crate::feeds::sync_into(h, &st.ics_feeds, c)), None => warn.push("ics:winhttp".into()) }
                            if !settings_ok { crate::feeds::keep_other_feeds(c, &cache, &st.ics_feeds, &deleted); }
                        }
                        if !warn.is_empty() {
                            let mut all: Vec<String> = c.last_error.iter().cloned().collect();
                            all.extend(warn);
                            c.last_error = Some(all.join(" | "));
                        }
                        // settings sent while this sync ran apply before its result is kept: a feed
                        // deleted meanwhile stays deleted, in the file too
                        // (2.0.16: those that came during the sync wait in the queue already)
                        let mut gone: Vec<String> = vec![];
                        while let Ok(x) = rx.try_recv() { enqueue(&mut stash, x); }
                        for x in std::mem::take(&mut stash) {
                            match x {
                                Cmd::Settings(s) => {
                                    let path0 = st.work_iq_path.clone();
                                    gone.extend(apply_settings(&mut st, *s, &mut pending_adds));
                                    if st.work_iq_path != path0 { start_failed = None; }
                                }
                                other => stash.push_back(other),
                            }
                        }
                        deleted.extend(gone.iter().cloned());
                        if settings_ok { crate::model::reconcile_feeds(c, &st.ics_feeds); }
                        for id in &gone { crate::feeds::forget(id); }
                        // links found in locations and invitations survive Outlook's fresh copy
                        crate::links::apply(c, &links);
                        c.finalize();
                    }
                    let ms = t0.elapsed().as_millis();
                    match r {
                        Ok(mut c) => {
                            // a good sync ends a failure saved before it (its partial codes stay)
                            c.sync_failed = false;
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
                                let res = crate::links::lookup(m, &ids, &cache, &mut links, now, &mut || pending(&rx, &mut stash));
                                links_done(&mut cache, &mut links, res, None, now, &out);
                            }
                        }
                        Err(e) => {
                            log(&format!("[sync] error: {e} ({ms}ms)"));
                            // 2.0.10: the failure is saved (this worker is the only writer of
                            // cache.json), so a reader of the file (--cmdpal-json, the next start)
                            // never takes the last good sync for a current one. Events, known
                            // dates and the time of the last good sync stay as they were.
                            if record_failure(&mut cache, &e) { let _ = crate::model::save_cache(&cache); }
                            out.lock().unwrap().push(Msg::Failed(e));
                        }
                    }
                    if client.is_some() && !keep_child(visible(), warm_until, Instant::now()) {
                        log("[mcp] workiq closed after a hidden sync");
                        client = None;
                    }
                    wake();
                }
                Cmd::FindLink(id) => {
                    // the detail sheet of an event without a link: read its invitation once
                    let now = Utc::now().timestamp();
                    let due = cache.events.iter().find(|e| e.id == id).map(|e| crate::links::sheet_due(e, &links, now)).unwrap_or(false);
                    let mut res = vec![];
                    if due {
                        match ensure(&mut client, &mut start_failed) {
                            Ok(()) => res = crate::links::lookup(client.as_mut().unwrap(), std::slice::from_ref(&id), &cache, &mut links, now, &mut || false),
                            Err(e) => log(&format!("[links] {e}")),
                        }
                    }
                    links_done(&mut cache, &mut links, res, Some(id), now, &out);
                    wake();
                }
                Cmd::Settings(s) => {
                    // this worker owns cache.json (one writer): removed feeds and new colours
                    // land here, then the file is saved
                    let path0 = st.work_iq_path.clone();
                    let gone = apply_settings(&mut st, *s, &mut pending_adds);
                    // 2.0.9: a Work IQ path changed in Settings is tried at once
                    if st.work_iq_path != path0 { start_failed = None; }
                    deleted.extend(gone.iter().cloned());
                    if !settings_ok { continue; }
                    crate::model::reconcile_feeds(&mut cache, &st.ics_feeds);
                    cache.finalize();
                    let _ = crate::model::save_cache(&cache);
                    // the stored copies go here, on the thread that writes them: a download that
                    // was running has finished, so nothing writes them back
                    for id in &gone { crate::feeds::forget(id); }
                }
                Cmd::AddIcs(url, name, color, session) => {
                    if http.is_none() { http = crate::net::WinHttp::new(); }
                    let r = match http.as_mut() { Some(h) => crate::feeds::add(h, &url, &name, &color, &st.ics_feeds), None => Err("net".into()) };
                    if let Ok((f, evs, cal, days)) = &r {
                        st.ics_feeds.push(f.clone());
                        pending_adds.push(f.id.clone());
                        cache.calendars.retain(|c| c.id != cal.id);
                        cache.calendars.push(cal.clone());
                        cache.events.extend(evs.iter().cloned());
                        crate::feeds::note_added(&mut cache, &cal.id, *days);
                        cache.finalize();
                        let _ = crate::model::save_cache(&cache);
                    }
                    out.lock().unwrap().push(Msg::IcsAdded(r.map(Box::new), session));
                    wake();
                }
                Cmd::CheckUpdate => {
                    if http.is_none() { http = crate::net::WinHttp::new(); }
                    // the update check is quick or nothing: 15 s for the whole request
                    let r = match http.as_mut() { Some(h) => { h.deadline = StdDuration::from_secs(15); let r = crate::update::check(h, env!("CARGO_PKG_VERSION")); h.deadline = StdDuration::from_secs(60); r } None => Err("net".into()) };
                    log(&format!("[update] {}", match &r { Ok(u) => format!("latest {} newer {}", u.latest, u.newer), Err(e) => e.clone() }));
                    out.lock().unwrap().push(Msg::Update(r));
                    wake();
                }
                Cmd::Create(path, body, cal, session) => {
                    warm_until = Some(Instant::now() + WARM_AFTER_WRITE);
                    let r = ensure(&mut client, &mut start_failed).and_then(|_| create(client.as_mut().unwrap(), &path, body, &cal));
                    log(&format!("[mcp] create event: {}", match &r { Ok(_) => "ok", Err(e) => e.as_str() }));
                    if let Ok(ev) = &r { cache.events.push(ev.clone()); cache.finalize(); let _ = crate::model::save_cache(&cache); }
                    out.lock().unwrap().push(Msg::Created(r.map(Box::new), session));
                    wake();
                }
                Cmd::Warm => {
                    // 2.0.8: one warm-up stands for all those queued behind it (each opening asks)
                    while let Ok(c) = rx.try_recv() { if !matches!(c, Cmd::Warm) { enqueue(&mut stash, c); } }
                    stash.retain(|c| !matches!(c, Cmd::Warm));
                    if warm_wanted(client.is_some(), visible()) && start_failed.as_ref().map(|(t, _)| t.elapsed() >= START_BACKOFF).unwrap_or(true) {
                        match ensure(&mut client, &mut start_failed) { Ok(()) => log("[mcp] workiq started for the open flyout"), Err(e) => log(&format!("[mcp] warm-up: {e}")) }
                    }
                }
                // 2.0.9: a refresh by hand tries Work IQ again at once
                Cmd::Retry => { start_failed = None; }
                Cmd::Rsvp(id, verb, start, clicked, seq) => {
                    // checked twice right before sending: against the last sync (0 ms, no Work IQ
                    // start for a meeting already known cancelled, moved or gone), then 2.0.16 live
                    // with Exchange (rsvp_check_live, at most LIVE_CHECK), since an answer clicked
                    // mid-sync stops the sync that would have shown a change. Nothing goes to a
                    // cancelled or moved meeting, nothing on an unclear check, and nothing that
                    // waited so long the flyout may free its buttons first
                    let fresh = if clicked.elapsed() > RSVP_QUEUE_LIMIT { Err("rsvp:expired".to_string()) } else { Ok(()) };
                    let r = fresh.and_then(|_| rsvp_check(&cache, &id, start)).and_then(|_| {
                        warm_until = Some(Instant::now() + WARM_AFTER_WRITE);
                        // 2.0.10: a click made after a failed start is the user asking again,
                        // like a refresh: Work IQ is tried again at once (the toast said "try
                        // again"). An answer clicked before that start failed, queued behind
                        // it, still gets its error at once (2.0.8)
                        if start_failed.as_ref().map(|(t, _)| clicked > *t).unwrap_or(false) { start_failed = None; }
                        // 2.0.9: a Work IQ that did not start sent nothing, and the UI says so
                        ensure(&mut client, &mut start_failed).map_err(|e| { log(&format!("[mcp] workiq not started: {e}")); "rsvp:no-start".to_string() })
                            .and_then(|_| rsvp_check_live(client.as_mut().unwrap(), &id, start))
                            .and_then(|_| rsvp(client.as_mut().unwrap(), &id, &verb))
                    });
                    if let Err(e) = &r { if e.starts_with("rsvp:") { log(&format!("[mcp] answer not sent: {e}")); } }
                    out.lock().unwrap().push(Msg::RsvpDone(id, verb, seq, r));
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


    /// 2.0.7 probe, not a check: click-to-answer times with the Work IQ child closed, warmed
    /// by an open just before, and running. FLASHCAL_WORKIQ_PATH names the Work IQ to start (a
    /// fake one that speaks the same protocol gives repeatable times). Run alone:
    /// cargo test --features proof r207_probe -- --ignored --nocapture
    #[test]
    #[ignore]
    fn r207_probe_click_to_answer() {
        use std::sync::{Arc, Mutex};
        let out: Arc<Mutex<Vec<Msg>>> = Arc::new(Mutex::new(vec![]));
        let answered = |t0: Instant| -> u128 {
            loop {
                if out.lock().unwrap().drain(..).any(|m| matches!(m, Msg::RsvpDone(..))) { return t0.elapsed().as_millis(); }
                assert!(t0.elapsed() < StdDuration::from_secs(90), "no answer");
                std::thread::sleep(StdDuration::from_millis(5));
            }
        };
        let click = |tx: &Sender<Cmd>| { let t0 = Instant::now(); tx.send(Cmd::Rsvp("probe".into(), "accept".into(), 0, Instant::now(), 1)).unwrap(); t0 };
        UI_VISIBLE.store(true, std::sync::atomic::Ordering::SeqCst);
        let (mut closed, mut running, mut open3, mut open1, mut open0) = (vec![], vec![], vec![], vec![], vec![]);
        for _ in 0..5 {
            let tx = spawn_worker(Settings::default(), Cache::default(), out.clone(), || {});
            closed.push(answered(click(&tx)));
            running.push(answered(click(&tx)));
            let tx = spawn_worker(Settings::default(), Cache::default(), out.clone(), || {});
            tx.send(Cmd::Warm).unwrap();
            std::thread::sleep(StdDuration::from_secs(3));
            open3.push(answered(click(&tx)));
            let tx = spawn_worker(Settings::default(), Cache::default(), out.clone(), || {});
            tx.send(Cmd::Warm).unwrap();
            std::thread::sleep(StdDuration::from_secs(1));
            open1.push(answered(click(&tx)));
            let tx = spawn_worker(Settings::default(), Cache::default(), out.clone(), || {});
            tx.send(Cmd::Warm).unwrap();
            open0.push(answered(click(&tx)));
        }
        let med = |v: &mut Vec<u128>| { v.sort(); v[v.len() / 2] };
        eprintln!("click to answer, median of 5 (ms): child closed (2.0.6 after reopening) {}, child running {}, opened 3 s before the click (2.0.7) {}, 1 s before {}, clicked at once after opening {}",
            med(&mut closed), med(&mut running), med(&mut open3), med(&mut open1), med(&mut open0));
    }

    #[test]
    fn r207_a_warm_up_starts_workiq_only_when_closed_and_on_screen() {
        assert!(warm_wanted(false, true), "closed, flyout open: start it now");
        assert!(!warm_wanted(true, true), "already running: nothing to do");
        assert!(!warm_wanted(false, false), "hidden again before the worker got to it: stay closed");
    }

    #[test]
    fn workiq_stays_warm_only_while_the_user_can_act() {
        let now = Instant::now();
        assert!(keep_child(true, None, now), "flyout on screen: warm for a click");
        assert!(!keep_child(false, None, now), "hidden, nothing written: closed after the sync");
        assert!(keep_child(false, Some(now + StdDuration::from_secs(30)), now), "hidden right after an RSVP or a new event");
        assert!(!keep_child(false, Some(now), now), "the warm time is over");
        assert!(!keep_child(false, Some(now - StdDuration::from_secs(1)), now));
        assert_eq!(WARM_AFTER_WRITE, StdDuration::from_secs(90));
    }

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

    // ---- 2.0.4 (strict maintainer review) ----

    fn two_events_and_answers(first: Value, others: Value) -> (Cache, Fake, NaiveDate) {
        let today = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
        let cur = cur_cache(today);
        let f = Fake::new(move |u, _| {
            if u.starts_with("/me/calendars?") { return ok(json!({"value": [{"id": "cal1", "name": "Calendar", "isDefaultCalendar": true}]})); }
            if u.starts_with("/me/outlook/") { return ok(json!({"value": []})); }
            let first_window = u.contains(&format!("startDateTime={}", enc(&Local.from_local_datetime(&(today - Duration::days(1)).and_hms_opt(0, 0, 0).unwrap()).earliest().unwrap().with_timezone(&Utc).format("%Y-%m-%dT%H:%M:%SZ").to_string())));
            if first_window { first.clone() } else { others.clone() }
        });
        (cur, f, today)
    }

    #[test]
    fn bug11_item_without_status_or_value_never_wipes_a_week() {
        // no statusCode at all, and a 200 whose data has no `value` array
        for (first, others) in [(json!({}), json!({})), (json!({"statusCode": 200, "data": {"error": {"code": "x"}}}), json!({"statusCode": 200, "data": {"error": {"code": "x"}}}))] {
            let (cur, mut f, today) = two_events_and_answers(first, others);
            let r = sync_on(&mut f, &cur, &Settings::default(), false, today);
            match r {
                Ok(out) => {
                    let ids: Vec<&str> = out.events.iter().map(|e| e.id.as_str()).collect();
                    assert!(ids.contains(&"old1") && ids.contains(&"old2"), "cached events of a malformed week must stay: {ids:?}");
                    assert!(out.last_error.is_some(), "a malformed page is reported");
                }
                Err(_) => {} // failing the whole sync also keeps the cache
            }
        }
    }

    #[test]
    fn bug12_fresh_install_runs_the_42_day_sync() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
        let mut f = Fake::new(move |u, _| {
            if u.starts_with("/me/calendars?") { return ok(json!({"value": [{"id": "cal1", "name": "Calendar", "isDefaultCalendar": true}]})); }
            ok(json!({"value": []}))
        });
        let out = sync_on(&mut f, &Cache::default(), &Settings::default(), false, today).unwrap();
        let s = SyncState { last_full: out.last_full_ts(), has_calendars: !out.calendars.is_empty(), full_interval_min: 20 };
        let now = Utc::now().timestamp();
        assert_eq!(plan(Trigger::AfterStartupSync, &s, now), Some(true), "first run: the fast sync must be followed by the full one");
        assert_eq!(plan(Trigger::Timer, &s, now), Some(true), "and the timer keeps asking for it until it ran");
    }

    #[test]
    fn bug13_workiq_errors_are_short_codes_without_bodies() {
        let body = json!({"isError": true, "content": [{"type": "text", "text": "Graph said: SECRET subject 'Board pay review' for /me/events/AAMkSECRET"}]});
        let e = tool_error("fetch", &body);
        assert!(!e.contains("SECRET") && !e.contains("Board") && !e.contains("AAMk"), "{e}");
        assert!(e.contains("fetch"), "{e}");
        let e = rpc_error(&json!({"code": -32000, "message": "subject SECRET leaked"}));
        assert!(!e.contains("SECRET") && e.contains("-32000"), "{e}");
        assert_eq!(client_info()["version"], env!("CARGO_PKG_VERSION"));
        // a partial sync is a code, never French text in an English UI
        let later = ev_json("n2", NaiveDate::from_ymd_opt(2026, 12, 23).unwrap(), 9, 0);
        let (cur, mut f, today) = two_events_and_answers(json!({"statusCode": 500, "error": {"code": "x"}}), ok(json!({"value": [later]})));
        let out = sync_on(&mut f, &cur, &Settings::default(), false, today).unwrap();
        assert!(out.last_error.as_deref().map(|e| e.starts_with("workiq:")).unwrap_or(false), "{:?}", out.last_error);
    }

    #[test]
    fn bug14_workiq_links_go_through_the_meeting_link_rules() {
        let mut v = ev_json("a", NaiveDate::from_ymd_opt(2026, 12, 16).unwrap(), 10, 0);
        let cases = [
            ("https://teams.microsoft.com.evil.example/l/meetup-join/19%3ameeting_x%40thread.v2/0", None),
            ("https://teams.microsoft.com@evil.example/l/meetup-join/x", None),
            ("https://phish.example/login", None),
            ("https://teams.microsoft.com/l/meetup-join/19%3ameeting_abc%40thread.v2/0?context=%7b%7d", Some("msteams:/l/meetup-join/19%3ameeting_abc%40thread.v2/0?context=%7b%7d")),
        ];
        for (join, deep) in cases {
            v["onlineMeeting"] = json!({"joinUrl": join});
            v["webLink"] = json!("file:///C:/Windows/System32/calc.exe");
            let e = map_event(&v, "cal", &HashMap::new()).unwrap();
            assert_eq!(e.teams_deep_link.as_deref(), deep, "{join}");
            assert_eq!(e.join_url.is_some(), deep.is_some(), "{join} -> {:?}", e.join_url);
            assert!(e.web_link.is_none(), "file: webLink refused");
        }
        v["webLink"] = json!("https://outlook.office365.com/owa/?itemid=AAMk&exvsurl=1&path=/calendar/item");
        assert!(map_event(&v, "cal", &HashMap::new()).unwrap().web_link.is_some(), "Outlook web link kept");
    }

    // ---- 2.0.5 ----

    fn win_start(d: NaiveDate) -> String { enc(&Local.from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap()).earliest().unwrap().with_timezone(&Utc).format("%Y-%m-%dT%H:%M:%SZ").to_string()) }

    #[test]
    fn tek2_a_failed_week_stays_unknown_after_later_syncs() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
        let d = |m: u32, day: u32| NaiveDate::from_ymd_opt(2026, m, day).unwrap();
        let mut cur = Cache::default();
        cur.calendars = vec![Calendar { id: "cal1".into(), name: "Calendar".into(), is_default: true, ..Default::default() }];
        let st = Settings::default();
        let bad = format!("startDateTime={}", win_start(d(12, 23)));
        let mut f = Fake::new(move |u, _| {
            if u.starts_with("/me/calendars?") { return ok(json!({"value": [{"id": "cal1", "name": "Calendar", "isDefaultCalendar": true}]})); }
            if u.starts_with("/me/outlook/") { return ok(json!({"value": []})); }
            if u.contains(&bad) { return json!({"statusCode": 500}); }
            ok(json!({"value": []}))
        });
        // full sync, the week of 23 Dec fails
        let out = sync_on(&mut f, &cur, &st, true, today).unwrap();
        assert!(out.is_covered("cal1", d(12, 17)), "a good week is known");
        assert!(!out.is_covered("cal1", d(12, 24)), "the failed week is not");
        // a later fast sync (15 to 23 Dec) succeeds: 24 Dec is still unknown
        let mut good = Fake::new(move |u, _| {
            if u.starts_with("/me/calendars?") { return ok(json!({"value": [{"id": "cal1", "name": "Calendar", "isDefaultCalendar": true}]})); }
            ok(json!({"value": []}))
        });
        let out2 = sync_on(&mut good, &out, &st, false, today).unwrap();
        assert!(out2.is_covered("cal1", d(12, 22)) && !out2.is_covered("cal1", d(12, 24)) && out2.is_covered("cal1", d(12, 31)));
    }

    #[test]
    fn tek2_a_calendar_no_longer_synced_loses_its_coverage() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
        let mut cur = Cache::default();
        cur.calendars = vec![Calendar { id: "cal1".into(), name: "Calendar".into(), is_default: true, ..Default::default() }];
        cur.add_coverage("old", today - Duration::days(7), today + Duration::days(35));
        cur.add_coverage("ics:aaaa11112222", today - Duration::days(7), today + Duration::days(35));
        let mut f = Fake::new(move |u, _| {
            if u.starts_with("/me/calendars?") { return ok(json!({"value": [{"id": "cal1", "name": "Calendar", "isDefaultCalendar": true}]})); }
            ok(json!({"value": []}))
        });
        let out = sync_on(&mut f, &cur, &Settings::default(), false, today).unwrap();
        assert!(!out.is_covered("old", today), "turned off: its events stop refreshing");
        assert!(out.is_covered("ics:aaaa11112222", today), "ICS coverage is the feeds' business");
        assert!(out.is_covered("cal1", today));
    }

    #[test]
    fn tek2_the_worker_forgets_removed_feeds_and_acknowledges_quit() {
        let f = |id: &str| crate::model::IcsFeed { id: id.into(), ..Default::default() };
        assert_eq!(removed_feeds(&[f("ics:a"), f("ics:b")], &[f("ics:b")]), vec!["ics:a".to_string()]);
        assert!(removed_feeds(&[f("ics:a")], &[f("ics:a"), f("ics:c")]).is_empty());
        let out = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        let tx = spawn_worker(Settings::default(), Cache::default(), out, || {});
        let (atx, arx) = std::sync::mpsc::channel();
        tx.send(Cmd::Quit(Some(atx))).unwrap();
        assert!(arx.recv_timeout(StdDuration::from_secs(2)).is_ok(), "the worker acknowledges quit");
    }

    #[test]
    fn r3_unreadable_settings_never_strip_the_saved_cache() {
        // settings.json could not be read: the worker has defaults (no feed). A settings change
        // and quitting keep the feeds' data in cache.json (it is right again at the next start)
        // (a data folder of its own: failed syncs of other tests save cache.json since 2.0.10)
        let dir = std::env::temp_dir().join(format!("fcr-r3-keep-{}", std::process::id()));
        crate::model::set_test_dir(Some(dir.clone()));
        let mut c = Cache::default();
        c.calendars.push(Calendar { id: "ics:keepr3r3r3r3".into(), provider_id: Some("ics".into()), ..Default::default() });
        c.events.push(Event { id: "e1".into(), calendar_id: Some("ics:keepr3r3r3r3".into()), ..Default::default() });
        crate::model::save_cache(&c).unwrap();
        crate::model::TEST_READ_ONLY.with(|x| x.set(true));
        let tx = spawn_worker(Settings::default(), c, Default::default(), || {});
        crate::model::TEST_READ_ONLY.with(|x| x.set(false));
        let s = Settings { show_declined: true, ..Default::default() };
        tx.send(Cmd::Settings(Box::new(s))).unwrap();
        let (atx, arx) = std::sync::mpsc::channel();
        tx.send(Cmd::Quit(Some(atx))).unwrap();
        arx.recv_timeout(StdDuration::from_secs(2)).unwrap();
        let (saved, _) = crate::model::load_cache();
        crate::model::set_test_dir(None);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(saved.calendars.iter().any(|x| x.id == "ics:keepr3r3r3r3") && saved.events.iter().any(|e| e.id == "e1"), "the feed's data stays in cache.json");
    }

    #[test]
    fn r3_a_settings_snapshot_older_than_an_added_feed_keeps_it() {
        let f = |id: &str| crate::model::IcsFeed { id: id.into(), ..Default::default() };
        // the worker added "ics:new"; the UI sent a change before it heard of it
        let mut st = Settings { ics_feeds: vec![f("ics:a"), f("ics:new")], ..Default::default() };
        let mut pending = vec!["ics:new".to_string()];
        let gone = apply_settings(&mut st, Settings { ics_feeds: vec![f("ics:a")], show_declined: true, ..Default::default() }, &mut pending);
        assert!(gone.is_empty() && st.ics_feeds.iter().any(|x| x.id == "ics:new") && st.show_declined, "an older snapshot is not a deletion");
        // the UI's settings with the feed: from now on, a deletion is a deletion
        let _ = apply_settings(&mut st, Settings { ics_feeds: vec![f("ics:a"), f("ics:new")], ..Default::default() }, &mut pending);
        assert!(pending.is_empty());
        let gone = apply_settings(&mut st, Settings { ics_feeds: vec![f("ics:a")], ..Default::default() }, &mut pending);
        assert_eq!(gone, vec!["ics:new".to_string()]);
    }

    #[test]
    fn r3_a_selected_calendar_the_list_left_out_stays_listed() {
        // the calendar list came back without B (more than 50 calendars, or a gap): B stays,
        // so its dates are waited for and it can still be turned off
        let today = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        let mut cur = Cache::default();
        cur.calendars = vec![Calendar { id: "a".into(), is_default: true, ..Default::default() }, Calendar { id: "b".into(), name: "B".into(), ..Default::default() }, Calendar { id: "c".into(), ..Default::default() }];
        let st = Settings { enabled_calendar_ids: vec!["a".into(), "b".into(), "d".into()], ..Default::default() };
        let mut f = Fake::new(|u, _| {
            if u.starts_with("/me/calendars?") { return ok(json!({"value": [{"id": "n", "name": "N", "isDefaultCalendar": true}]})); }
            ok(json!({"value": []}))
        });
        let out = sync_on(&mut f, &cur, &st, false, today).unwrap();
        assert!(out.calendars.iter().any(|c| c.id == "b" && c.name == "B"), "selected: kept");
        assert!(out.calendars.iter().any(|c| c.id == "d"), "selected but never listed: shown, so it can be turned off");
        assert!(!out.calendars.iter().any(|c| c.id == "c"), "not selected: the list decides");
        assert_eq!(out.calendars.iter().filter(|c| c.is_default).map(|c| c.id.as_str()).collect::<Vec<_>>(), vec!["n"], "one default: the list's");
    }

    #[test]
    fn l205_after_the_default_calendar_changes_its_meetings_are_filed_under_the_new_one() {
        // the cache says "a" is the default; Outlook now says "n". /me/calendarView answers with
        // the new default's meetings: they belong to "n", and only "n" is known for those dates
        let today = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        let mut cur = Cache::default();
        cur.calendars = vec![Calendar { id: "a".into(), is_default: true, ..Default::default() }];
        let mut f = Fake::new(move |u, _| {
            if u.starts_with("/me/calendars?") { return ok(json!({"value": [{"id": "n", "name": "N", "isDefaultCalendar": true}, {"id": "a", "name": "A"}]})); }
            if u.starts_with("/me/outlook/") { return ok(json!({"value": []})); }
            if u.starts_with("/me/calendarView?") && u.contains(&win_start(today - Duration::days(1))) { return ok(json!({"value": [ev_json("m1", today, 10, 0)]})); }
            ok(json!({"value": []}))
        });
        let out = sync_on(&mut f, &cur, &Settings::default(), false, today).unwrap();
        let m1 = out.events.iter().find(|e| e.id == "m1").expect("the meeting");
        assert_eq!(m1.calendar_id.as_deref(), Some("n"), "filed under the new default");
        assert!(out.is_covered("n", today) && !out.is_covered("a", today), "only the calendar that answered is known");
    }


    #[test]
    fn l205_a_literal_default_in_the_calendar_choice_is_the_default_calendar() {
        // "default" (the alias for "the default calendar" kept in a saved choice) is asked once
        // through /me/calendarView and filed under the default's id, never /me/calendars/default
        let today = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        let mut cur = Cache::default();
        cur.calendars = vec![Calendar { id: "a".into(), is_default: true, ..Default::default() }];
        let urls = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
        let seen = urls.clone();
        let mut f = Fake::new(move |u, _| {
            seen.borrow_mut().push(u.to_string());
            if u.starts_with("/me/calendars?") { return ok(json!({"value": [{"id": "a", "name": "A", "isDefaultCalendar": true}]})); }
            if u.starts_with("/me/outlook/") { return ok(json!({"value": []})); }
            if u.starts_with("/me/calendarView?") && u.contains(&win_start(today - Duration::days(1))) { return ok(json!({"value": [ev_json("m1", today, 10, 0)]})); }
            if u.starts_with("/me/calendarView?") { return ok(json!({"value": []})); }
            json!({"statusCode": 404})
        });
        let st = Settings { enabled_calendar_ids: vec!["a".into(), "default".into()], ..Default::default() };
        let out = sync_on(&mut f, &cur, &st, false, today).unwrap();
        let urls = urls.borrow();
        assert!(!urls.iter().any(|u| u.contains("/me/calendars/default")), "{urls:?}");
        assert_eq!(urls.iter().filter(|u| u.starts_with("/me/calendarView?")).count(), 2, "one request per window: {urls:?}");
        assert_eq!(out.events.iter().find(|e| e.id == "m1").and_then(|e| e.calendar_id.as_deref()), Some("a"));
        assert!(out.last_error.is_none() && out.is_covered("a", today));
    }

    // ---- 2.0.8 -------------------------------------------------------------------------------

    /// A Work IQ that starts and never answers: findstr waits on its input and prints nothing
    /// (no request line holds its pattern). Killed with the client, like the real child.
    /// Work IQ starts per exe path (each test names its fake its own way)
    pub(crate) static STARTS: std::sync::Mutex<Option<HashMap<String, usize>>> = std::sync::Mutex::new(None);
    pub(crate) fn silent_workiq() -> Settings { Settings { work_iq_path: Some(r"C:\Windows\System32\findstr.exe".into()), ..Default::default() } }

    fn ev208(id: &str, start: &str, cancelled: bool) -> Event {
        let mut e = Event { id: id.into(), start_utc: start.into(), end_utc: start.into(), is_cancelled: cancelled, response_status: Some("notResponded".into()), ..Default::default() };
        e.finalize();
        e
    }
    fn ts(s: &str) -> i64 { chrono::DateTime::parse_from_rfc3339(s).unwrap().timestamp() }

    #[test]
    fn r208_an_answer_goes_only_to_the_meeting_its_button_was_drawn_for() {
        let mut c = Cache::default();
        c.events = vec![ev208("M", "2026-12-16T10:30:00Z", false), ev208("C", "2026-12-16T11:00:00Z", true), ev208("K", "2026-12-16T12:00:00Z", false)];
        assert_eq!(rsvp_check(&c, "K", ts("2026-12-16T12:00:00Z")), Ok(()), "same meeting, same start: sent");
        assert_eq!(rsvp_check(&c, "M", ts("2026-12-16T10:00:00Z")), Err("rsvp:moved".into()), "drawn at 10:00, now at 10:30");
        assert_eq!(rsvp_check(&c, "C", ts("2026-12-16T11:00:00Z")), Err("rsvp:cancelled".into()));
        assert_eq!(rsvp_check(&c, "G", ts("2026-12-16T09:00:00Z")), Err("rsvp:gone".into()), "no longer in the calendar");
        assert_eq!(rsvp_check(&c, "", 0), Err("rsvp:gone".into()));
    }

    #[test]
    fn r208_an_answer_that_waited_too_long_in_the_queue_is_not_sent() {
        let mut c = Cache::default();
        c.events = vec![ev208("K", "2026-12-16T12:00:00Z", false)];
        let out: std::sync::Arc<std::sync::Mutex<Vec<Msg>>> = Default::default();
        let tx = spawn_worker(silent_workiq(), c, out.clone(), || {});
        let clicked = Instant::now() - RSVP_QUEUE_LIMIT - StdDuration::from_secs(1);
        tx.send(Cmd::Rsvp("K".into(), "accept".into(), ts("2026-12-16T12:00:00Z"), clicked, 1)).unwrap();
        let t0 = Instant::now();
        let mut got = None;
        while got.is_none() && t0.elapsed() < StdDuration::from_secs(5) {
            got = out.lock().unwrap().drain(..).find_map(|m| match m { Msg::RsvpDone(_, _, _, r) => Some(r), _ => None });
            std::thread::sleep(StdDuration::from_millis(10));
        }
        let _ = tx.send(Cmd::Quit(None));
        assert_eq!(got, Some(Err("rsvp:expired".into())), "dropped at once, Work IQ not started");
    }

    #[test]
    fn r208_a_work_iq_that_hangs_at_start_is_not_started_again_for_each_queued_request() {
        // reproduced in the 2.0.7 review: three openings while Work IQ hung at start queued three
        // 45 s starts, and the answer clicked after them failed after 180 s. Here a start times
        // out after 1 s: the warm-ups queued behind a failed start and the answer behind them
        // must not pay one start each.
        let exe = r"C:\Windows\System32\..\System32\findstr.exe".to_string();
        let st = Settings { work_iq_path: Some(exe.clone()), ..Default::default() };
        let mut c = Cache::default();
        c.events = vec![ev208("K", "2026-12-16T12:00:00Z", false)];
        UI_VISIBLE.store(true, std::sync::atomic::Ordering::SeqCst);
        let out: std::sync::Arc<std::sync::Mutex<Vec<Msg>>> = Default::default();
        let tx = spawn_worker(st, c, out.clone(), || {});
        for _ in 0..3 { tx.send(Cmd::Warm).unwrap(); }
        let t0 = Instant::now();
        tx.send(Cmd::Rsvp("K".into(), "accept".into(), ts("2026-12-16T12:00:00Z"), t0, 1)).unwrap();
        let mut got = None;
        while got.is_none() && t0.elapsed() < StdDuration::from_secs(10) {
            got = out.lock().unwrap().drain(..).find_map(|m| match m { Msg::RsvpDone(_, _, _, r) => Some(r), _ => None });
            std::thread::sleep(StdDuration::from_millis(10));
        }
        let _ = tx.send(Cmd::Quit(None));
        let starts = STARTS.lock().unwrap().get_or_insert_with(HashMap::new).get(&exe).copied().unwrap_or(0);
        assert!(matches!(got, Some(Err(_))), "the answer fails with the start's error: {got:?}");
        assert_eq!(starts, 1, "one start for the three warm-ups and the answer queued behind it");
    }

    #[test]
    fn r208_the_worker_rechecks_a_queued_answer_against_its_last_sync_before_sending() {
        // the worker's cache is what the sync before it left: a cancelled and a moved meeting.
        // Before 2.0.8 it started Work IQ and sent them (here: a Work IQ that never answers, so
        // nothing comes back for 45 s); now it refuses at once, without starting Work IQ.
        let mut c = Cache::default();
        c.events = vec![ev208("M", "2026-12-16T10:30:00Z", false), ev208("C", "2026-12-16T11:00:00Z", true)];
        let out: std::sync::Arc<std::sync::Mutex<Vec<Msg>>> = Default::default();
        let tx = spawn_worker(silent_workiq(), c, out.clone(), || {});
        tx.send(Cmd::Rsvp("C".into(), "accept".into(), ts("2026-12-16T11:00:00Z"), Instant::now(), 1)).unwrap();
        tx.send(Cmd::Rsvp("M".into(), "decline".into(), ts("2026-12-16T10:00:00Z"), Instant::now(), 1)).unwrap();
        tx.send(Cmd::Rsvp("G".into(), "accept".into(), ts("2026-12-16T09:00:00Z"), Instant::now(), 1)).unwrap();
        let t0 = Instant::now();
        let mut got: Vec<(String, Result<(), String>)> = vec![];
        while got.len() < 3 && t0.elapsed() < StdDuration::from_secs(5) {
            for m in out.lock().unwrap().drain(..) { if let Msg::RsvpDone(id, _, _, r) = m { got.push((id, r)); } }
            std::thread::sleep(StdDuration::from_millis(10));
        }
        let _ = tx.send(Cmd::Quit(None));
        assert_eq!(got, vec![("C".into(), Err("rsvp:cancelled".into())), ("M".into(), Err("rsvp:moved".into())), ("G".into(), Err("rsvp:gone".into()))], "refused at once, in order");
    }

    // ---- 2.0.9 -------------------------------------------------------------------------------

    #[test]
    fn r209_a_meeting_missing_after_a_partial_sync_is_unchecked_not_gone() {
        // 2.0.8 review: a meeting moved into a week that failed to sync vanishes from the cache
        // like a removed one, and the toast said "cancelled or removed". When the last Work IQ
        // sync missed weeks, nobody knows: the calendar could not be checked.
        let mut c = Cache::default();
        c.events = vec![ev208("K", "2026-12-16T12:00:00Z", false)];
        c.last_error = Some("workiq:pages:1".into());
        assert_eq!(rsvp_check(&c, "G", ts("2026-12-16T09:00:00Z")), Err("rsvp:unchecked".into()), "a week failed: may be there");
        assert_eq!(rsvp_check(&c, "K", ts("2026-12-16T12:00:00Z")), Ok(()), "a meeting that is there is still answered");
        // an ICS feed error says nothing about the Outlook calendar
        c.last_error = Some("Team (example.com): ics:http:500".into());
        assert_eq!(rsvp_check(&c, "G", ts("2026-12-16T09:00:00Z")), Err("rsvp:gone".into()));
        c.last_error = Some("Team (example.com): ics:http:500 | workiq:pages:2".into());
        assert_eq!(rsvp_check(&c, "G", ts("2026-12-16T09:00:00Z")), Err("rsvp:unchecked".into()));
        c.last_error = None;
        assert_eq!(rsvp_check(&c, "G", ts("2026-12-16T09:00:00Z")), Err("rsvp:gone".into()), "a clean sync: moved out of the window or removed");
    }

    /// Syncs on a worker whose Work IQ start times out (1 s): the number of starts of `exe`
    fn starts_of(exe: &str) -> usize { STARTS.lock().unwrap().get_or_insert_with(HashMap::new).get(exe).copied().unwrap_or(0) }
    fn sync_fails(tx: &Sender<Cmd>, out: &std::sync::Arc<std::sync::Mutex<Vec<Msg>>>) {
        tx.send(Cmd::Sync(false)).unwrap();
        let t0 = Instant::now();
        while t0.elapsed() < StdDuration::from_secs(10) {
            if out.lock().unwrap().drain(..).any(|m| matches!(m, Msg::Failed(_))) { return; }
            std::thread::sleep(StdDuration::from_millis(10));
        }
        panic!("no sync result");
    }

    #[test]
    fn r209_a_new_work_iq_path_is_tried_at_once_after_a_failed_start() {
        // 2.0.8 review: after a failed start, the 60 s back-off also refused the path the user
        // just fixed in Settings
        let (a, b) = (r"C:\Windows\System32\..\System32\.\findstr.exe", r"C:\Windows\.\System32\findstr.exe");
        let out: std::sync::Arc<std::sync::Mutex<Vec<Msg>>> = Default::default();
        let tx = spawn_worker(Settings { work_iq_path: Some(a.into()), ..Default::default() }, Cache::default(), out.clone(), || {});
        sync_fails(&tx, &out);
        assert!(starts_of(a) >= 1);
        tx.send(Cmd::Settings(Box::new(Settings { work_iq_path: Some(b.into()), ..Default::default() }))).unwrap();
        sync_fails(&tx, &out);
        let _ = tx.send(Cmd::Quit(None));
        assert!(starts_of(b) >= 1, "the new path was started");
    }

    #[test]
    fn r209_a_refresh_by_hand_tries_work_iq_again_after_a_failed_start() {
        let a = r"C:\Windows\..\Windows\System32\findstr.exe";
        let out: std::sync::Arc<std::sync::Mutex<Vec<Msg>>> = Default::default();
        let tx = spawn_worker(Settings { work_iq_path: Some(a.into()), ..Default::default() }, Cache::default(), out.clone(), || {});
        sync_fails(&tx, &out);
        let first = starts_of(a);
        sync_fails(&tx, &out);
        assert_eq!(starts_of(a), first, "a timer sync inside the back-off does not start it");
        tx.send(Cmd::Retry).unwrap();
        sync_fails(&tx, &out);
        let _ = tx.send(Cmd::Quit(None));
        assert!(starts_of(a) > first, "a refresh by hand does");
    }

    #[test]
    fn r209_an_answer_whose_work_iq_did_not_start_says_it_was_not_sent() {
        // a start that failed sends nothing: the UI can say "not sent" (other Work IQ errors
        // may come after the answer went out, and keep their code)
        let mut c = Cache::default();
        c.events = vec![ev208("K", "2026-12-16T12:00:00Z", false)];
        let out: std::sync::Arc<std::sync::Mutex<Vec<Msg>>> = Default::default();
        let tx = spawn_worker(silent_workiq(), c, out.clone(), || {});
        tx.send(Cmd::Rsvp("K".into(), "accept".into(), ts("2026-12-16T12:00:00Z"), Instant::now(), 1)).unwrap();
        let t0 = Instant::now();
        let mut got = None;
        while got.is_none() && t0.elapsed() < StdDuration::from_secs(10) {
            got = out.lock().unwrap().drain(..).find_map(|m| match m { Msg::RsvpDone(_, _, _, r) => Some(r), _ => None });
            std::thread::sleep(StdDuration::from_millis(10));
        }
        let _ = tx.send(Cmd::Quit(None));
        assert_eq!(got, Some(Err("rsvp:no-start".into())));
    }

    #[test]
    fn r210_an_answer_click_tries_work_iq_again_after_a_failed_start() {
        // 2.0.9 review: the toast said "try again", but a second click inside the 60 s back-off
        // failed at once without trying. A click is the user asking: it lifts the back-off.
        let a = r"C:\Windows\System32\.\.\findstr.exe";
        let mut c = Cache::default();
        c.events = vec![ev208("K", "2026-12-16T12:00:00Z", false)];
        let out: std::sync::Arc<std::sync::Mutex<Vec<Msg>>> = Default::default();
        let tx = spawn_worker(Settings { work_iq_path: Some(a.into()), ..Default::default() }, c, out.clone(), || {});
        sync_fails(&tx, &out);
        let first = starts_of(a);
        tx.send(Cmd::Rsvp("K".into(), "accept".into(), ts("2026-12-16T12:00:00Z"), Instant::now(), 1)).unwrap();
        let t0 = Instant::now();
        let mut got = None;
        while got.is_none() && t0.elapsed() < StdDuration::from_secs(10) {
            got = out.lock().unwrap().drain(..).find_map(|m| match m { Msg::RsvpDone(_, _, _, r) => Some(r), _ => None });
            std::thread::sleep(StdDuration::from_millis(10));
        }
        let _ = tx.send(Cmd::Quit(None));
        assert_eq!(got, Some(Err("rsvp:no-start".into())), "still nothing sent when it fails again");
        assert!(starts_of(a) > first, "the click started Work IQ again");
    }

    /// A Work IQ that answers: a .cmd that runs a small PowerShell MCP server (one calendar,
    /// one meeting today at 10:00). A file named `fail` next to it makes it fail at once: a new
    /// start exits before answering, a running child exits at its next request
    fn answering_workiq(dir: &std::path::Path) -> String {
        std::fs::create_dir_all(dir).unwrap();
        let _ = std::fs::remove_file(dir.join("fail"));
        std::fs::write(dir.join("fake.cmd"), "@echo off\r\nif exist \"%~dp0fail\" exit /b 1\r\nset FAKE_DIR=%~dp0\r\npowershell.exe -NoProfile -NonInteractive -Command \"iex ([IO.File]::ReadAllText($env:FAKE_DIR + 'fake.ps1'))\"\r\n").unwrap();
        std::fs::write(dir.join("fake.ps1"), r#"
$out = [Console]::Out
$day = (Get-Date).Date
function Ev($id, $h) {
  $s = $day.AddHours($h).ToUniversalTime(); $e = $s.AddMinutes(30)
  @{ id = $id; subject = "Meeting $id"; start = @{ dateTime = $s.ToString('yyyy-MM-ddTHH:mm:ss.0000000'); timeZone = 'UTC' }; end = @{ dateTime = $e.ToString('yyyy-MM-ddTHH:mm:ss.0000000'); timeZone = 'UTC' } }
}
while ($null -ne ($line = [Console]::In.ReadLine())) {
  $m = $line | ConvertFrom-Json
  if ($null -eq $m.id) { continue }
  # a child kept warm (another test can leave the flyout "visible") stops answering too
  if (Test-Path ($env:FAKE_DIR + 'fail')) { exit 1 }
  $r = @{}
  if ($m.method -eq 'initialize') { $r = @{ protocolVersion = '2024-11-05'; capabilities = @{}; serverInfo = @{ name = 'fake' } } }
  elseif ($m.method -eq 'tools/list') { $r = @{ tools = @(@{ name = 'fetch' }) } }
  elseif ($m.method -eq 'tools/call') {
    $res = @()
    foreach ($u in $m.params.arguments.entityUrls) {
      if ($u -like '/me/calendars?*') { $d = @{ value = @(@{ id = 'cal1'; name = 'Calendar'; isDefaultCalendar = $true }) } }
      elseif ($u -like '*calendarView*') { $d = @{ value = @((Ev 'e1' 10)) } }
      elseif ($u -like '/me/events/e1`?*') { $d = Ev 'e1' 10; $d.isCancelled = $false }
      elseif ($u -like '/me/events/*') { $res += @{ statusCode = 404; error = @{ code = 'ErrorItemNotFound' } }; continue }
      else { $d = @{ value = @() } }
      $res += @{ statusCode = 200; data = $d }
    }
    $r = @{ structuredContent = @{ results = $res } }
  }
  $out.WriteLine((@{ jsonrpc = '2.0'; id = $m.id; result = $r } | ConvertTo-Json -Depth 20 -Compress)); $out.Flush()
}
"#).unwrap();
        dir.join("fake.cmd").to_string_lossy().to_string()
    }
    /// Sends a sync and waits for its result: Ok after Synced, Err(code) after Failed
    fn sync_result(tx: &Sender<Cmd>, out: &std::sync::Arc<std::sync::Mutex<Vec<Msg>>>) -> Result<(), String> {
        tx.send(Cmd::Sync(false)).unwrap();
        let t0 = Instant::now();
        while t0.elapsed() < StdDuration::from_secs(90) {
            for m in out.lock().unwrap().drain(..) {
                match m { Msg::Synced(..) => return Ok(()), Msg::Failed(e) => return Err(e), _ => {} }
            }
            std::thread::sleep(StdDuration::from_millis(20));
        }
        panic!("no sync result");
    }

    #[test]
    fn r216_the_answering_work_iq_serves_the_live_check() {
        // 2.0.16: e1 as listed (the check passes), any other id gone
        let dir = std::env::temp_dir().join(format!("fcr-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut m = Mcp::start(&answering_workiq(&dir)).expect("the fake starts");
        // e1: today 10:00 local, as the fake lists it
        let start = chrono::Local.from_local_datetime(&chrono::Local::now().date_naive().and_hms_opt(10, 0, 0).unwrap()).single().unwrap().timestamp();
        assert_eq!(rsvp_check_live(&mut m, "e1", start), Ok(()));
        assert_eq!(rsvp_check_live(&mut m, "e2", start), Err("rsvp:gone".into()));
        drop(m);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn r210_a_failed_sync_is_saved_so_the_palette_never_reads_it_as_free_time() {
        // 2.0.10 review B1: a failed sync was never written to cache.json, so --cmdpal-json
        // (it reads only the file) answered "ok" with free slots after the failure
        let dir = std::env::temp_dir().join(format!("fcr-b1-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::model::set_test_dir(Some(dir.join("data")));
        let exe = answering_workiq(&dir.join("wiq"));
        let out: std::sync::Arc<std::sync::Mutex<Vec<Msg>>> = Default::default();
        let tx = spawn_worker(Settings { work_iq_path: Some(exe), language: "en".into(), ..Default::default() }, Cache::default(), out.clone(), || {});
        let answer = || -> Value { serde_json::from_str(&crate::cmdpal::json_from_disk(chrono::Local::now())).unwrap() };

        assert_eq!(sync_result(&tx, &out), Ok(()), "the fake Work IQ answers");
        let v = answer();
        assert_eq!(v["syncStatus"], "ok", "{v}");
        let (good, _) = crate::model::load_cache();

        std::fs::write(dir.join("wiq").join("fail"), "").unwrap();
        assert!(sync_result(&tx, &out).is_err(), "the next start fails");
        let v = answer();
        assert_eq!(v["syncStatus"], "failed", "a failed sync is never ok: {v}");
        assert_eq!(v["freeSlotsText"], "", "{v}");
        assert_ne!(v["freeSlotsRefusalReason"], "", "{v}");
        // the failure is saved; the data of the last good sync stays as it was
        let (bad, _) = crate::model::load_cache();
        assert!(bad.last_error.is_some() && bad.sync_failed, "{:?}", bad.last_error);
        assert_eq!(bad.synced_at_utc, good.synced_at_utc, "the time of the last good sync is kept");
        assert_eq!(bad.events.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), good.events.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), "no event lost");
        assert_eq!(bad.coverage, good.coverage, "the dates known stay known");

        // the next good sync clears it
        std::fs::remove_file(dir.join("wiq").join("fail")).unwrap();
        tx.send(Cmd::Retry).unwrap();
        assert_eq!(sync_result(&tx, &out), Ok(()));
        let v = answer();
        assert_eq!(v["syncStatus"], "ok", "{v}");
        let (again, _) = crate::model::load_cache();
        assert!(again.last_error.is_none() && !again.sync_failed);
        let (atx, arx) = std::sync::mpsc::channel();
        tx.send(Cmd::Quit(Some(atx))).unwrap();
        let _ = arx.recv_timeout(StdDuration::from_secs(5));
        crate::model::set_test_dir(None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn r210_a_refused_answer_is_never_answer_sent() {
        // 2.0.9 review: call() lets an isError reply with per-item results through (for batched
        // fetches); for an answer, any refused item or status means it was not confirmed
        let refused = [
            json!({"isError": true, "structuredContent": {"results": [{"statusCode": 403, "error": {"code": "ErrorAccessDenied"}}]}}),
            json!({"isError": true, "structuredContent": {"results": [{"statusCode": 202}]}}),
            json!({"structuredContent": {"statusCode": 400}}),
            json!({"structuredContent": {"status": 404}}),
            json!({"structuredContent": {"results": [{"statusCode": 202}, {"statusCode": 500}]}}),
        ];
        for r in refused { assert!(answer_reply(&r).is_err(), "{r}"); }
        let sent = [
            json!({"structuredContent": {"results": [{"statusCode": 202}]}}),
            json!({"structuredContent": {"statusCode": 202}}),
            json!({"content": [{"type": "text", "text": "Action completed"}]}),
        ];
        for r in sent { assert_eq!(answer_reply(&r), Ok(()), "{r}"); }
        // a short code only: the reply's text never reaches the UI or the log
        let e = answer_reply(&json!({"isError": true, "structuredContent": {"results": [{"statusCode": 403, "error": {"message": "Mailbox of someone@example.com"}}]}})).unwrap_err();
        assert!(e.starts_with("workiq:") && !e.contains('@'), "{e}");
    }

    #[test]
    fn n14_a_refused_answer_in_any_shape_is_never_answer_sent() {
        // 2.0.13 review question: can a refused do_action reply with isError and per-item
        // statuses read as sent? No: isError fails whatever the items say (kept here)...
        for r in [
            json!({"isError": true, "structuredContent": {"results": [{"statusCode": 202}, {"statusCode": 202}]}}),
            json!({"isError": true, "structuredContent": {"statusCode": 202, "results": [{"statusCode": 200}]}}),
        ] { assert!(answer_reply(&r).is_err(), "{r}"); }
        // ...but a refusal without isError passed when its status was text, when an item carried
        // only an error, or when the reply came back as JSON text
        let refused = [
            json!({"structuredContent": {"results": [{"statusCode": "403"}]}}),
            json!({"structuredContent": {"status": "500"}}),
            json!({"structuredContent": {"results": [{"error": {"code": "ErrorAccessDenied"}}]}}),
            json!({"content": [{"type": "text", "text": "{\"statusCode\":403,\"error\":{\"code\":\"ErrorAccessDenied\"}}"}]}),
            json!({"content": [{"type": "text", "text": "{\"results\":[{\"statusCode\":409}]}"}]}),
        ];
        for r in refused { assert!(answer_reply(&r).is_err(), "{r}"); }
        let sent = [
            json!({"structuredContent": {"results": [{"statusCode": "202"}]}}),
            json!({"structuredContent": {"results": [{"statusCode": 202, "error": null}]}}),
            json!({"content": [{"type": "text", "text": "{\"statusCode\":202}"}]}),
            json!({"content": [{"type": "text", "text": "Action completed"}]}),
        ];
        for r in sent { assert_eq!(answer_reply(&r), Ok(()), "{r}"); }
    }

    mod perf;
}
