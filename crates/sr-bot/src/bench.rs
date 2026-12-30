//! Offline benchmark harness (`--bench <golden_dir> [idle_ms]`) matching `bench_tier1.mjs`.
//!
//! Renders all 8 charts via `sr_render::RenderWorkerPool` (`current_exe --render-worker`) so
//! `resvg`/`fontdb` stay completely isolated inside the idle-exiting render worker subprocess.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use sonic_rs::{JsonContainerTrait, JsonValueTrait};
use sr_core::domain::BoxError;
use sr_core::xml::parse_rss_or_atom_entries;
use sr_cs2::{
    build_cs2_map_data_chart_svg, build_cs2_series_mvp_card_svg, create_empty_cs2_chart_assets,
    parse_dust2_match_html, Cs2MatchOverrides,
};
use sr_epl::summary::parse_epl_match_summary_str;
use sr_nba::summary::parse_nba_game_summary_str;
use sr_render::{RenderWorkerPool, WorkerPoolConfig, DEFAULT_WORKER_IDLE_TIMEOUT_MS};
use sr_valorant::{
    build_valorant_map_data_chart_svg, build_valorant_map_mvp_card_svg,
    build_valorant_map_stats_chart_svg, build_valorant_series_mvp_card_svg,
    create_empty_valorant_chart_assets, parse_vlr_match_html, ParseVlrMatchOptions,
};

fn mib(bytes: u64) -> f64 {
    ((bytes as f64) / (1024.0 * 1024.0) * 100.0).round() / 100.0
}

fn round2(n: f64) -> f64 {
    (n * 100.0).round() / 100.0
}

fn median(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 0 {
        (sorted[mid - 1] + sorted[mid]) / 2.0
    } else {
        sorted[mid]
    }
}

#[cfg(target_os = "linux")]
fn get_process_rss_bytes(pid: u32) -> Option<u64> {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kb * 1024);
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn is_process_alive(pid: u32) -> bool {
    let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    let Some(close_paren) = stat.rfind(')') else {
        return false;
    };
    let state = stat[close_paren + 1..].trim_start().chars().next();
    matches!(state, Some(c) if c != 'Z' && c != 'X' && c != 'x')
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
fn get_process_rss_bytes(pid: u32) -> Option<u64> {
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};

    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

    #[repr(C)]
    #[allow(non_snake_case)]
    struct ProcessMemoryCounters {
        cb: u32,
        PageFaultCount: u32,
        PeakWorkingSetSize: usize,
        WorkingSetSize: usize,
        QuotaPeakPagedPoolUsage: usize,
        QuotaPagedPoolUsage: usize,
        QuotaPeakNonPagedPoolUsage: usize,
        QuotaNonPagedPoolUsage: usize,
        PagefileUsage: usize,
        PeakPagefileUsage: usize,
    }

    extern "system" {
        fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> *mut c_void;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn K32GetProcessMemoryInfo(
            process: *mut c_void,
            counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }

    // SAFETY: Standard Win32 query on a valid PID; handle is always closed before returning.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut counters: ProcessMemoryCounters = zeroed();
        counters.cb = size_of::<ProcessMemoryCounters>() as u32;
        let ok = K32GetProcessMemoryInfo(handle, &mut counters, counters.cb);
        let _ = CloseHandle(handle);
        if ok != 0 {
            Some(counters.WorkingSetSize as u64)
        } else {
            None
        }
    }
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
fn is_process_alive(pid: u32) -> bool {
    use std::ffi::c_void;

    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const STILL_ACTIVE: u32 = 259;

    extern "system" {
        fn OpenProcess(desired_access: u32, inherit_handle: i32, process_id: u32) -> *mut c_void;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn GetExitCodeProcess(process: *mut c_void, exit_code: *mut u32) -> i32;
    }

    // SAFETY: Standard Win32 query on a valid PID; handle is always closed before returning.
    // Checking GetExitCodeProcess avoids false positives from exited process objects still held open.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return false;
        }
        let mut exit_code: u32 = 0;
        let ok = GetExitCodeProcess(handle, &mut exit_code);
        let _ = CloseHandle(handle);
        ok != 0 && exit_code == STILL_ACTIVE
    }
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn get_process_rss_bytes(_pid: u32) -> Option<u64> {
    None
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn is_process_alive(_pid: u32) -> bool {
    false
}

fn build_sample_rss_xml() -> String {
    let mut items = String::with_capacity(6400);
    for i in 0..20usize {
        let day = 1 + (i % 28);
        let hour = i % 24;
        let id = 40_000_000 + i;
        items.push_str(&format!(
            "  <item>\n    <title>Breaking: Team {i} trades Star Player #{i} &amp; picks &apos;2027&apos; - ESPN</title>\n    <link>https://www.espn.com/nba/story/_/id/{id}?utm_source=rss&amp;ref=feed</link>\n    <pubDate>Tue, {day:02} Dec 2026 {hour:02}:30:00 GMT</pubDate>\n    <guid>espn-item-{id}</guid>\n  </item>\n"
        ));
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<rss version=\"2.0\"><channel><title>Sports News</title>\n{items}</channel></rss>"
    )
}

fn resolve_fixture_path(dir: &Path, filename: &str) -> Result<std::path::PathBuf, BoxError> {
    let primary = dir.join(filename);
    if primary.exists() {
        return Ok(primary);
    }
    let fallback = Path::new("fixtures").join(filename);
    if fallback.exists() {
        return Ok(fallback);
    }
    Err(format!(
        "Fixture not found: {} (or {})",
        primary.display(),
        fallback.display()
    )
    .into())
}

pub async fn run_bench_cli(args: &[String]) -> Result<(), BoxError> {
    let t_start = Instant::now();
    let bench_idx = args
        .iter()
        .position(|a| a == "--bench")
        .ok_or("Missing --bench flag")?;
    let golden_dir_arg = args
        .get(bench_idx + 1)
        .map(String::as_str)
        .unwrap_or("fixtures");
    let idle_ms: u64 = args
        .get(bench_idx + 2)
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(DEFAULT_WORKER_IDLE_TIMEOUT_MS);

    let golden_dir = Path::new(golden_dir_arg);
    let pool_config =
        WorkerPoolConfig::current_exe()?.with_idle_timeout(Duration::from_millis(idle_ms));
    let pool = RenderWorkerPool::with_config(pool_config);
    let startup_ms = t_start.elapsed().as_secs_f64() * 1000.0;
    let self_pid = std::process::id();
    let idle_rss_bytes = get_process_rss_bytes(self_pid).unwrap_or(0);

    let val_series = {
        let val_html = fs::read_to_string(resolve_fixture_path(
            golden_dir,
            "valorant-vlr-100t-fnc-2026.html",
        )?)?;
        parse_vlr_match_html(
            &val_html,
            &ParseVlrMatchOptions {
                match_id: "vlr:803557".to_owned(),
                tournament_name: None,
                scheduled_start_utc: None,
            },
        )
    };
    let cs2_series = {
        let cs2_html = fs::read_to_string(resolve_fixture_path(
            golden_dir,
            "cs2-dust2-navi-furia-2026.html",
        )?)?;
        parse_dust2_match_html(&cs2_html, "dust2:2400796", &Cs2MatchOverrides::default())
    };
    let val_assets = create_empty_valorant_chart_assets();
    let cs2_assets = create_empty_cs2_chart_assets();

    let jobs: Vec<(&str, String)> = vec![
        (
            "valorant_map1_stats",
            build_valorant_map_stats_chart_svg(&val_series, 1, &val_assets)?,
        ),
        (
            "valorant_map1_players",
            build_valorant_map_data_chart_svg(&val_series, 1, &val_assets)?,
        ),
        (
            "valorant_map1_mvp",
            build_valorant_map_mvp_card_svg(&val_series, 1, &val_assets)
                .ok_or("Missing Valorant map 1 MVP SVG")?,
        ),
        (
            "valorant_series_mvp",
            build_valorant_series_mvp_card_svg(&val_series, &val_assets)
                .ok_or("Missing Valorant series MVP SVG")?,
        ),
        (
            "cs2_map1_data",
            build_cs2_map_data_chart_svg(&cs2_series, 1, &cs2_assets)
                .map_err(|e| -> BoxError { e.into() })?,
        ),
        (
            "cs2_map2_data",
            build_cs2_map_data_chart_svg(&cs2_series, 2, &cs2_assets)
                .map_err(|e| -> BoxError { e.into() })?,
        ),
        (
            "cs2_map3_data",
            build_cs2_map_data_chart_svg(&cs2_series, 3, &cs2_assets)
                .map_err(|e| -> BoxError { e.into() })?,
        ),
        (
            "cs2_series_mvp",
            build_cs2_series_mvp_card_svg(&cs2_series, &cs2_assets)
                .ok_or("Missing CS2 series MVP SVG")?,
        ),
    ];
    drop(val_series);
    drop(cs2_series);
    drop(val_assets);
    drop(cs2_assets);

    let total_jobs = jobs.len();
    let mut render_results = Vec::with_capacity(total_jobs);
    let mut main_peak_rss = idle_rss_bytes;
    let mut worker_pid: Option<u32> = None;
    let mut worker_ws_samples = Vec::new();
    let mut worker_peak_ws = 0u64;
    let mut all_same_pid = true;

    for (idx, (name, svg)) in jobs.iter().enumerate() {
        let t0 = Instant::now();
        let png = pool.render_svg(svg).await?;
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        let bytes_len = png.len();
        drop(png);
        let main_rss = get_process_rss_bytes(self_pid).unwrap_or(0);
        if main_rss > main_peak_rss {
            main_peak_rss = main_rss;
        }
        let pid = pool.worker_pid();
        if worker_pid.is_none() {
            worker_pid = pid;
        } else if pid != worker_pid {
            all_same_pid = false;
        }
        render_results.push(json!({
            "index": idx + 1,
            "name": name,
            "bytes": bytes_len,
            "ms": round2(ms),
            "mainRssMiB": mib(main_rss),
            "workerPid": pid,
        }));
        if idx == 0 || idx + 1 == total_jobs {
            if let Some(wpid) = pid {
                if let Some(ws) = get_process_rss_bytes(wpid) {
                    if ws > worker_peak_ws {
                        worker_peak_ws = ws;
                    }
                    worker_ws_samples.push(json!({
                        "afterChart": idx + 1,
                        "pid": wpid,
                        "wsBytes": ws,
                        "wsMiB": mib(ws),
                    }));
                }
            }
        }
    }

    let cold_ms = render_results[0]["ms"].as_f64().unwrap_or(0.0);
    let warm_times: Vec<f64> = render_results[1..]
        .iter()
        .filter_map(|r| r["ms"].as_f64())
        .collect();
    let warm_mean = if warm_times.is_empty() {
        0.0
    } else {
        warm_times.iter().sum::<f64>() / warm_times.len() as f64
    };
    let warm_min = warm_times.iter().copied().fold(f64::INFINITY, f64::min);
    let warm_max = warm_times.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let total_burst_ms: f64 = render_results.iter().filter_map(|r| r["ms"].as_f64()).sum();

    let svg_refs: Vec<&str> = jobs.iter().map(|(_, s)| s.as_str()).collect();
    let t_batch = Instant::now();
    let batch_pngs = pool.render_svg_batch(&svg_refs).await?;
    let batch_total_ms = t_batch.elapsed().as_secs_f64() * 1000.0;
    if batch_pngs.len() != total_jobs {
        return Err(format!(
            "render_svg_batch returned {} PNGs, expected {total_jobs}",
            batch_pngs.len()
        )
        .into());
    }
    let batch_bytes: Vec<usize> = batch_pngs.iter().map(Vec::len).collect();
    drop(batch_pngs);
    drop(svg_refs);
    drop(jobs);
    let batch_worker_pid = pool.worker_pid();
    let batch_main_rss = get_process_rss_bytes(self_pid).unwrap_or(0);
    let batch_worker_ws = batch_worker_pid
        .and_then(get_process_rss_bytes)
        .unwrap_or(0);

    let t_idle_wait = Instant::now();
    let deadline = t_idle_wait + Duration::from_millis(idle_ms.saturating_add(10_000));
    while pool.worker_pid().is_some() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let idle_exit_elapsed_ms = t_idle_wait.elapsed().as_secs_f64() * 1000.0;
    let pid_after_exit = pool.worker_pid();
    let os_alive_after_exit = worker_pid.map(is_process_alive).unwrap_or(false);
    let post_exit_rss = get_process_rss_bytes(self_pid).unwrap_or(0);

    let rss_xml = build_sample_rss_xml();
    let rss_start = Instant::now();
    let mut rss_total_items = 0usize;
    for _ in 0..100 {
        let entries = parse_rss_or_atom_entries(&rss_xml, 20);
        rss_total_items += entries.len();
    }
    let rss_100_ms = rss_start.elapsed().as_secs_f64() * 1000.0;
    drop(rss_xml);

    let nba_json_text = fs::read_to_string(resolve_fixture_path(
        golden_dir,
        "espn-nba-lakers-pelicans-20261215.json",
    )?)?;
    let nba_raw_start = Instant::now();
    let mut nba_json_sink = 0usize;
    for _ in 0..100 {
        let parsed = sonic_rs::parse_value(nba_json_text.as_str())?;
        nba_json_sink += parsed
            .get("boxscore")
            .and_then(|b| b.get("teams"))
            .and_then(|t| t.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
    }
    let nba_raw_100_ms = nba_raw_start.elapsed().as_secs_f64() * 1000.0;

    let nba_serde_start = Instant::now();
    let mut nba_serde_sink = 0usize;
    for _ in 0..100 {
        let parsed: Value = serde_json::from_str(&nba_json_text)?;
        nba_serde_sink += parsed["boxscore"]["teams"]
            .as_array()
            .map(|a| a.len())
            .unwrap_or(0);
    }
    let nba_serde_100_ms = nba_serde_start.elapsed().as_secs_f64() * 1000.0;

    let nba_parse_start = Instant::now();
    let mut nba_parse_sink = 0usize;
    for _ in 0..100 {
        let summary = parse_nba_game_summary_str(&nba_json_text, "401910114", false)?;
        nba_parse_sink += summary.shots.len();
    }
    let nba_typed_100_ms = nba_parse_start.elapsed().as_secs_f64() * 1000.0;
    drop(nba_json_text);

    let epl_json_text = fs::read_to_string(resolve_fixture_path(
        golden_dir,
        "espn-epl-arsenal-bournemouth-20261213.json",
    )?)?;
    let epl_parse_start = Instant::now();
    let mut epl_parse_sink = 0usize;
    for _ in 0..100 {
        let summary = parse_epl_match_summary_str(&epl_json_text, "401878746", "eng.1", false)?;
        epl_parse_sink += summary.key_events.len();
    }
    let epl_typed_100_ms = epl_parse_start.elapsed().as_secs_f64() * 1000.0;
    drop(epl_json_text);

    let post_parse_rss = get_process_rss_bytes(self_pid).unwrap_or(0);

    let summary = json!({
        "runtime": "rust-sport-reporter",
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "mainPid": self_pid,
        "defaultWorkerIdleMs": idle_ms,
        "startup": {
            "initMs": round2(startup_ms),
            "idleRssBytes": idle_rss_bytes,
            "idleRssMiB": mib(idle_rss_bytes),
        },
        "burst8Charts": {
            "coldRenderMs": cold_ms,
            "warmRenderTimesMs": warm_times,
            "warmMeanMs": round2(warm_mean),
            "warmMedianMs": round2(median(&warm_times)),
            "warmMinMs": round2(warm_min),
            "warmMaxMs": round2(warm_max),
            "totalBurstMs": round2(total_burst_ms),
            "mainPeakRssMiB": mib(main_peak_rss),
            "workerPid": worker_pid,
            "workerWsSamples": worker_ws_samples,
            "workerPeakWsMiB": mib(worker_peak_ws),
            "combinedPeakMiB": mib(main_peak_rss + worker_peak_ws),
            "allReusedSameWorkerPid": all_same_pid,
            "perChart": render_results,
        },
        "burst8ChartsConcurrent": {
            "totalBatchMs": round2(batch_total_ms),
            "chartCount": batch_bytes.len(),
            "bytesPerChart": batch_bytes,
            "workerPid": batch_worker_pid,
            "reusedSameWorkerPid": batch_worker_pid == worker_pid,
            "mainRssAfterMiB": mib(batch_main_rss),
            "workerWsAfterMiB": mib(batch_worker_ws),
            "combinedAfterMiB": mib(batch_main_rss + batch_worker_ws),
        },
        "postIdleExit": {
            "idleExitElapsedMs": round2(idle_exit_elapsed_ms),
            "trackedWorkerPidAfterExit": pid_after_exit,
            "workerOsProcessAliveAfterExit": os_alive_after_exit,
            "mainRssAfterExitMiB": mib(post_exit_rss),
        },
        "parse100x": {
            "rssXml100xMs": round2(rss_100_ms),
            "rssItemsParsed": rss_total_items,
            "nbaJsonParseOnly100xMs": round2(nba_raw_100_ms),
            "nbaJsonParser": "sonic-rs::parse_value",
            "nbaJsonParseOnlySerdeValue100xMs": round2(nba_serde_100_ms),
            "nbaTypedParseAndSummarize100xMs": round2(nba_typed_100_ms),
            "eplTypedParseAndSummarize100xMs": round2(epl_typed_100_ms),
            "mainRssAfterParse100xMiB": mib(post_parse_rss),
            "sinks": {
                "nbaJsonSink": nba_json_sink,
                "nbaSerdeJsonSink": nba_serde_sink,
                "nbaParseSink": nba_parse_sink,
                "eplParseSink": epl_parse_sink,
            }
        }
    });

    println!("{}", serde_json::to_string_pretty(&summary)?);
    pool.shutdown().await;
    Ok(())
}
