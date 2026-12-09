pub mod icmp;
pub mod paths;
pub mod speedtest;
pub mod stats;

use tauri::Emitter;

#[tauri::command]
async fn quick_test(app: tauri::AppHandle) -> Result<speedtest::QuickResult, String> {
    speedtest::run(move |p| {
        let _ = app.emit("quick-progress", p);
    })
    .await
    .map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![quick_test])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
