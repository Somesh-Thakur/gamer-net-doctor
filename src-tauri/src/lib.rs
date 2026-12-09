pub mod cleanup;
pub mod diagnose;
pub mod elevate;
pub mod fixes;
pub mod games;
pub mod icmp;
pub mod lists;
pub mod netusage;
pub mod paths;
pub mod regions;
pub mod scan;
pub mod settings;
pub mod shell;
pub mod speedtest;
pub mod stats;
pub mod wifi;

use tauri::Emitter;

#[tauri::command]
async fn quick_test(app: tauri::AppHandle) -> Result<speedtest::QuickResult, String> {
    speedtest::run(move |p| {
        let _ = app.emit("quick-progress", p);
    })
    .await
    .map_err(|e| e.to_string())
}

/// Live Steam relay list; falls back to the copy bundled at build time.
async fn load_regions() -> Vec<regions::Region> {
    let live = async {
        let c = reqwest::Client::builder().timeout(std::time::Duration::from_secs(5)).build().ok()?;
        c.get(regions::SDR_URL).send().await.ok()?.text().await.ok()
    }
    .await;
    let parsed = live.map(|t| regions::parse_sdr(&t)).unwrap_or_default();
    if parsed.is_empty() { regions::parse_sdr(include_str!("../tests/fixtures/sdr_config.json")) } else { parsed }
}

#[tauri::command]
async fn game_regions() -> Vec<regions::RegionPing> {
    let r = load_regions().await;
    tauri::async_runtime::spawn_blocking(move || regions::ping_all(&r)).await.unwrap_or_default()
}

#[tauri::command]
fn set_my_region(code: String) -> Result<(), String> {
    settings::set("my_region", code.into()).map_err(|e| e.to_string())
}

#[tauri::command]
async fn my_region_ping() -> Option<regions::RegionPing> {
    let code = settings::get("my_region")?.as_str()?.to_string();
    let r: Vec<_> = load_regions().await.into_iter().filter(|r| r.code == code).collect();
    tauri::async_runtime::spawn_blocking(move || regions::ping_all(&r)).await.ok()?.pop()
}

#[tauri::command]
async fn cleanup_scan() -> Vec<cleanup::CleanupItem> {
    let lists = lists::load().await;
    tauri::async_runtime::spawn_blocking(move || cleanup::group(&cleanup::snapshot(), &lists, &games::game_dirs()))
        .await
        .unwrap_or_default()
}

#[tauri::command]
async fn cleanup_close(pids: Vec<u32>) -> Vec<(u32, bool)> {
    tauri::async_runtime::spawn_blocking(move || cleanup::close_polite(&pids)).await.unwrap_or_default()
}

#[tauri::command]
async fn cleanup_force(pids: Vec<u32>) -> Vec<(u32, bool)> {
    tauri::async_runtime::spawn_blocking(move || cleanup::force_kill(&pids)).await.unwrap_or_default()
}

#[tauri::command]
async fn deep_scan(app: tauri::AppHandle) -> Result<scan::DeepScanResult, String> {
    let a = app.clone();
    scan::run_deep(move |s| { let _ = a.emit("scan-step", s); }, move |p| { let _ = app.emit("quick-progress", p); }).await
}

/// Closes chosen apps (no admin), then applies system fixes in one elevated helper run.
#[tauri::command]
async fn fix_all(fixes: Vec<diagnose::Fix>) -> Result<fixes::ApplyReport, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut report = fixes::ApplyReport::default();
        for f in &fixes {
            if let diagnose::Fix::CloseApps { pids, names } = f {
                let res = cleanup::close_polite(pids);
                let still: Vec<u32> = res.iter().filter(|(_, ok)| !ok).map(|(p, _)| *p).collect();
                if still.is_empty() {
                    report.applied.push(format!("Closed {}", names.join(", ")));
                } else {
                    report.failed.push((names.join(", "), "didn't close; it may be asking to save your work".into()));
                }
            }
        }
        let sys = fixes::fix_all(&fixes)?;
        report.applied.extend(sys.applied);
        report.failed.extend(sys.failed);
        Ok(report)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn undo_all() -> Result<fixes::ApplyReport, String> {
    tauri::async_runtime::spawn_blocking(fixes::undo_all_elevated).await.map_err(|e| e.to_string())?
}

/// Entry for the elevated helper copy (`--<mode> <in> <out>`). Returns the exit code, or None for a normal launch.
pub fn elevated_main() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    let (mode, inp, out) = (args.get(1)?, args.get(2)?, args.get(3)?);
    Some(match mode.as_str() {
        "--measure-net" => elevate::serve(inp, out, |secs: u64| netusage::measure(std::time::Duration::from_secs(secs))),
        "--apply-fixes" => elevate::serve(inp, out, fixes::apply),
        "--undo-fixes" => elevate::serve(inp, out, fixes::undo_all),
        _ => return None,
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![quick_test, game_regions, set_my_region, my_region_ping, cleanup_scan, cleanup_close, cleanup_force, deep_scan, fix_all, undo_all])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

