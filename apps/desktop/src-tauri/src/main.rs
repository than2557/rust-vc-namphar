#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;

use tauri::Manager;

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // A second launch focuses the existing window instead of
            // opening a duplicate instance of the app.
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_focus();
            }
        }))
        .invoke_handler(tauri::generate_handler![
            commands::secure_storage::store_secret,
            commands::secure_storage::load_secret,
            commands::secure_storage::delete_secret,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Namphar VC");
}
