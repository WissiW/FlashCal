// Perf pack: lazy tool list, batched fetches, user actions ahead of syncs, the live check
// before an answer.
// Child of mcp::tests (its helpers: Fake, ok, ev_json, ts, ev208).
use super::*;

/// A scripted Work IQ: a .cmd running a PowerShell MCP server that logs each request
/// ("initialize", "tools/list", "tools/call:<tool>") to log.txt before answering.
/// `unknown`: "" answers at once; "rpc" refuses tools/call with a JSON-RPC "Unknown tool" error
/// until a tools/list was asked; "32601" the same with a bare -32601; "iserror" with an isError
/// reply. `pages`: calendarView pages per window (page k links to k+1). `delay_ms`: each
/// tools/call fetch waits this long. Each first page holds the meeting K today at 10:00.
pub(super) fn scripted_workiq(dir: &std::path::Path, unknown: &str, pages: u32, delay_ms: u32) -> String {
    std::fs::create_dir_all(dir).unwrap();
    let _ = std::fs::remove_file(dir.join("log.txt"));
    std::fs::write(dir.join("fake.cmd"), "@echo off\r\nset FAKE_DIR=%~dp0\r\npowershell.exe -NoProfile -NonInteractive -Command \"iex ([IO.File]::ReadAllText($env:FAKE_DIR + 'fake.ps1'))\"\r\n").unwrap();
    let ps = r#"
$out = [Console]::Out
$log = $env:FAKE_DIR + 'log.txt'
$unknown = '@UNKNOWN@'; $pages = @PAGES@; $delay = @DELAY@
$listed = $false
$day = (Get-Date).Date
function Ev($id, $h) {
  $s = $day.AddHours($h).ToUniversalTime(); $e = $s.AddMinutes(30)
  @{ id = $id; subject = "Meeting $id"; start = @{ dateTime = $s.ToString('yyyy-MM-ddTHH:mm:ss.0000000'); timeZone = 'UTC' }; end = @{ dateTime = $e.ToString('yyyy-MM-ddTHH:mm:ss.0000000'); timeZone = 'UTC' } }
}
while ($null -ne ($line = [Console]::In.ReadLine())) {
  $m = $line | ConvertFrom-Json
  if ($null -eq $m.id) { continue }
  $tag = $m.method
  if ($m.method -eq 'tools/call') { $tag = 'tools/call:' + $m.params.name }
  $urls = @($m.params.arguments.entityUrls)
  if ($tag -eq 'tools/call:fetch' -and $urls.Count -eq 1 -and $urls[0] -like '/me/events/*') { $tag = 'tools/call:fetch:event' }
  [IO.File]::AppendAllText($log, $tag + "`r`n")
  $r = @{}; $err = $null
  if ($m.method -eq 'initialize') { $r = @{ protocolVersion = '2024-11-05'; capabilities = @{}; serverInfo = @{ name = 'fake' } } }
  elseif ($m.method -eq 'tools/list') { $listed = $true; $r = @{ tools = @(@{ name = 'fetch' }, @{ name = 'do_action' }) } }
  elseif ($m.method -eq 'tools/call' -and -not $listed -and $unknown -eq 'rpc') { $err = @{ code = -32602; message = "Unknown tool: $($m.params.name)" } }
  elseif ($m.method -eq 'tools/call' -and -not $listed -and $unknown -eq '32601') { $err = @{ code = -32601; message = 'Method not found' } }
  elseif ($m.method -eq 'tools/call' -and -not $listed -and $unknown -eq 'iserror') { $r = @{ isError = $true; content = @(@{ type = 'text'; text = "Unknown tool: $($m.params.name)" }) } }
  elseif ($m.method -eq 'tools/call' -and $m.params.name -eq 'do_action') { $r = @{ structuredContent = @{ results = @(@{ statusCode = 202 }) } } }
  elseif ($m.method -eq 'tools/call') {
    if ($delay -gt 0) { Start-Sleep -Milliseconds $delay }
    $res = @()
    foreach ($u in $m.params.arguments.entityUrls) {
      if ($u -like '/me/calendars?*') { $d = @{ value = @(@{ id = 'cal1'; name = 'Calendar'; isDefaultCalendar = $true }) } }
      elseif ($u -like '/me/events/*') {
        # the live check before an answer: event.json when the test wrote one, else K as listed
        $f = $env:FAKE_DIR + 'event.json'
        if (Test-Path $f) { $res += ([IO.File]::ReadAllText($f) | ConvertFrom-Json); continue }
        if ($u -notlike '/me/events/K`?*') { $res += @{ statusCode = 404; error = @{ code = 'ErrorItemNotFound' } }; continue }
        $d = @{ id = 'K'; start = (Ev 'K' 10).start; isCancelled = $false }
      }
      elseif ($u -like '*calendarView*') {
        $k = 1; if ($u -match '&page=(\d+)$') { $k = [int]$Matches[1] }
        $base = $u -replace '&page=\d+$', ''
        $vals = @(); if ($k -eq 1) { $vals = @((Ev 'K' 10)) }
        $d = @{ value = $vals }
        if ($k -lt $pages) { $d['@odata.nextLink'] = 'https://graph.microsoft.com/v1.0' + $base + '&page=' + ($k + 1) }
      }
      else { $d = @{ value = @() } }
      $res += @{ statusCode = 200; data = $d }
    }
    $r = @{ structuredContent = @{ results = $res } }
  }
  if ($null -ne $err) { $msg = @{ jsonrpc = '2.0'; id = $m.id; error = $err } } else { $msg = @{ jsonrpc = '2.0'; id = $m.id; result = $r } }
  $out.WriteLine(($msg | ConvertTo-Json -Depth 20 -Compress)); $out.Flush()
}
"#.replace("@UNKNOWN@", unknown).replace("@PAGES@", &pages.to_string()).replace("@DELAY@", &delay_ms.to_string());
    std::fs::write(dir.join("fake.ps1"), ps).unwrap();
    dir.join("fake.cmd").to_string_lossy().to_string()
}
pub(super) fn fake_log(dir: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("log.txt")).unwrap_or_default().lines().map(String::from).collect()
}
fn tmp(name: &str) -> std::path::PathBuf { std::env::temp_dir().join(format!("fcr-perf-{name}-{}", std::process::id())) }

/// The flyout open (an answer is clicked in it, so the Work IQ child stays warm) for the
/// guard's life; the value before comes back on drop, a failed assert included
struct Visible(bool);
impl Visible { fn on() -> Visible { Visible(UI_VISIBLE.swap(true, std::sync::atomic::Ordering::SeqCst)) } }
impl Drop for Visible { fn drop(&mut self) { UI_VISIBLE.store(self.0, std::sync::atomic::Ordering::SeqCst); } }

#[test]
fn p1_start_asks_no_tool_list_before_the_first_call() {
    // 2.0.16: the tool list at start cost one round-trip (70 to 100 ms) on every start; Work IQ
    // accepts tools/call right after notifications/initialized
    let dir = tmp("p1-start");
    let exe = scripted_workiq(&dir, "", 1, 0);
    let mut m = Mcp::start(&exe).expect("the fake starts");
    m.fetch_once(&["/me/outlook/masterCategories".to_string()]).expect("the fetch answers");
    drop(m);
    let log = fake_log(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(log, vec!["initialize", "tools/call:fetch"], "no tools/list: {log:?}");
}

#[test]
fn p1_an_unknown_tool_is_listed_once_then_called_again() {
    // a Work IQ still loading its tools: one tools/list, then the call again (each refusal shape)
    for mode in ["rpc", "32601", "iserror"] {
        let dir = tmp(&format!("p1-unknown-{mode}"));
        let exe = scripted_workiq(&dir, mode, 1, 0);
        let mut m = Mcp::start(&exe).expect("the fake starts");
        let r = m.fetch_once(&["/me/outlook/masterCategories".to_string()]);
        drop(m);
        let log = fake_log(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(r.as_ref().is_ok_and(|v| v.len() == 1 && v[0].code == 200), "{mode}: {r:?}");
        assert_eq!(log, vec!["initialize", "tools/call:fetch", "tools/list", "tools/call:fetch"], "{mode}: {log:?}");
    }
}

/// Records each batch size; refuses a whole batch larger than `refuse_over` with `refuse`
struct Batches { sizes: Vec<usize>, refuse_over: usize, refuse: &'static str }
impl Fetcher for Batches {
    fn fetch_once(&mut self, urls: &[String]) -> Result<Vec<Item>, String> {
        self.sizes.push(urls.len());
        if urls.len() > self.refuse_over { return Err(self.refuse.to_string()); }
        Ok(urls.iter().map(|_| Item { code: 200, data: Some(json!({"value": []})), retry_after_s: None }).collect())
    }
    fn sleep_ms(&mut self, _: u64) {}
}
fn urls(n: usize) -> Vec<String> { (0..n).map(|i| format!("/me/x{i}")).collect() }

#[test]
fn p2_fetch_all_sends_up_to_16_urls_per_call() {
    // live A/B on the ARM64 dev PC (3 runs each, one mailbox): 3 per call cost 2.2 s for the
    // fast sync and 5.5 s for the full one, 16 per call 1.4 s and 4.1 s
    let mut f = Batches { sizes: vec![], refuse_over: usize::MAX, refuse: "" };
    let r = fetch_all(&mut f, &urls(20)).unwrap();
    assert_eq!(r.len(), 20);
    assert_eq!(f.sizes, vec![16, 4]);
}

#[test]
fn p2_a_batch_refused_whole_is_asked_again_in_small_batches() {
    let mut f = Batches { sizes: vec![], refuse_over: 3, refuse: "workiq:rpc:-32602" };
    let r = fetch_all(&mut f, &urls(8)).unwrap();
    assert!(r.iter().all(|i| i.code == 200), "every URL answered");
    assert_eq!(f.sizes, vec![8, 3, 3, 2]);
    // a dead or silent child is not asked again in pieces: the worker restarts it instead
    for e in ["workiq:exited", "workiq:timeout", "workiq:write"] {
        let mut f = Batches { sizes: vec![], refuse_over: 3, refuse: e };
        assert_eq!(fetch_all(&mut f, &urls(8)).err().as_deref(), Some(e));
        assert_eq!(f.sizes, vec![8], "{e}");
    }
}

/// Records each batch size and answers each call with `answer(call index, batch size)`
struct Calls<G: FnMut(usize, usize) -> Result<Vec<Item>, String>> { sizes: Vec<usize>, answer: G }
impl<G: FnMut(usize, usize) -> Result<Vec<Item>, String>> Fetcher for Calls<G> {
    fn fetch_once(&mut self, urls: &[String]) -> Result<Vec<Item>, String> { self.sizes.push(urls.len()); (self.answer)(self.sizes.len() - 1, urls.len()) }
    fn sleep_ms(&mut self, _: u64) {}
}
fn answered(n: usize, code: i64) -> Vec<Item> { (0..n).map(|_| Item { code, data: Some(json!({"value": []})), retry_after_s: None }).collect() }

#[test]
fn p2_throttled_items_are_asked_again_small_per_call() {
    // N3: the first pass at 16, every 429 retry at the gentle 2.0.15 size
    let mut f = Calls { sizes: vec![], answer: |k, n| Ok(answered(n, if k < 2 { 429 } else { 200 })) };
    let r = fetch_all(&mut f, &urls(20)).unwrap();
    assert!(r.iter().all(|i| i.code == 200));
    assert_eq!(f.sizes, vec![16, 4, 3, 3, 3, 3, 3, 3, 2]);
}

#[test]
fn p2_a_refused_batch_is_not_split_for_a_missing_tool_a_429_or_a_click() {
    // N4: splitting cannot help a missing tool or a throttled call; a click stops the pieces too
    for e in ["workiq:no-tool:fetch", "workiq:tool:fetch:429 Too Many Requests"] {
        let mut f = Batches { sizes: vec![], refuse_over: 3, refuse: e };
        assert_eq!(fetch_all(&mut f, &urls(8)).err().as_deref(), Some(e));
        assert_eq!(f.sizes, vec![8], "{e}");
    }
    let mut f = Batches { sizes: vec![], refuse_over: 3, refuse: "workiq:rpc:-32602" };
    let mut asked = 0;
    let r = fetch_all_with(&mut f, &urls(8), &mut || { asked += 1; asked > 1 });
    assert_eq!(r.err().as_deref(), Some(INTERRUPTED));
    assert_eq!(f.sizes, vec![8], "no piece asked after the click");
}

#[test]
fn p2_a_short_answer_to_a_big_batch_is_asked_again_in_small_batches() {
    // N9: 7 answers for 8 URLs cannot be matched to their URLs: never mapped by position
    let mut f = Calls { sizes: vec![], answer: |_, n| Ok(answered(if n > 3 { n - 1 } else { n }, 200)) };
    let r = fetch_all(&mut f, &urls(8)).unwrap();
    assert_eq!(r.len(), 8);
    assert!(r.iter().all(|i| i.code == 200));
    assert_eq!(f.sizes, vec![8, 3, 3, 2]);
}

#[test]
fn p4_the_live_check_never_waits_past_its_limit() {
    // the scripted Work IQ takes 3 s per fetch: the check ends at its limit, unchecked
    let dir = tmp("p4-limit");
    let exe = scripted_workiq(&dir, "", 1, 3000);
    let mut m = Mcp::start(&exe).expect("the fake starts");
    let t = Instant::now();
    let r = m.fetch_within(&["/me/events/K?$select=start,isCancelled".to_string()], StdDuration::from_millis(500));
    let ms = t.elapsed().as_millis();
    drop(m);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(r.as_ref().is_err_and(|e| e.starts_with("workiq:timeout")), "{r:?}");
    assert!(ms < 2000, "ended after {ms} ms");
}

#[test]
fn p3_an_action_already_waiting_stops_the_invitation_reads() {
    // N7: an answer moved to the queue during the sync stops the reads after it at once
    let (tx, rx) = std::sync::mpsc::channel::<Cmd>();
    let mut q: std::collections::VecDeque<Cmd> = Default::default();
    assert!(!pending(&rx, &mut q));
    q.push_back(Cmd::Rsvp("K".into(), "accept".into(), 0, Instant::now(), 1));
    assert!(pending(&rx, &mut q), "already waiting");
    q.clear();
    tx.send(Cmd::Retry).unwrap();
    assert!(pending(&rx, &mut q) && q.len() == 1, "moved to the queue");
}

/// Meeting K today at 10:00 local, as the scripted Work IQ lists it
fn ev_k() -> Event {
    let s = Local.from_local_datetime(&Local::now().date_naive().and_hms_opt(10, 0, 0).unwrap()).earliest().unwrap().with_timezone(&Utc);
    let mut e = Event { id: "K".into(), title: "Meeting K".into(), start_utc: s.to_rfc3339(), end_utc: (s + Duration::minutes(30)).to_rfc3339(), response_status: Some("notResponded".into()), ..Default::default() };
    e.finalize();
    e
}

#[test]
fn p3_an_answer_clicked_during_a_long_sync_goes_out_after_the_page_in_flight() {
    // a fast sync of 6 pages per window, 250 ms per call: the answer used to wait for all of it
    let dir = tmp("p3-preempt");
    crate::model::set_test_dir(Some(dir.join("data")));
    let exe = scripted_workiq(&dir.join("wiq"), "", 6, 250);
    let mut c = Cache::default();
    c.events = vec![ev_k()];
    let _ui = Visible::on();
    let out: std::sync::Arc<std::sync::Mutex<Vec<Msg>>> = Default::default();
    let tx = spawn_worker(Settings { work_iq_path: Some(exe), language: "en".into(), ..Default::default() }, c, out.clone(), || {});
    tx.send(Cmd::Sync(false)).unwrap();
    // the sync's first page call is in flight
    let t0 = Instant::now();
    while !fake_log(&dir.join("wiq")).iter().any(|l| l == "tools/call:fetch") && t0.elapsed() < StdDuration::from_secs(30) { std::thread::sleep(StdDuration::from_millis(10)); }
    let start = ev_k().s;
    let clicked = Instant::now();
    tx.send(Cmd::Rsvp("K".into(), "accept".into(), start, clicked, 7)).unwrap();
    let mut order: Vec<&str> = vec![];
    let mut rsvp_ms = 0u128;
    let mut synced_has_k = false;
    while order.len() < 2 && t0.elapsed() < StdDuration::from_secs(40) {
        for m in out.lock().unwrap().drain(..) {
            match m {
                Msg::RsvpDone(id, _, 7, r) => { assert_eq!((id.as_str(), r), ("K", Ok(()))); rsvp_ms = clicked.elapsed().as_millis(); order.push("rsvp"); }
                Msg::Synced(c, _, false) => { synced_has_k = c.events.iter().any(|e| e.id == "K"); order.push("synced"); }
                Msg::Failed(e) => panic!("no failure expected: {e}"),
                _ => {}
            }
        }
        std::thread::sleep(StdDuration::from_millis(5));
    }
    let _ = tx.send(Cmd::Quit(None));
    std::thread::sleep(StdDuration::from_millis(200));
    let log = fake_log(&dir.join("wiq"));
    crate::model::set_test_dir(None);
    let _ = std::fs::remove_dir_all(&dir);
    println!("p3: answer sent {rsvp_ms} ms after the click; requests {log:?}");
    assert_eq!(order, vec!["rsvp", "synced"], "the answer first, then the sync again, complete");
    assert!(synced_has_k);
    // work counted, not milliseconds: at most the page in flight went before the answer
    let before = log.iter().take_while(|l| *l != "tools/call:do_action").filter(|l| *l == "tools/call:fetch").count();
    assert!(before <= 2, "{before} page calls went before the answer: {log:?}");
    // the interrupted sync ran again from the start: 6 calls after the answer
    let after = log.iter().skip_while(|l| *l != "tools/call:do_action").filter(|l| *l == "tools/call:fetch").count();
    assert_eq!(after, 6, "{log:?}");
    assert_eq!(log.iter().filter(|l| *l == "initialize").count(), 1, "one warm session serves the sync, the answer and the sync again");
    // the meeting was checked with Exchange right before the answer went out
    let act = log.iter().position(|l| l == "tools/call:do_action");
    assert!(act.is_some_and(|a| a > 0 && log[a - 1] == "tools/call:fetch:event"), "{log:?}");
}

/// An answer to K clicked while the first of 3 page calls (150 ms each) is in flight. The cache
/// has K at 10:00; the scripted Work IQ answers the live check with `event`. Returns the answer's
/// result and the requests the fake saw.
fn answer_mid_sync(name: &str, event: Value) -> (Result<(), String>, Vec<String>) {
    let dir = tmp(name);
    crate::model::set_test_dir(Some(dir.join("data")));
    let exe = scripted_workiq(&dir.join("wiq"), "", 3, 150);
    std::fs::write(dir.join("wiq").join("event.json"), event.to_string()).unwrap();
    let mut c = Cache::default();
    c.events = vec![ev_k()];
    let _ui = Visible::on();
    let out: std::sync::Arc<std::sync::Mutex<Vec<Msg>>> = Default::default();
    let tx = spawn_worker(Settings { work_iq_path: Some(exe), language: "en".into(), ..Default::default() }, c, out.clone(), || {});
    tx.send(Cmd::Sync(false)).unwrap();
    let t0 = Instant::now();
    while !fake_log(&dir.join("wiq")).iter().any(|l| l == "tools/call:fetch") && t0.elapsed() < StdDuration::from_secs(30) { std::thread::sleep(StdDuration::from_millis(10)); }
    tx.send(Cmd::Rsvp("K".into(), "accept".into(), ev_k().s, Instant::now(), 7)).unwrap();
    let mut done = None;
    while done.is_none() && t0.elapsed() < StdDuration::from_secs(40) {
        for m in out.lock().unwrap().drain(..) { if let Msg::RsvpDone(_, _, 7, r) = m { done = Some(r); } }
        std::thread::sleep(StdDuration::from_millis(5));
    }
    let _ = tx.send(Cmd::Quit(None));
    std::thread::sleep(StdDuration::from_millis(200));
    let log = fake_log(&dir.join("wiq"));
    crate::model::set_test_dir(None);
    let _ = std::fs::remove_dir_all(&dir);
    (done.expect("the answer ends"), log)
}
fn utc_text(t: i64) -> String { Utc.timestamp_opt(t, 0).unwrap().format("%Y-%m-%dT%H:%M:%S.0000000").to_string() }

#[test]
fn p5_an_answer_clicked_mid_sync_never_goes_to_a_meeting_exchange_moved_or_cancelled() {
    // B1: the sync that would have shown the change was stopped by the click itself, so the
    // cache still has K at 10:00; Exchange has it at 15:00, or cancelled
    let moved = json!({"statusCode": 200, "data": {"start": {"dateTime": utc_text(ev_k().s + 5 * 3600), "timeZone": "UTC"}, "isCancelled": false}});
    let cancelled = json!({"statusCode": 200, "data": {"start": {"dateTime": utc_text(ev_k().s), "timeZone": "UTC"}, "isCancelled": true}});
    for (name, ev, want) in [("p5-moved", moved, "rsvp:moved"), ("p5-cancelled", cancelled, "rsvp:cancelled")] {
        let (r, log) = answer_mid_sync(name, ev);
        assert_eq!(r.err().as_deref(), Some(want), "{log:?}");
        assert!(log.iter().any(|l| l == "tools/call:fetch:event"), "checked live: {log:?}");
        assert!(!log.iter().any(|l| l == "tools/call:do_action"), "nothing sent: {log:?}");
    }
}

#[test]
fn p5_an_answer_to_a_meeting_exchange_lost_or_could_not_confirm_is_not_sent() {
    for (name, ev, want) in [("p5-404", json!({"statusCode": 404, "error": {"code": "ErrorItemNotFound"}}), "rsvp:gone"), ("p5-500", json!({"statusCode": 500}), "rsvp:unchecked")] {
        let (r, log) = answer_mid_sync(name, ev);
        assert_eq!(r.err().as_deref(), Some(want), "{log:?}");
        assert!(!log.iter().any(|l| l == "tools/call:do_action"), "nothing sent: {log:?}");
    }
}

fn tag(c: &Cmd) -> String {
    match c {
        Cmd::Sync(f) => format!("sync{}", if *f { "+" } else { "" }),
        Cmd::Rsvp(id, ..) => format!("rsvp:{id}"),
        Cmd::Create(..) => "create".into(),
        Cmd::FindLink(id) => format!("link:{id}"),
        Cmd::Settings(s) => format!("settings:{}", s.language),
        Cmd::AddIcs(..) => "addics".into(),
        Cmd::CheckUpdate => "update".into(),
        Cmd::Warm => "warm".into(),
        Cmd::Retry => "retry".into(),
        Cmd::Quit(_) => "quit".into(),
    }
}

#[test]
fn p3_user_actions_go_ahead_of_queued_syncs_never_ahead_of_settings() {
    let mut q = std::collections::VecDeque::new();
    let rsvp = |id: &str| Cmd::Rsvp(id.into(), "accept".into(), 0, Instant::now(), 1);
    let set = |l: &str| Cmd::Settings(Box::new(Settings { language: l.into(), ..Default::default() }));
    enqueue(&mut q, Cmd::Sync(false));
    enqueue(&mut q, rsvp("A"));
    enqueue(&mut q, Cmd::Sync(true)); // merged into the queued one, now full
    enqueue(&mut q, rsvp("B"));
    enqueue(&mut q, Cmd::Warm);
    assert_eq!(q.iter().map(tag).collect::<Vec<_>>(), ["rsvp:A", "rsvp:B", "warm", "sync+"]);
    // a sync sent after new settings runs with them: never merged ahead of them
    enqueue(&mut q, set("fr"));
    enqueue(&mut q, Cmd::Sync(false));
    // the last settings go in before a quit (the channel's order), the syncs wait behind it
    enqueue(&mut q, Cmd::Quit(None));
    assert_eq!(q.iter().map(tag).collect::<Vec<_>>(), ["rsvp:A", "rsvp:B", "warm", "sync+", "settings:fr", "quit", "sync"]);
}

#[test]
fn p3_an_interrupted_fetch_stops_before_the_next_call_and_before_a_retry_wait() {
    // before the next batch
    let mut f = Batches { sizes: vec![], refuse_over: usize::MAX, refuse: "" };
    let mut asked = 0;
    let r = fetch_all_with(&mut f, &urls(40), &mut || { asked += 1; asked > 1 });
    assert_eq!(r.err().as_deref(), Some(INTERRUPTED));
    assert_eq!(f.sizes, vec![16], "one batch, then stopped");
    // before a 429 wait: no sleep, no retry
    let mut f = Fake::new(|_, _| json!({"statusCode": 429, "retryAfter": 5}));
    let mut asked = 0;
    let r = fetch_all_with(&mut f, &urls(2), &mut || { asked += 1; asked > 1 });
    assert_eq!(r.err().as_deref(), Some(INTERRUPTED));
    assert!(f.sleeps.is_empty(), "no wait: {:?}", f.sleeps);
}

/// 2026-12-31 10:00 UTC, and Exchange's single-event answer for it
fn t10() -> i64 { Utc.with_ymd_and_hms(2026, 12, 31, 10, 0, 0).unwrap().timestamp() }
fn live(code: i64, data: Value) -> Value { json!({"statusCode": code, "data": data}) }
fn at(dt: &str, tz: Option<&str>) -> Value {
    let mut s = json!({"dateTime": dt});
    if let Some(z) = tz { s["timeZone"] = json!(z); }
    json!({"start": s, "isCancelled": false})
}

#[test]
fn p4_the_live_check_asks_exchange_for_that_one_meeting() {
    let mut f = Fake::new(|_, _| live(200, at("2026-12-31T10:00:00.0000000", Some("UTC"))));
    assert_eq!(rsvp_check_live(&mut f, "K", t10()), Ok(()));
    assert_eq!(f.calls.keys().collect::<Vec<_>>(), ["/me/events/K?$select=start,isCancelled"]);
    for z in [None, Some("Etc/UTC"), Some("utc")] {
        let mut f = Fake::new(move |_, _| live(200, at("2026-12-31T10:00:00.0000000", z)));
        assert_eq!(rsvp_check_live(&mut f, "K", t10()), Ok(()), "{z:?}");
    }
}

#[test]
fn p4_the_live_check_refuses_a_meeting_exchange_moved_cancelled_or_removed() {
    let mut f = Fake::new(|_, _| live(200, at("2026-12-31T15:00:00.0000000", Some("UTC"))));
    assert_eq!(rsvp_check_live(&mut f, "K", t10()).err().as_deref(), Some("rsvp:moved"));
    let mut f = Fake::new(|_, _| live(200, json!({"start": {"dateTime": "2026-12-31T10:00:00.0000000", "timeZone": "UTC"}, "isCancelled": true})));
    assert_eq!(rsvp_check_live(&mut f, "K", t10()).err().as_deref(), Some("rsvp:cancelled"));
    let mut f = Fake::new(|_, _| json!({"statusCode": 404, "error": {"code": "ErrorItemNotFound"}}));
    assert_eq!(rsvp_check_live(&mut f, "K", t10()).err().as_deref(), Some("rsvp:gone"));
}

#[test]
fn p4_a_live_check_without_a_clear_answer_sends_nothing() {
    // fail closed: anything but a clear 2xx with a start Exchange's own zone names is unchecked
    let cases: Vec<(&str, Value)> = vec![
        ("500", json!({"statusCode": 500})),
        ("400", json!({"statusCode": 400, "error": {}})),
        ("no status", json!({"data": at("2026-12-31T10:00:00", Some("UTC"))})),
        ("no data", json!({"statusCode": 200})),
        ("no start", live(200, json!({"isCancelled": false}))),
        ("bad time", live(200, at("tomorrow", Some("UTC")))),
        ("unknown zone", live(200, at("2026-12-31T10:00:00", Some("Mars/Olympus Mons")))),
    ];
    for (what, item) in cases {
        let mut f = Fake::new(move |_, _| item.clone());
        assert_eq!(rsvp_check_live(&mut f, "K", t10()).err().as_deref(), Some("rsvp:unchecked"), "{what}");
    }
    // a refused or silent call
    for e in ["workiq:timeout:tools/call", "workiq:exited", "workiq:tool:fetch:404"] {
        let mut f = Batches { sizes: vec![], refuse_over: 0, refuse: e };
        assert_eq!(rsvp_check_live(&mut f, "K", t10()).err().as_deref(), Some("rsvp:unchecked"), "{e}");
    }
}

#[test]
fn p4_a_start_in_a_named_zone_is_converted_never_guessed() {
    // Windows and IANA names (outlook.timezone set on the mailbox) through the ICU zone tables
    for (dt, z) in [("2026-12-31T02:00:00.0000000", "Pacific Standard Time"), ("2026-12-31T11:00:00", "Europe/Paris"), ("2026-12-31T10:00:00", "GMT Standard Time")] {
        let mut f = Fake::new(move |_, _| live(200, at(dt, Some(z))));
        assert_eq!(rsvp_check_live(&mut f, "K", t10()), Ok(()), "{z}");
    }
    let mut f = Fake::new(|_, _| live(200, at("2026-12-31T10:00:00", Some("Pacific Standard Time"))));
    assert_eq!(rsvp_check_live(&mut f, "K", t10()).err().as_deref(), Some("rsvp:moved"));
}

#[test]
#[ignore = "bench: cargo test p3_answer_latency_bench -- --ignored --nocapture"]
fn p3_answer_latency_bench() {
    // ms from the click to the answer sent, clicked while the first of 6 page calls (250 ms
    // each) is in flight; 5 runs, the flyout open (warm child). 2.0.16: the live check is one
    // more fetch, so it costs the same 250 ms here
    let _ui = Visible::on();
    let mut ms = vec![];
    for run in 0..5 {
        let dir = tmp(&format!("p3-bench-{run}"));
        crate::model::set_test_dir(Some(dir.join("data")));
        let exe = scripted_workiq(&dir.join("wiq"), "", 6, 250);
        let mut c = Cache::default();
        c.events = vec![ev_k()];
        let out: std::sync::Arc<std::sync::Mutex<Vec<Msg>>> = Default::default();
        let tx = spawn_worker(Settings { work_iq_path: Some(exe), language: "en".into(), ..Default::default() }, c, out.clone(), || {});
        tx.send(Cmd::Sync(false)).unwrap();
        let t0 = Instant::now();
        while !fake_log(&dir.join("wiq")).iter().any(|l| l == "tools/call:fetch") && t0.elapsed() < StdDuration::from_secs(30) { std::thread::sleep(StdDuration::from_millis(5)); }
        let clicked = Instant::now();
        tx.send(Cmd::Rsvp("K".into(), "accept".into(), ev_k().s, clicked, 7)).unwrap();
        let (mut done, mut synced) = (None, false);
        while !(done.is_some() && synced) && t0.elapsed() < StdDuration::from_secs(40) {
            for m in out.lock().unwrap().drain(..) {
                match m { Msg::RsvpDone(_, _, _, r) => { assert_eq!(r, Ok(())); done = Some(clicked.elapsed().as_millis()) } Msg::Synced(..) => synced = true, _ => {} }
            }
            std::thread::sleep(StdDuration::from_millis(2));
        }
        let _ = tx.send(Cmd::Quit(None));
        std::thread::sleep(StdDuration::from_millis(300));
        crate::model::set_test_dir(None);
        let _ = std::fs::remove_dir_all(&dir);
        ms.push(done.expect("answer sent"));
    }
    let mut s = ms.clone();
    s.sort();
    println!("p3 bench: answer sent after {ms:?} ms, median {} ms", s[2]);
}
