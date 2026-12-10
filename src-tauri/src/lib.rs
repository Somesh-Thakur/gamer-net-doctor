pub mod cleanup;
pub mod diagnose;
pub mod elevate;
pub mod fixes;
pub mod games;
pub mod icmp;
pub mod lists;
pub mod monitor;
pub mod netusage;
pub mod paths;
pub mod regions;
pub mod scan;
pub mod settings;
pub mod shell;
pub mod speedtest;
pub mod stats;
pub mod wifi;

use tauri::{Emitter, Manager};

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
    let lists = lists::load().await;
    tauri::async_runtime::spawn_blocking(move || cleanup::close_polite(&cleanup::safe_pids(&pids, &lists))).await.unwrap_or_default()
}

#[tauri::command]
async fn cleanup_force(pids: Vec<u32>) -> Vec<(u32, bool)> {
    let lists = lists::load().await;
    tauri::async_runtime::spawn_blocking(move || cleanup::force_kill(&cleanup::safe_pids(&pids, &lists))).await.unwrap_or_default()
}

#[tauri::command]
async fn deep_scan(app: tauri::AppHandle) -> Result<scan::DeepScanResult, String> {
    let a = app.clone();
    scan::run_deep(move |s| { let _ = a.emit("scan-step", s); }, move |p| { let _ = app.emit("quick-progress", p); }).await
}

/// System fixes first (one admin prompt; "No" changes nothing), then closes chosen apps after a fresh safety check.
#[tauri::command]
async fn fix_all(fixes: Vec<diagnose::Fix>) -> Result<fixes::ApplyReport, String> {
    let lists = lists::load().await;
    tauri::async_runtime::spawn_blocking(move || {
        fixes::fix_everything_with(&fixes, &fixes::undo_path(), |i| elevate::run_elevated("apply-fixes", i), |pids| {
            cleanup::close_polite(&cleanup::safe_pids(pids, &lists))
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// True when undo.json holds changes, so the UI can offer Undo after a restart too.
#[tauri::command]
fn can_undo() -> bool {
    !fixes::UndoLog::load(&fixes::undo_path()).entries.is_empty()
}

#[tauri::command]
async fn undo_all() -> Result<fixes::ApplyReport, String> {
    tauri::async_runtime::spawn_blocking(fixes::undo_all_elevated).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn monitor_access() -> monitor::access::Access {
    monitor::access::check()
}

/// One admin prompt that adds this user to Performance Log Users; takes effect after signing out and back in.
#[tauri::command]
async fn monitor_setup() -> Result<(), String> {
    let sid = monitor::access::current_user_sid()?;
    tauri::async_runtime::spawn_blocking(move || match elevate::run_elevated::<String, Result<(), String>>("join-perf-log-users", &sid) {
        Ok(r) => r,
        Err(elevate::ElevateError::Declined) => Err("Setup was cancelled".into()),
        Err(elevate::ElevateError::Failed(e)) => Err(e),
    })
    .await
    .map_err(|e| e.to_string())?
}

/// "Just this time": relaunch elevated, straight to the Monitor page, and close this copy.
#[tauri::command]
fn monitor_restart_admin(app: tauri::AppHandle) -> Result<(), String> {
    use windows::{Win32::UI::Shell::ShellExecuteW, Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL, core::HSTRING};
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let r = unsafe { ShellExecuteW(None, &HSTRING::from("runas"), &HSTRING::from(exe.as_os_str()), &HSTRING::from("--open-monitor"), None, SW_SHOWNORMAL) };
    if (r.0 as isize) <= 32 { return Err("Windows didn't start the app as admin".into()); }
    app.exit(0);
    Ok(())
}

/// Entry for the elevated helper copy (`--<mode> <in> <out>`). Returns the exit code, or None for a normal launch.
pub fn elevated_main() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    let (mode, inp, out) = (args.get(1)?, args.get(2)?, args.get(3)?);
    Some(match mode.as_str() {
        "--measure-net" => elevate::serve(inp, out, |secs: u64| netusage::measure(std::time::Duration::from_secs(secs))),
        "--apply-fixes" => elevate::serve(inp, out, fixes::apply),
        "--undo-fixes" => elevate::serve(inp, out, fixes::undo_all),
        "--join-perf-log-users" => elevate::serve(inp, out, monitor::access::join_group),
        _ => return None,
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(Monitor::default())
        .setup(|app| {
            // Always-on monitor, once ETW access exists (otherwise the Monitor page shows the setup card).
            if monitor::access::check() == monitor::access::Access::Ready {
                let h = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let regions = load_regions().await;
                    let core = monitor::service::start(h.clone(), regions);
                    *h.state::<Monitor>().0.lock().unwrap() = Some(core);
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![quick_test, game_regions, set_my_region, my_region_ping, cleanup_scan, cleanup_close, cleanup_force, deep_scan, fix_all, can_undo, undo_all, monitor_access, monitor_setup, monitor_restart_admin, monitor_snapshot, monitor_pick, monitor_record, monitor_export_session, monitor_open_folder, launched_for_monitor])
        .build(tauri::generate_context!())
        .expect("error while running tauri application")
        .run(|_, e| if let tauri::RunEvent::Exit = e { monitor::service::stop_traces() });
}

/// True when the app was relaunched with "Just this time", so it opens on the Monitor page.
#[tauri::command]
fn launched_for_monitor() -> bool {
    std::env::args().any(|a| a == "--open-monitor")
}

/// The running monitor, once started.
#[derive(Default)]
struct Monitor(std::sync::Mutex<Option<monitor::service::Shared>>);

fn with_core<T>(m: &tauri::State<Monitor>, f: impl FnOnce(&mut monitor::service::Core) -> T) -> Option<T> {
    let core = m.0.lock().unwrap().clone()?;
    let mut c = core.lock().unwrap();
    Some(f(&mut c))
}

#[tauri::command]
fn monitor_snapshot(m: tauri::State<Monitor>) -> Option<monitor::service::Snapshot> {
    with_core(&m, |c| c.snapshot())
}

#[tauri::command]
fn monitor_pick(m: tauri::State<Monitor>, pid: u32) {
    with_core(&m, |c| c.pick(pid));
}

/// Start or stop a benchmark recording; stopping saves its CSV files and returns the report with the folder.
#[tauri::command]
fn monitor_record(m: tauri::State<Monitor>, on: bool) -> Result<Option<monitor::service::Report>, String> {
    use monitor::export;
    with_core(&m, |c| {
        let Some(mut r) = c.record(on)? else { return Ok(None) };
        if let Some(cap) = c.pending_recording.take() {
            r.folder = Some(export::write(&export::export_root(), &cap).map_err(|e| format!("Couldn't save the CSV files: {e}"))?.display().to_string());
        }
        Ok(Some(r))
    })
    .unwrap_or(Err("Game monitor isn't running".into()))
}

/// Save the last finished session's CSV files; returns the folder.
#[tauri::command]
fn monitor_export_session(m: tauri::State<Monitor>) -> Result<String, String> {
    use monitor::export;
    let cap = with_core(&m, |c| c.last_session.clone()).flatten().ok_or("There's no finished session to export yet")?;
    export::write(&export::export_root(), &cap).map(|d| d.display().to_string()).map_err(|e| format!("Couldn't save the CSV files: {e}"))
}

/// Open an export folder in Explorer. Only folders inside Documents\Gamer Net Doctor.
#[tauri::command]
fn monitor_open_folder(path: String) -> Result<(), String> {
    let root = std::fs::canonicalize(monitor::export::export_root()).map_err(|e| e.to_string())?;
    let dir = std::fs::canonicalize(&path).map_err(|e| e.to_string())?;
    if !dir.starts_with(&root) || !dir.is_dir() { return Err("That folder isn't a Game monitor export".into()); }
    std::process::Command::new("explorer").arg(monitor::export::plain_path(&dir)).spawn().map(|_| ()).map_err(|e| e.to_string())
}

