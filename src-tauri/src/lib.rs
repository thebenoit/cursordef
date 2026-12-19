//! cursordef — highlight a term anywhere, get its in-context definition in a bubble.
//! Module wiring and Tauri commands are assembled here at integration time.

pub mod ai;
pub mod bubble_window;
pub mod capture;
pub mod domain;
pub mod privacy;
pub mod secrets;
pub mod tray;
pub mod triggers;
pub mod usage_log;

/// Starts the tray app; windows are created hidden and shown on demand.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
