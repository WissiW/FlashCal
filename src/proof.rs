//! Test modes of the proof build (cargo feature `proof`, built by scripts/prove_arch.sh):
//! self-test, benches, snapshots, layout and ICS dumps, real sync, crash recovery. The shipped exe
//! has none of them (scripts/check_binary.py fails a release exe that holds their flags).

use super::*;
use chrono::{Local, NaiveDateTime};

/// The proof build's own options (parsed in main::opts)
pub struct ProofOpts { pub selftest: Option<String>, pub dump: Option<String>, pub layered_snap: bool, pub cache: Option<String>, pub snapshot: Option<String>, pub bench: Option<String>, pub sync_once: Option<String>, pub recovery: Option<String>, pub scale: f32 }
impl ProofOpts {
    pub fn parse(a: &[String]) -> ProofOpts {
        let get = |k: &str| a.iter().position(|x| x == k).and_then(|i| a.get(i + 1).cloned());
        ProofOpts { selftest: get("--selftest"), dump: get("--dump-layout"), layered_snap: a.iter().any(|x| x == "--layered"), cache: get("--cache"), snapshot: get("--snapshot"), bench: get("--bench"),
            sync_once: get("--sync-once"), recovery: get("--test-recovery"), scale: get("--scale").and_then(|s| s.parse().ok()).unwrap_or(2.0) }
    }
}

/// The user's own LocalAppData (the known folder, whatever LOCALAPPDATA says)
pub fn known_local() -> Option<std::path::PathBuf> {
    use windows::Win32::UI::Shell::{FOLDERID_LocalAppData, KNOWN_FOLDER_FLAG, SHGetKnownFolderPath};
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_LocalAppData, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let s = p.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as *const _));
        s.map(std::path::PathBuf::from)
    }
}

/// A proof mode writes files where it runs: only in a sandboxed data folder (LOCALAPPDATA
/// pointed away from the user's own), never in the real one. Unknown = refused.
pub fn sandboxed(env_local: Option<&std::path::Path>, known_local: Option<&std::path::Path>) -> bool {
    let norm = |p: &std::path::Path| p.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase();
    match (env_local, known_local) { (Some(e), Some(k)) => norm(e) != norm(k), _ => false }
}

pub fn snapshot(path: &str, o: &Opts) {
    let st = model::load_settings();
    let (cache, src) = match &o.p.cache {
        Some(p) => (std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<model::Cache>(b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&b)).ok()).unwrap_or_default(), "--cache"),
        None => model::load_cache(),
    };
    let mut c = cache;
    c.finalize();
    // a fixture or a cache from before 2.0.5 has no known dates: a picture of a day (--at) is
    // drawn as if its calendars had been synced around that day
    if c.coverage.is_empty() {
        let d = o.at.as_deref().and_then(|a| NaiveDateTime::parse_from_str(a, "%Y-%m-%d %H:%M").ok()).map(|n| n.date()).unwrap_or_else(|| Local::now().date_naive());
        let ids: Vec<String> = c.calendars.iter().map(|x| x.id.clone()).chain(c.events.iter().filter_map(|e| e.calendar_id.clone())).collect();
        for id in ids { c.add_coverage(&id, d - chrono::Duration::days(7), d + chrono::Duration::days(35)); }
    }
    let dark = resolve_dark(o.theme.as_deref().unwrap_or(&st.theme));
    let mut app = App::new(c, src, st, dark);
    app.no_anim = true;
    app.mica = false;
    apply_overrides(&mut app, o);
    // a toast in full view (2.0.10: the wrapped answer messages at 400 DIP)
    if let Ok(t) = std::env::var("FCR_SNAP_TOAST") { app.toast = Some((t, std::time::Instant::now() - std::time::Duration::from_millis(500))); }
    let g = Gfx::new(o.gpu).expect("gfx");
    let (w, h) = ((app.w * o.p.scale) as u32, (app.h * o.p.scale) as u32);
    let layered = o.p.layered_snap;
    let dpi = 96.0 * o.p.scale;
    // 2.0.8: a sheet over the window is one pass in the live window too; its answer ring goes to
    // its own surface, composed over the frame like DirectComposition does (premultiplied over)
    if layered && app.overlay_active() {
        app.ring_split = true;
        let mut spec = None;
        let mut px = g.render_offscreen(w, h, dpi, &mut |g| { let mut f = Frame::new((-1.0, -1.0)); app.draw(g, &mut f); spec = f.ring; }).expect("render");
        if let Some(s) = spec {
            let r = crate::gfx::ring_px(s.x, s.y, ui::RING_BOX, dpi);
            let ring = g.render_offscreen(r.side, r.side, dpi, &mut |g| app.draw_ring(g, r.dx, r.dy, s.c, s.t0)).expect("render ring");
            crate::gfx::blend_over(&mut px, w, h, &ring, r.side, r.side, r.ox, r.oy);
            eprintln!("ring surface at {},{} ({} px)", r.ox, r.oy, r.side);
        }
        png::write(path, w, h, &px).expect("png");
        return;
    }
    let px = g.render_offscreen(w, h, dpi, &mut |g| {
        let mut f = Frame::new((-1.0, -1.0));
        if !layered { app.draw(g, &mut f); return; }
        // same split as the live window: base layer, then the content surface placed by offset + clip
        let (top, bottom, ch) = app.draw_base(g, &mut f);
        g.clip(0.0, top, app.w, bottom - top);
        let (s0, wh) = ui::App::content_window(ch, bottom - top, app.scroll, None);
        unsafe { g.dc.SetTransform(&windows_numerics::Matrix3x2::translation(0.0, top - (app.scroll - s0))); }
        let mut fc = Frame::new((-1.0, -1.0));
        app.draw_content(g, &mut fc, s0, wh);
        unsafe { g.dc.SetTransform(&windows_numerics::Matrix3x2::identity()); }
        g.unclip();
        if let Some((x, y, tw, th)) = ui::App::thumb(app.w, top, bottom - top, ch, app.scroll) { g.fill_rr(x, y, tw, th, 3.0, app.th().border_strong); }
    }).expect("render");
    png::write(path, w, h, &px).expect("png");
}

pub fn sync_once(path: &str) {
    let st = model::load_settings();
    let (mut cache, _) = model::load_cache();
    cache.finalize();
    let t0 = Instant::now();
    let r = mcp::resolve_exe(&st).ok_or("workiq:not-found".to_string()).and_then(|exe| {
        let t1 = Instant::now();
        let mut m = mcp::Mcp::start(&exe)?;
        let start_ms = t1.elapsed().as_millis();
        let t2 = Instant::now();
        let fast = mcp::sync(&mut m, &cache, &st, false)?;
        let fast_ms = t2.elapsed().as_millis();
        let t3 = Instant::now();
        let mut full = mcp::sync(&mut m, &fast, &st, true)?;
        let full_ms = t3.elapsed().as_millis();
        let from_outlook = full.events.iter().filter(|e| e.join_url.is_some() && !e.join_found).count();
        // links in locations and invitations, as the app does after a sync (FCR_LINKS_ALL=1:
        // every hinted event of the 42 days, uncapped, to measure the feature)
        let now = chrono::Utc::now().timestamp();
        let mut map = links::load();
        links::apply(&mut full, &map);
        let all = std::env::var("FCR_LINKS_ALL").is_ok();
        let hinted: Vec<String> = full.events.iter().filter(|e| (e.join_url.is_none() || e.join_found) && !e.is_cancelled && !e.calendar_id.as_deref().unwrap_or("").starts_with(ics::ID_PREFIX) && links::hinted(e)).map(|e| e.id.clone()).collect();
        let ids: Vec<String> = if all { full.events.iter().filter(|e| links::needs_body(e)).map(|e| e.id.clone()).collect() } else { links::due(&full, &map, now) };
        let t4 = Instant::now();
        let res = links::lookup(&mut m, &ids, &full, &mut map, now, &mut || false);
        let links_ms = t4.elapsed().as_millis();
        links::apply(&mut full, &map);
        full.finalize();
        links::save(&mut map, &full, now);
        model::save_cache(&full).map_err(|e| e.to_string())?;
        let hev: Vec<&model::Event> = full.events.iter().filter(|e| hinted.contains(&e.id)).collect();
        Ok(serde_json::json!({"ok": true, "mcpStartMs": start_ms, "fastSyncMs": fast_ms, "fullSyncMs": full_ms, "events": full.events.len(), "calendars": full.calendars.len(), "categories": full.categories.len(),
            "withJoin": full.events.iter().filter(|e| e.join_url.is_some()).count(), "withJoinFromOutlook": from_outlook, "withCategory": full.events.iter().filter(|e| !e.categories.is_empty()).count(),
            "linksAll": all, "invitationsRead": res.len(), "invitationLinksFound": res.iter().filter(|x| x.1.is_some()).count(), "linksMs": links_ms,
            "hintedWithoutOutlookLink": hev.len(), "hintedWithJoinNow": hev.iter().filter(|e| e.join_url.is_some()).count(),
            "hintedWithChatNow": hev.iter().filter(|e| e.join_url.as_deref().and_then(ics::teams_chat_link).is_some()).count(),
            "hintedJoinByHost": hev.iter().filter_map(|e| e.join_url.as_deref().and_then(ics::parse_url).map(|u| u.host)).fold(std::collections::BTreeMap::<String, usize>::new(), |mut m, h| { *m.entry(h).or_default() += 1; m })}))
    });
    let out = match r { Ok(v) => v, Err(e) => serde_json::json!({"ok": false, "error": e, "ms": t0.elapsed().as_millis()}) };
    let _ = std::fs::write(path, serde_json::to_vec_pretty(&out).unwrap());
}

/// Real window, real swap chain, placed off-screen and shown without activation (no focus
/// taken, nothing appears on the user's screen). Measures what the user would feel.
pub fn run_bench(win: &mut Win, app: &mut App, out: &str, t_main: f64, t_data: f64, t_gfx: f64) {
    let pump = |ms: u128| {
        let t = Instant::now();
        let mut msg = MSG::default();
        while t.elapsed().as_millis() < ms {
            unsafe { while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() { let _ = TranslateMessage(&msg); DispatchMessageW(&msg); } }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        QUEUE.with(|q| q.borrow_mut().clear());
    };
    show(win, app, false, true);
    unsafe { let _ = DwmFlush(); }
    let t_first = since_process_start_ms();
    // the renderer actually created (a GPU request can fall back to WARP)
    let renderer = win.gpu.as_ref().map(|g| if g.g.warp { "warp" } else { "gpu" }).unwrap_or("none");
    let (priv_first, ws_first) = mem_mb();
    pump(2000);
    let (priv_idle, ws_idle) = mem_mb();
    // hide/show toggles right after use (warm)
    let mut toggles = vec![];
    for _ in 0..15 {
        hide(win);
        std::thread::sleep(std::time::Duration::from_millis(40));
        let t = Instant::now();
        show(win, app, false, true);
        unsafe { let _ = DwmFlush(); }
        toggles.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    // smooth scroll: 240 frames, CPU of the whole process (all threads) per frame
    let scroll_run = |win: &mut Win, app: &mut App| -> (f64, f64, f64) {
        let mut cpu = vec![];
        let cpu0 = proc_cpu_ms();
        let t = Instant::now();
        for i in 0..240 {
            if std::env::var("FCR_BENCH_STATIC").is_err() { app.scroll_target = if (i / 60) % 2 == 0 { 900.0 } else { 300.0 }; }
            win.mouse = (200.0, 400.0);
            cpu.push(render(win, app));
        }
        let s = t.elapsed().as_secs_f64();
        cpu.sort_by(|a, b| a.partial_cmp(b).unwrap());
        ((proc_cpu_ms() - cpu0) / 240.0, 240.0 / s, cpu[120])
    };
    win.layered = false;
    let (imm_cpu, imm_fps, imm_med) = scroll_run(win, app);
    win.layered = true;
    let (lay_cpu, lay_fps, lay_med) = scroll_run(win, app);
    // detail sheet frames
    let first_ev = app.vis.iter().copied().find(|&i| layout::on_date(&app.cache.events[i], app.sel)).or(app.vis.first().copied());
    app.detail = first_ev;
    app.detail_t0 = Instant::now();
    let t_sheet = Instant::now();
    let mut sheet_frames = 0;
    while t_sheet.elapsed().as_millis() < 250 { render(win, app); sheet_frames += 1; }
    app.detail = None;
    render(win, app);
    let (priv_after, ws_after) = mem_mb();
    // hidden, warm (surfaces dropped, device kept)
    hide_and_trim(win);
    pump(3000);
    let (priv_hidden, _) = mem_mb();
    let mut warm_opens = vec![];
    for _ in 0..8 {
        let t = Instant::now();
        show(win, app, false, true);
        unsafe { let _ = DwmFlush(); }
        warm_opens.push(t.elapsed().as_secs_f64() * 1000.0);
        hide_and_trim(win);
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
    // hidden long (graphics released after 60 s in the real app)
    win.release_gpu();
    pump(3000);
    let (priv_released, ws_released) = mem_mb();
    let mut cold_opens = vec![];
    for _ in 0..6 {
        let t = Instant::now();
        show(win, app, false, true);
        unsafe { let _ = DwmFlush(); }
        cold_opens.push(t.elapsed().as_secs_f64() * 1000.0);
        hide(win);
        win.release_gpu();
        std::thread::sleep(std::time::Duration::from_millis(80));
    }
    pump(3000);
    let (priv_cycles, _) = mem_mb();
    let r1 = |x: f64| (x * 10.0).round() / 10.0;
    let r2 = |x: f64| (x * 100.0).round() / 100.0;
    let med = |v: &Vec<f64>| { let mut v = v.clone(); v.sort_by(|a, b| a.partial_cmp(b).unwrap()); v[v.len() / 2] };
    let exe_mb = std::env::current_exe().ok().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len() as f64 / 1048576.0).unwrap_or(0.0);
    let res = serde_json::json!({
        "exeMB": r2(exe_mb),
        "renderer": renderer,
        "dpi": win.dpi,
        "events": app.cache.events.len(),
        "dataSource": app.source,
        "msToMain": r1(t_main),
        "msToGpuReady": r1(t_gfx),
        "msToDataLoaded": r1(t_data),
        "msToFirstFrameComposited": r1(t_first),
        "privateMB_firstFrame": r1(priv_first),
        "privateMB_idle2s": r1(priv_idle),
        "privateMB_afterScrollAndSheet": r1(priv_after),
        "privateMB_hiddenWarm": r1(priv_hidden),
        "privateMB_hiddenReleased": r1(priv_released),
        "privateMB_releasedAfter6OpenCycles": r1(priv_cycles),
        "workingSetMB_firstFrame": r1(ws_first),
        "workingSetMB_idle2s": r1(ws_idle),
        "workingSetMB_after": r1(ws_after),
        "workingSetMB_hiddenReleased": r1(ws_released),
        "toggleShowMs_median": r1(med(&toggles)),
        "openFromHiddenWarmMs_median": r1(med(&warm_opens)),
        "openFromReleasedMs_median": r1(med(&cold_opens)),
        "openFromReleasedMs_all": cold_opens.iter().map(|x| r1(*x)).collect::<Vec<_>>(),
        "scroll_immediate_cpuMsPerFrame_allThreads": r2(imm_cpu),
        "scroll_immediate_fps": r1(imm_fps),
        "scroll_immediate_renderMs_median": r2(imm_med),
        "scroll_layered_cpuMsPerFrame_allThreads": r2(lay_cpu),
        "scroll_layered_fps": r1(lay_fps),
        "scroll_layered_renderMs_median": r2(lay_med),
        "sheetAnimFramesIn250ms": sheet_frames,
    });
    let _ = std::fs::write(out, serde_json::to_vec_pretty(&res).unwrap());
    unsafe { let _ = DestroyWindow(win.hwnd); }
}

/// Parity data for scripts/parity.mjs: the same computations as layout.js (lanes, next
/// meeting, free slots) over every day of the cache, written as JSON.
pub fn dump_layout(o: &Opts, out: &str) {
    let st = model::load_settings();
    let c = match &o.p.cache {
        Some(p) => std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<model::Cache>(b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&b)).ok()).unwrap_or_default(),
        None => model::load_cache().0,
    };
    let _ = std::fs::write(out, serde_json::to_vec_pretty(&layout_dump(c, &st)).unwrap());
}

/// The layout of every day of a cache (ids, lanes, next meeting, free slots, agenda, dates,
/// searches, title order): what tests/golden/layout-*.json freeze
pub fn layout_dump(mut c: model::Cache, st: &model::Settings) -> serde_json::Value {
    use chrono::{Duration, TimeZone};
    c.finalize();
    // the flyout's own rule (App::refresh_visible): no calendar selected = the default one
    let vis = layout::visible_in(&c.events, st, &c.calendars);
    let first = c.events.iter().filter(|e| !e.is_all_day).map(|e| e.s).min().unwrap_or(0);
    let last = c.events.iter().filter(|e| !e.is_all_day).map(|e| e.e).max().unwrap_or(0);
    let d0 = Local.timestamp_opt(first, 0).unwrap().date_naive() - Duration::days(1);
    let d1 = Local.timestamp_opt(last, 0).unwrap().date_naive() + Duration::days(1);
    let mut days = vec![];
    let mut d = d0;
    while d <= d1 {
        let (all_day, placed) = layout::day_layout(&c.events, &vis, d);
        let mut nexts = vec![];
        for &(h, m) in &[(7u32, 58u32), (9, 0), (9, 50), (11, 53), (12, 59), (14, 22), (16, 40), (18, 5)] {
            let now = Local.from_local_datetime(&d.and_hms_opt(h, m, 0).unwrap()).earliest().unwrap();
            let n = layout::next_meeting(&c.events, &vis, now.timestamp());
            nexts.push(serde_json::json!({ "at": format!("{:02}:{:02}", h, m), "id": n.as_ref().map(|n| c.events[n.idx].id.clone()), "live": n.as_ref().map(|n| n.live), "mins": n.as_ref().map(|n| n.mins) }));
        }
        let mut slots = vec![];
        for &(h, m) in &[(8u32, 0u32), (13, 7), (19, 0)] {
            let now = Local.from_local_datetime(&d.and_hms_opt(h, m, 0).unwrap()).earliest().unwrap();
            for lang in ["fr", "en"] {
                let tr = i18n::tr(lang);
                for week in [false, true] {
                    let (n, text) = layout::free_slots(&c.events, st, d, week, now, &tr);
                    slots.push(serde_json::json!({ "at": format!("{:02}:{:02}", h, m), "lang": lang, "mode": if week { "week" } else { "day" }, "count": n, "text": text }));
                }
            }
        }
        let agenda: Vec<serde_json::Value> = layout::agenda(&c.events, &vis, d).iter().map(|(gd, ids)| serde_json::json!({ "date": gd.format("%Y-%m-%d").to_string(), "ids": ids.iter().map(|&i| c.events[i].id.clone()).collect::<Vec<_>>() })).collect();
        let mut dates = serde_json::Map::new();
        for lang in i18n::LANGS {
            let tr = i18n::tr(lang);
            dates.insert(lang.to_string(), serde_json::json!([tr.date_long(d), tr.date_agenda(d), tr.date_search(d), tr.date_detail(d), tr.month_year(d), tr.date_short(d)]));
        }
        days.push(serde_json::json!({
            "agenda": agenda,
            "dates": dates,
            "date": d.format("%Y-%m-%d").to_string(),
            "allDay": all_day.iter().map(|&i| c.events[i].id.clone()).collect::<Vec<_>>(),
            "placed": placed.iter().map(|p| serde_json::json!({ "id": c.events[p.idx].id, "top": p.top, "height": p.height, "lane": p.lane, "lanes": p.lanes, "span": p.span })).collect::<Vec<_>>(),
            "next": nexts,
            "slots": slots,
        }));
        d += Duration::days(1);
    }
    let searches: Vec<serde_json::Value> = ["copilot", "teams", "a", "dé", "zzzz", "@"].iter().map(|q| serde_json::json!({ "q": q, "groups": layout::search(&c.events, &vis, q).iter().map(|(gd, ids)| serde_json::json!({ "date": gd.format("%Y-%m-%d").to_string(), "ids": ids.iter().map(|&i| c.events[i].id.clone()).collect::<Vec<_>>() })).collect::<Vec<_>>() })).collect();
    let mut titles: Vec<String> = c.events.iter().map(|e| e.title.clone()).collect();
    titles.extend(["bank holiday", "Bank Holiday", "Été", "ete", "Ete", "é", "e", "10:00 sync", "9 sync", "[Hold]", "(Hold)", "_x", "-x", "Zoë", "zoe", "Å", "a b", "ab", "a-b", "🎄 tree", "tree 🎄"].iter().map(|s| s.to_string()));
    titles.sort_by(|a, b| layout::locale_cmp(a, b));
    titles.dedup();
    serde_json::json!({
        "titlesSorted": titles,
        "searches": searches,
        "state": { "enabledCalendarIds": st.enabled_calendar_ids, "showDeclined": st.show_declined, "workdayStartHour": st.workday_start_hour, "workdayEndHour": st.workday_end_hour, "minFreeSlotMinutes": st.min_free_slot_minutes },
        "days": days,
    })
}

/// Scripted use of every screen in the real off-screen window: all days of two weeks, every
/// event sheet, every popover and menu, the five languages, both themes, the create form,
/// hover sweeps and scrolling, five times over, with private memory after each round.
/// Nothing is sent: the worker channel goes nowhere; settings are restored at the end.
pub fn run_selftest(win: &mut Win, app: &mut App, out: &str) {
    use chrono::Duration as D;
    model::NO_SAVE.store(true, std::sync::atomic::Ordering::SeqCst);
    let (tx, rx) = std::sync::mpsc::channel::<mcp::Cmd>();
    let mut renders = 0u64;
    let mut acts = 0u64;
    let mut empty_hit_frames = 0u64;
    let mut checks: Vec<(String, bool)> = vec![];
    let frame = |win: &mut Win, app: &mut App, n: usize, renders: &mut u64, empty: &mut u64| {
        for _ in 0..n {
            render(win, app);
            *renders += 1;
            if win.hits.is_empty() { *empty += 1; }
        }
    };
    show(win, app, false, true);
    let t0 = Instant::now();
    let today = app.now().date_naive();
    let mut mem_rounds = vec![];
    let rounds: usize = std::env::var("FCR_ST_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(10);
    let skip = std::env::var("FCR_ST_SKIP").unwrap_or_default();
    let on = |k: &str| !skip.split(',').any(|x| x == k);
    for round in 0..rounds {
        // days, sheets, hover sweep, scroll
        for k in if on("days") { -3..11 } else { 0..0 } {
            let d = today + D::days(k);
            handle(Act::SelectDay(d), app, win, &tx); acts += 1;
            frame(win, app, 2, &mut renders, &mut empty_hit_frames);
            let ids: Vec<usize> = app.vis.iter().copied().filter(|&i| layout::on_date(&app.cache.events[i], d)).collect();
            for i in ids {
                handle(Act::Open(app.ek(i)), app, win, &tx); acts += 1;
                frame(win, app, 3, &mut renders, &mut empty_hit_frames);
                handle(Act::CloseOverlay, app, win, &tx); acts += 1;
            }
            for yy in (0..760).step_by(24) { win.mouse = (180.0, yy as f32); frame(win, app, 1, &mut renders, &mut empty_hit_frames); }
            win.mouse = (-1.0, -1.0);
            for s in [0.0, 600.0, 1200.0, 300.0] { app.scroll_target = s; frame(win, app, 6, &mut renders, &mut empty_hit_frames); }
        }
        // views and search
        if on("views") { for a in [Act::ViewAgenda, Act::ViewDay, Act::WeekNext, Act::WeekPrev, Act::Today] { handle(a, app, win, &tx); acts += 1; frame(win, app, 2, &mut renders, &mut empty_hit_frames); } }
        let qs: &[&str] = if std::env::var("FCR_ST_ASCII").is_ok() { &["copilot", "a", "zzzz", ""] } else { &["copilot", "a", "🎄", "שלום", "zzzz", ""] };
        for q in qs.iter().copied().filter(|_| on("queries")) { app.query = q.into(); frame(win, app, 2, &mut renders, &mut empty_hit_frames); }
        // popovers, menus, every setting (restored below)
        let cal1 = app.cache.calendars.get(1).map(|c| c.id.clone()).unwrap_or_default();
        if on("pops") { for a in [Act::FreeSlots, Act::SlotWeek, Act::WorkStart, Act::WorkEnd, Act::SlotDay, Act::CloseOverlay,
                  Act::Calendars, Act::ToggleCal(cal1.clone()), Act::ToggleCal(cal1.clone()), Act::ToggleDeclined, Act::ToggleDeclined, Act::CloseOverlay,
                  Act::Settings, Act::SetTheme(2), Act::SetTheme(1), Act::OpenMenu(1), Act::OpenMenu(2), Act::SetReminder(15), Act::SetReminder(0), Act::CaptureHotkey, Act::CloseOverlay,
                  Act::DatePicker, Act::MonthNext, Act::MonthNext, Act::MonthPrev, Act::PickDate(today), Act::DatePicker, Act::CloseOverlay,
                  Act::ToggleBackdrop, Act::ViewAgenda, Act::ViewDay, Act::SetTheme(2), Act::SetTheme(1), Act::ToggleBackdrop] {
            handle(a, app, win, &tx); acts += 1;
            app.pop_t0 = Instant::now() - std::time::Duration::from_millis(500);
            frame(win, app, 2, &mut renders, &mut empty_hit_frames);
        } }
        for li in if on("langs") { 0..5 } else { 0..0 } {
            handle(Act::SetLang(li), app, win, &tx); acts += 1;
            for v in [Act::ViewDay, Act::ViewAgenda, Act::Settings, Act::CloseOverlay, Act::ViewDay] { handle(v, app, win, &tx); frame(win, app, 2, &mut renders, &mut empty_hit_frames); }
        }
        handle(Act::SetLang(0), app, win, &tx);
        // create form: typing, durations, all day, invalid range, valid submit (goes nowhere)
        if on("create") {
        handle(Act::Add, app, win, &tx); acts += 1;
        app.form.title = "Test FlashCal natif é 🎄".into();
        app.form.attendees = "a@b.c; d@e.f".into();
        app.form.location = "Dublin".into();
        for a in [Act::Dur(60), Act::ToggleAllDay, Act::ToggleAllDay, Act::ToggleTeams, Act::ToggleTeams, Act::CreateDate, Act::MonthNext, Act::PickDate(today + D::days(1))] {
            handle(a, app, win, &tx); acts += 1; frame(win, app, 2, &mut renders, &mut empty_hit_frames);
        }
        app.form.start = "15:00".into(); app.form.end = "14:00".into();
        handle(Act::Create, app, win, &tx); acts += 1;
        if round == 0 { checks.push(("create: end before start is refused".into(), app.form.error.is_some() && !app.form.busy)); }
        app.form.end = "16:30".into();
        handle(Act::Create, app, win, &tx); acts += 1;
        if round == 0 { checks.push(("create: valid form is sent to the worker".into(), app.form.busy && app.form.error.is_none())); }
        frame(win, app, 3, &mut renders, &mut empty_hit_frames);
        app.form.busy = false;
        handle(Act::CloseOverlay, app, win, &tx);
        frame(win, app, 2, &mut renders, &mut empty_hit_frames);
        }
        // hide / show like the hotkey, and a full release
        hide_and_trim(win); show(win, app, false, true); frame(win, app, 2, &mut renders, &mut empty_hit_frames);
        if round == 2 { hide(win); win.release_gpu(); show(win, app, false, true); frame(win, app, 2, &mut renders, &mut empty_hit_frames); }
        // FCR_ST_LEAK_KB: leaks that much per round, to prove the drift check goes red on a leak
        if let Some(kb) = std::env::var("FCR_ST_LEAK_KB").ok().and_then(|v| v.parse::<usize>().ok()) { std::mem::forget(vec![1u8; kb * 1024]); }
        // the sheets sent link requests to this (absent) worker: drop them like a worker would
        let _ = rx.try_iter().count();
        mem_rounds.push((mem_mb().0 * 10.0).round() / 10.0);
    }
    // invariants
    checks.push(("every frame produced clickable areas".into(), empty_hit_frames == 0));
    let first = app.cache.events.iter().position(|e| !e.is_all_day);
    if let Some(i) = first { handle(Act::Open(app.ek(i)), app, win, &tx); frame(win, app, 2, &mut renders, &mut empty_hit_frames); checks.push(("detail sheet exposes its close button".into(), win.hits.iter().any(|(_, a)| matches!(a, Act::CloseOverlay)))); handle(Act::CloseOverlay, app, win, &tx); }
    // 2.0.3: the sheet of an event without a link asks the worker for its invitation link and
    // shows "looking for the link" until the answer; the answer puts the Join button there
    if let Some(i) = app.cache.events.iter().position(|e| e.join_url.is_none() && !e.id.is_empty() && !e.is_cancelled && !e.calendar_id.as_deref().unwrap_or("").starts_with(ics::ID_PREFIX)) {
        let _ = rx.try_iter().count();
        let had = app.has_workiq;
        app.has_workiq = true;
        handle(Act::Open(app.ek(i)), app, win, &tx);
        let id = app.cache.events[i].id.clone();
        let asked = rx.try_iter().any(|c| matches!(c, mcp::Cmd::FindLink(ref x) if *x == id));
        frame(win, app, 2, &mut renders, &mut empty_hit_frames);
        // the sheet's own buttons only (the banner may show Join for a live meeting)
        let key = app.ek(i);
        let no_join = !win.hits.iter().any(|(_, a)| matches!(a, Act::Join(k) if *k == key));
        checks.push(("sheet without a link asks the worker for the invitation link".into(), asked && app.link_pending.as_deref() == Some(id.as_str()) && no_join));
        let saved = app.cache.events[i].clone();
        links::apply_one(&mut app.cache.events[i], Some("https://teams.microsoft.com/meet/2941234567890?p=AbCdEf123XyZ"));
        app.link_pending = None;
        frame(win, app, 2, &mut renders, &mut empty_hit_frames);
        let join = win.hits.iter().any(|(_, a)| matches!(a, Act::Join(k) if *k == key));
        let chat = win.hits.iter().any(|(_, a)| matches!(a, Act::Chat(k) if *k == key));
        checks.push(("a link found in the invitation shows Join, and no Chat without a thread id".into(), join && !chat));
        app.cache.events[i] = saved;
        app.has_workiq = had;
        handle(Act::CloseOverlay, app, win, &tx);
    }
    checks.push(("hotkey parser: Ctrl+Alt+C".into(), parse_hotkey("Ctrl+Alt+C") == Some((MOD_NOREPEAT | MOD_CONTROL | MOD_ALT, 'C' as u32))));
    checks.push(("time parser: 9, 930, 09:30, 2359, 2400".into(), parse_hm("9") == Some(540) && parse_hm("930") == Some(570) && parse_hm("09:30") == Some(570) && parse_hm("2359") == Some(1439) && parse_hm("2400").is_none()));
    checks.push(("month arithmetic across years".into(), add_months(chrono::NaiveDate::from_ymd_opt(2026, 12, 16).unwrap(), 1) == chrono::NaiveDate::from_ymd_opt(2027, 1, 1).unwrap() && add_months(chrono::NaiveDate::from_ymd_opt(2027, 1, 5).unwrap(), -1) == chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()));
    // visible-state drift (Direct2D/WARP caches live with the device) must stay small; the real
    // proof that nothing leaks is the release below, after thousands of frames. The WARP and
    // DirectWrite caches warm up for 7 to 18 rounds depending on the run (measured: every run
    // plateaus at 60-72 MB, 40 rounds included, and the released memory stays at 9-15 MB whatever
    // is skipped), and one sample swings by +-4 MB, so the drift is the least-squares slope of the
    // second half of the run, not two end points
    let n = mem_rounds.len();
    let drift = {
        let from = n / 2;
        let ys = &mem_rounds[from.min(n)..];
        let m = ys.len() as f64;
        if m < 3.0 { 0.0 } else {
            let xm = (m - 1.0) / 2.0;
            let ym = ys.iter().sum::<f64>() / m;
            let (mut sxy, mut sxx) = (0.0, 0.0);
            for (i, y) in ys.iter().enumerate() { let dx = i as f64 - xm; sxy += dx * (y - ym); sxx += dx * dx; }
            sxy / sxx
        }
    };
    // an x64 build run on an ARM64 PC: the x64 emulator keeps its translated code (and WARP's
    // x64 JIT output) in private memory, so the native thresholds do not apply; the values are
    // recorded and the bench floor (clear-only) shows the emulator's own share
    let emu = emulated();
    let tag = if emu { " [x64 emulated on ARM64: recorded, not judged]" } else { "" };
    // The same build measured 0.12 to 0.64 MB per round over six 40-round runs (WARP cache warm-up
    // sometimes runs past the midpoint), so 0.4 was a coin toss. A real leak is caught by the
    // release check below (it keeps everything the process leaked): with FCR_ST_LEAK_KB=600 over
    // 40 rounds it reads 35.2 MB (red) and this slope 1.04 (red at the 1.0 bar).
    checks.push((format!("drift while visible, second half of the run < 1.0 MB per round ({:.2}, {n} rounds){tag}", drift), drift < 1.0 || emu));
    hide_and_trim(win);
    let t = Instant::now();
    let mut msg = MSG::default();
    while t.elapsed().as_millis() < 2000 { unsafe { while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() { let _ = TranslateMessage(&msg); DispatchMessageW(&msg); } } std::thread::sleep(std::time::Duration::from_millis(20)); }
    let after_hide = (mem_mb().0 * 10.0).round() / 10.0;
    win.release_gpu();
    let t = Instant::now();
    while t.elapsed().as_millis() < 3000 { unsafe { while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() { let _ = TranslateMessage(&msg); DispatchMessageW(&msg); } } std::thread::sleep(std::time::Duration::from_millis(20)); }
    let after_release = (mem_mb().0 * 10.0).round() / 10.0;
    checks.push((format!("memory returns after release (< 20 MB, nothing leaked){tag}"), after_release < 20.0 || emu));
    // Hidden but not yet released (WARP device and its caches still alive): the same build reads
    // 42 to 54 MB from run to run (17 Dec, four 40-round runs of the previous commit and this
    // one), against 70 to 80 MB visible. 45 sat on that noise; the leak verdict is the release.
    checks.push((format!("memory after hide (< 60 MB){tag}"), after_hide < 60.0 || emu));
    let before_toast = mem_mb().0;
    let toast_check = notify::check();
    model::log(&format!("[selftest] toast check: {toast_check:?}"));
    checks.push(("toast XML and notifier build (nothing shown)".into(), toast_check.is_ok()));
    let toast_cost = ((mem_mb().0 - before_toast) * 10.0).round() / 10.0;
    let ok = checks.iter().all(|c| c.1);
    let res = serde_json::json!({
        "ok": ok,
        "emulatedX64OnArm64": emu,
        "seconds": (t0.elapsed().as_secs_f64() * 10.0).round() / 10.0,
        "renders": renders,
        "actions": acts,
        "privateMB_afterEachRound": mem_rounds,
        "privateMB_afterHide": after_hide,
        "privateMB_afterRelease": after_release,
        "privateMB_costOfToastStack": toast_cost,
        "checks": checks.iter().map(|(k, v)| serde_json::json!({ "check": k, "pass": v })).collect::<Vec<_>>(),
    });
    let _ = std::fs::write(out, serde_json::to_vec_pretty(&res).unwrap());
    unsafe { let _ = DestroyWindow(win.hwnd); }
}

/// true for an x64 build running under the x64 emulator of an ARM64 PC
pub fn emulated() -> bool {
    if !cfg!(target_arch = "x86_64") { return false; }
    let (mut pm, mut nm) = (windows::Win32::System::SystemInformation::IMAGE_FILE_MACHINE::default(), windows::Win32::System::SystemInformation::IMAGE_FILE_MACHINE::default());
    unsafe { IsWow64Process2(GetCurrentProcess(), &mut pm, Some(&mut nm)).is_ok() && nm == windows::Win32::System::SystemInformation::IMAGE_FILE_MACHINE_ARM64 }
}

/// Real worker, real workiq: sync, kill the workiq child behind its back, sync again.
/// The worker must restart the child by itself and deliver fresh data.
pub fn test_recovery(out: &str) {
    use std::sync::{Arc, Mutex};
    let st = model::load_settings();
    let (mut c, _) = model::load_cache();
    c.finalize();
    let inbox: Arc<Mutex<Vec<mcp::Msg>>> = Arc::new(Mutex::new(vec![]));
    let worker = mcp::spawn_worker(st, c, inbox.clone(), || {});
    let wait = |inbox: &Arc<Mutex<Vec<mcp::Msg>>>| -> (String, u128) {
        let t = Instant::now();
        loop {
            // the sync's answer; invitation links read after it are not one
            let msgs: Vec<mcp::Msg> = std::mem::take(&mut *inbox.lock().unwrap());
            for m in msgs {
                match m { mcp::Msg::Synced(c, ms, _) => return (format!("ok {} events", c.events.len()), ms), mcp::Msg::Failed(e) => return (format!("failed: {e}"), 0), _ => {} }
            }
            if t.elapsed().as_secs() > 90 { return ("timeout".into(), 0); }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    };
    // the flyout on screen: the child stays warm between commands, so the kill hits a live one
    mcp::UI_VISIBLE.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = worker.send(mcp::Cmd::Sync(false));
    let first = wait(&inbox);
    let pid1 = mcp::LAST_CHILD_PID.load(std::sync::atomic::Ordering::SeqCst);
    unsafe {
        use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
        if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid1) { let _ = TerminateProcess(h, 1); let _ = windows::Win32::Foundation::CloseHandle(h); }
    }
    std::thread::sleep(std::time::Duration::from_millis(500));
    let _ = worker.send(mcp::Cmd::Sync(false));
    let second = wait(&inbox);
    let pid2 = mcp::LAST_CHILD_PID.load(std::sync::atomic::Ordering::SeqCst);
    // hidden: a background sync closes the child once it is done (2.0.6), the next one starts it
    mcp::UI_VISIBLE.store(false, std::sync::atomic::Ordering::SeqCst);
    let _ = worker.send(mcp::Cmd::Sync(false));
    let third = wait(&inbox);
    let pid3 = mcp::LAST_CHILD_PID.load(std::sync::atomic::Ordering::SeqCst);
    let t = Instant::now();
    let closed_ms = unsafe {
        use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
        match OpenProcess(PROCESS_SYNCHRONIZE, false, pid3) {
            Ok(h) => { let r = WaitForSingleObject(h, 10_000); let _ = windows::Win32::Foundation::CloseHandle(h); (r == windows::Win32::Foundation::WAIT_OBJECT_0).then(|| t.elapsed().as_millis()) }
            Err(_) => Some(0),
        }
    };
    let _ = worker.send(mcp::Cmd::Quit(None));
    let res = serde_json::json!({
        "firstSync": first.0, "firstMs": first.1, "killedPid": pid1,
        "afterKill": second.0, "afterKillMs": second.1, "newPid": pid2,
        "hiddenSync": third.0, "hiddenSyncMs": third.1, "hiddenPid": pid3, "closedAfterHiddenSyncMs": closed_ms,
        "pass": first.0.starts_with("ok") && second.0.starts_with("ok") && pid1 != pid2 && third.0.starts_with("ok") && closed_ms.map(|m| m <= 2000).unwrap_or(false),
    });
    let _ = std::fs::write(out, serde_json::to_vec_pretty(&res).unwrap());
}

/// --ics-dump <dir> <out.json> <start> <end>: the ICS port on test feeds, same JSON shape as
/// the v1.3 parity harness (scripts/ics_parity.py compares both)
pub fn ics_dump(a: &[String]) {
    let (dir, out) = (&a[0], &a[1]);
    let ts = |s: &str| chrono::DateTime::parse_from_rfc3339(s).map(|d| d.timestamp()).unwrap_or(0);
    let v = ics_dump_value(std::path::Path::new(dir), ts(&a[2]), ts(&a[3]), true);
    let _ = std::fs::write(out, serde_json::to_vec_pretty(&v).unwrap());
}

/// Each feed of a folder parsed and expanded over [start, end), plus the URL rules on
/// ../urls.txt: what tests/golden/ics-*.json freeze (without the timings)
pub fn ics_dump_value(dir: &std::path::Path, start: i64, end: i64, timings: bool) -> serde_json::Value {
    let mut files: Vec<_> = std::fs::read_dir(dir).map(|r| r.filter_map(|e| e.ok()).map(|e| e.path()).collect()).unwrap_or_default();
    files.sort();
    let mut feeds = serde_json::Map::new();
    for f in files {
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        let t0 = Instant::now();
        let text = std::fs::read(&f).map(|b| String::from_utf8_lossy(&b).to_string()).unwrap_or_default();
        let v = match ics::parse(&text) {
            Ok(feed) => {
                let mut evs = ics::expand(&feed, "ics:test", "preset4", start, end);
                evs.sort_by(|x, y| (x.s, x.e, &x.id).cmp(&(y.s, y.e, &y.id)));
                serde_json::json!({ "name": ics::calendar_name(&feed), "ms": t0.elapsed().as_millis() as u64, "events": evs })
            }
            Err(e) => serde_json::json!({ "error": e, "ms": t0.elapsed().as_millis() as u64 }),
        };
        let mut v = v;
        if !timings { if let Some(o) = v.as_object_mut() { o.remove("ms"); } }
        feeds.insert(name, v);
    }
    let urls: Vec<serde_json::Value> = std::fs::read_to_string(dir.join("..").join("urls.txt")).unwrap_or_default().lines().map(|u| {
        let m = ics::extract_meeting_url(&[Some(u)]);
        serde_json::json!({ "input": u, "feed": ics::normalize_feed_url(u), "meeting": m, "web": ics::sanitize_https_url(u), "teams": m.as_deref().and_then(ics::teams_deep_link) })
    }).collect();
    serde_json::json!({ "feeds": feeds, "urls": urls })
}

/// --ics-probe <url> <out.json>: real download through WinHTTP, twice (the second one must be
/// answered from the ETag / Last-Modified cache when the server supports it). Nothing saved.
pub fn ics_probe(url: &str, out: &str) {
    let t0 = Instant::now();
    let mut h = net::WinHttp::new().expect("winhttp");
    let first = feeds::download(&mut h, url, None, None);
    let ms1 = t0.elapsed().as_millis();
    let (n, name, etag, lm, size) = match &first {
        Ok(feeds::Got::Fresh(t, e, l)) => {
            let f = ics::parse(t).ok();
            let (a, b) = feeds::window();
            (f.as_ref().map(|f| ics::expand(f, "ics:probe", "preset4", a, b).len()).unwrap_or(0), f.as_ref().and_then(ics::calendar_name), e.clone(), l.clone(), t.len())
        }
        _ => (0, None, None, None, 0),
    };
    let t1 = Instant::now();
    let second = if etag.is_some() || lm.is_some() { Some(feeds::download(&mut h, url, etag.as_deref(), lm.as_deref())) } else { None };
    let res = serde_json::json!({
        "host": ics::host_hint(&ics::normalize_feed_url(url).unwrap_or_default()), "ok": first.is_ok(), "error": first.as_ref().err(), "ms": ms1, "bytes": size,
        "eventsInWindow": n, "name": name, "etag": etag.is_some(), "lastModified": lm.is_some(),
        "secondRequest": second.map(|r| match r { Ok(feeds::Got::NotModified) => "304 not modified".to_string(), Ok(_) => "200 full".to_string(), Err(e) => e }), "secondMs": t1.elapsed().as_millis(),
    });
    let _ = std::fs::write(out, serde_json::to_vec_pretty(&res).unwrap());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn proof_modes_run_only_in_a_sandboxed_data_folder() {
        let real = Some(Path::new(r"C:\Users\<user>\AppData\Local"));
        assert!(!sandboxed(real, real), "the user's own folder");
        assert!(!sandboxed(Some(Path::new(r"c:\users\<user>\appdata\local\")), real), "same folder, other case, trailing slash");
        assert!(sandboxed(Some(Path::new(r"C:\scratch\fc-proof-arm64\Local")), real), "a sandbox");
        assert!(!sandboxed(None, real), "no LOCALAPPDATA: unknown, refused");
        assert!(!sandboxed(Some(Path::new(r"C:\scratch\Local")), None), "the real folder unknown: refused");
    }
}

#[cfg(test)]
mod golden {
    //! Frozen outputs in tests/golden/. Each one was checked against FlashCal v1.3 itself when it
    //! was frozen (2.0.6: v1.3's layout.js through Node, v1.3's Ical.Net parser through .NET), with
    //! 0 differences apart from the intentional ones of the CHANGELOG. So v1.3, .NET and Node are
    //! no longer needed to prove the port. Times depend on the local time zone: a golden is
    //! compared where the zone gives the UTC offsets it was frozen with. Elsewhere it is skipped
    //! with a note, and FCR_GOLDEN_STRICT=1 (the proof run) makes that a failure.
    //! FCR_GOLDEN_WRITE=1 writes them again (then check them against v1.3 before committing).
    use super::*;
    use chrono::{Duration, NaiveDate, TimeZone};
    use serde_json::{Value, json};
    use std::path::PathBuf;

    fn root() -> PathBuf { PathBuf::from(env!("CARGO_MANIFEST_DIR")) }
    fn read(p: &std::path::Path) -> Option<Value> { std::fs::read(p).ok().and_then(|b| serde_json::from_slice(b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&b)).ok()) }
    fn writing() -> bool { std::env::var("FCR_GOLDEN_WRITE").is_ok() }
    fn strict() -> bool { std::env::var("FCR_GOLDEN_STRICT").is_ok() }
    /// local UTC offset (s) every 6 hours from `start` (unix s) to `end`
    fn zone(start: i64, end: i64) -> Vec<i32> {
        (0..).map(|k| start + k * 6 * 3600).take_while(|&t| t <= end).map(|t| Local.timestamp_opt(t, 0).unwrap().offset().local_minus_utc()).collect()
    }
    /// compared here? (same offsets as when frozen)
    fn same_zone(name: &str, g: &Value, z: &[i32]) -> bool {
        let frozen: Vec<i32> = g["zone"].as_array().map(|a| a.iter().filter_map(|x| x.as_i64()).map(|x| x as i32).collect()).unwrap_or_default();
        if frozen == z { return true; }
        assert!(!strict(), "golden {name}: the local time zone differs from the one it was frozen in");
        println!("golden {name}: skipped (local time zone differs from the frozen one)");
        false
    }
    fn day_ts(d: NaiveDate) -> i64 { d.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp() }

    /// (fixture, settings when frozen): the settings of a golden are read back from its state
    fn layout_cases() -> Vec<(&'static str, model::Settings)> {
        let mut synth = model::Settings::default();
        synth.enabled_calendar_ids = vec!["cal-work".into(), "ics:synth1".into()];
        synth.show_declined = false;
        synth.workday_start_hour = 8;
        synth.workday_end_hour = 18;
        synth.min_free_slot_minutes = 45;
        vec![("readme_demo", model::Settings::default()), ("edge_cases", model::Settings::default()), ("layout_synth", synth)]
    }

    fn settings_of(g: &Value) -> model::Settings {
        let s = &g["state"];
        let mut st = model::Settings::default();
        st.enabled_calendar_ids = s["enabledCalendarIds"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        st.show_declined = s["showDeclined"].as_bool().unwrap_or(true);
        st.workday_start_hour = s["workdayStartHour"].as_u64().unwrap_or(9) as u32;
        st.workday_end_hour = s["workdayEndHour"].as_u64().unwrap_or(18) as u32;
        st.min_free_slot_minutes = s["minFreeSlotMinutes"].as_u64().unwrap_or(30) as u32;
        st
    }

    /// same checks as the v1.3 parity script (scripts/parity.mjs of 2.0.5): (checks, differences)
    fn layout_diff(g: &Value, r: &Value) -> (usize, Vec<String>) {
        let (mut n, mut d) = (0usize, vec![]);
        let mut chk = |ok: bool, what: String| { n += 1; if !ok { d.push(what); } };
        let near = |a: &Value, b: &Value| match (a.as_f64(), b.as_f64()) { (Some(x), Some(y)) => (x - y).abs() < 0.02, _ => a == b };
        let (gd, rd) = (g["days"].as_array().cloned().unwrap_or_default(), r["days"].as_array().cloned().unwrap_or_default());
        chk(gd.len() == rd.len(), format!("days {} vs {}", gd.len(), rd.len()));
        for (a, b) in gd.iter().zip(rd.iter()) {
            let date = a["date"].as_str().unwrap_or("?").to_string();
            chk(a["date"] == b["date"] && a["allDay"] == b["allDay"], format!("{date} allDay"));
            let (pa, pb) = (a["placed"].as_array().cloned().unwrap_or_default(), b["placed"].as_array().cloned().unwrap_or_default());
            chk(pa.len() == pb.len() && pa.iter().zip(pb.iter()).all(|(x, y)| x["id"] == y["id"] && near(&x["top"], &y["top"]) && near(&x["height"], &y["height"]) && x["lane"] == y["lane"] && x["lanes"] == y["lanes"] && x["span"] == y["span"]), format!("{date} placed"));
            for k in 0..a["next"].as_array().map(|x| x.len()).unwrap_or(0) { chk(a["next"][k] == b["next"][k], format!("{date} next {k}")); }
            for k in 0..a["slots"].as_array().map(|x| x.len()).unwrap_or(0) { chk(a["slots"][k] == b["slots"][k], format!("{date} slots {k}")); }
            chk(a["agenda"] == b["agenda"], format!("{date} agenda"));
            if let Some(m) = a["dates"].as_object() { for (lang, v) in m { for k in 0..v.as_array().map(|x| x.len()).unwrap_or(0) { chk(v[k] == b["dates"][lang][k], format!("{date} date text {lang} {k}")); } } }
        }
        for k in 0..g["searches"].as_array().map(|x| x.len()).unwrap_or(0) { chk(g["searches"][k] == r["searches"][k], format!("search {k}")); }
        chk(g["titlesSorted"] == r["titlesSorted"], "title order".into());
        (n, d)
    }

    #[test]
    fn golden_layout_matches_the_frozen_v13_layout() {
        let mut ran = 0;
        for (name, st0) in layout_cases() {
            let fx = root().join("tests").join("fixtures").join(format!("{name}.json"));
            let gp = root().join("tests").join("golden").join(format!("layout-{name}.json"));
            // the public tree leaves out the private fixture and its golden
            let Some(cache) = read(&fx).and_then(|v| serde_json::from_value::<model::Cache>(v).ok()) else { assert!(!strict() || name == "edge_cases" && !gp.exists(), "fixture {name} unreadable"); continue };
            let st = if writing() { st0 } else { match read(&gp) { Some(g) => settings_of(&g), None => panic!("golden {name}: tests/golden/layout-{name}.json missing") } };
            let mut r = layout_dump(cache, &st);
            let days = r["days"].as_array().cloned().unwrap_or_default();
            let d0 = days.first().and_then(|d| d["date"].as_str()).and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()).unwrap();
            let z = zone(day_ts(d0) - 86_400, day_ts(d0 + Duration::days(days.len() as i64 + 1)));
            if writing() {
                r["zone"] = json!(z);
                std::fs::create_dir_all(gp.parent().unwrap()).unwrap();
                std::fs::write(&gp, serde_json::to_vec_pretty(&r).unwrap()).unwrap();
                continue;
            }
            let g = read(&gp).unwrap();
            if !same_zone(name, &g, &z) { continue; }
            let (n, d) = layout_diff(&g, &r);
            println!("golden layout {name}: days {}, checks {n}, differences {}", days.len(), d.len());
            assert!(d.is_empty(), "golden layout {name}: {} differences, first {:?}", d.len(), &d[..d.len().min(8)]);
            ran += 1;
        }
        assert!(writing() || ran > 0 || !strict());
    }

    /// (set, window) as in the v1.3 parity run of 2.0.5 (scripts/ics_parity.sh)
    const ICS_SETS: [(&str, &str, &str); 3] = [("ics", "2026-12-09T00:00:00Z", "2027-01-20T00:00:00Z"), ("ics-dst", "2027-02-25T00:00:00Z", "2027-04-30T00:00:00Z"), ("ics-v13-fails", "2026-12-09T00:00:00Z", "2027-01-20T00:00:00Z")];

    /// same counting as the v1.3 parity script (scripts/ics_parity.py of 2.0.5), stricter compare
    /// (every field of every event): (checks, differences)
    fn ics_diff(g: &Value, r: &Value) -> (usize, Vec<String>) {
        let (mut n, mut d) = (0usize, vec![]);
        let (gf, rf) = (g["feeds"].as_object().cloned().unwrap_or_default(), r["feeds"].as_object().cloned().unwrap_or_default());
        let mut names: Vec<&String> = gf.keys().chain(rf.keys()).collect();
        names.sort(); names.dedup();
        for name in names {
            let (a, b) = (&gf.get(name.as_str()).cloned().unwrap_or(Value::Null), &rf.get(name.as_str()).cloned().unwrap_or(Value::Null));
            if a.is_null() || b.is_null() { n += 1; d.push(format!("{name}: missing feed")); continue; }
            if a.get("error").is_some() || b.get("error").is_some() { n += 1; if a.get("error") != b.get("error") { d.push(format!("{name}: error")); } continue; }
            if a["name"] != b["name"] { d.push(format!("{name}: calendar name")); }
            let ev = |x: &Value| x["events"].as_array().cloned().unwrap_or_default().into_iter().map(|e| (e["id"].as_str().unwrap_or("").to_string(), e)).collect::<std::collections::BTreeMap<_, _>>();
            let (ea, eb) = (ev(a), ev(b));
            let mut ids: Vec<&String> = ea.keys().chain(eb.keys()).collect();
            ids.sort(); ids.dedup();
            for id in ids { n += 1; if ea.get(id) != eb.get(id) { d.push(format!("{name}: {id}")); } }
        }
        let (ua, ub) = (g["urls"].as_array().cloned().unwrap_or_default(), r["urls"].as_array().cloned().unwrap_or_default());
        if ua.len() != ub.len() { d.push(format!("urls {} vs {}", ua.len(), ub.len())); }
        for (a, b) in ua.iter().zip(ub.iter()) { for k in ["feed", "meeting", "web", "teams"] { n += 1; if a["input"] != b["input"] || a[k] != b[k] { d.push(format!("url {} {k}", a["input"])); } } }
        (n, d)
    }

    #[test]
    fn golden_ics_matches_the_frozen_v13_parser() {
        let ts = |s: &str| chrono::DateTime::parse_from_rfc3339(s).unwrap().timestamp();
        let mut ran = 0;
        for (set, a, b) in ICS_SETS {
            let gp = root().join("tests").join("golden").join(format!("{set}.json"));
            let mut r = ics_dump_value(&root().join("tests").join(set), ts(a), ts(b), false);
            let z = zone(ts(a) - 86_400, ts(b) + 86_400);
            if writing() {
                r["zone"] = json!(z);
                std::fs::create_dir_all(gp.parent().unwrap()).unwrap();
                std::fs::write(&gp, serde_json::to_vec_pretty(&r).unwrap()).unwrap();
                continue;
            }
            let g = read(&gp).unwrap_or_else(|| panic!("golden {set}: tests/golden/{set}.json missing"));
            if !same_zone(set, &g, &z) { continue; }
            let (n, d) = ics_diff(&g, &r);
            println!("golden ICS {set}: checks {n}, differences {}", d.len());
            assert!(d.is_empty(), "golden ICS {set}: {} differences, first {:?}", d.len(), &d[..d.len().min(8)]);
            ran += 1;
        }
        assert!(writing() || ran > 0 || !strict());
    }
}
