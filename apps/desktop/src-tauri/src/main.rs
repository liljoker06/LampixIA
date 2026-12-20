// No console window behind the app in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod error;
mod events;
mod runner;
mod state;

use lampix_core::Store;
use tauri::Manager;

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let mut store = Store::open(app.path().app_data_dir()?.join("state.json"))?;
            store.recover_interrupted()?;
            app.manage(state::AppState::new(store)?);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::snapshot,
            commands::add_project,
            commands::remove_project,
            commands::create_thread,
            commands::get_thread,
            commands::delete_thread,
            commands::discover_models,
            commands::send_message,
            commands::stop_thread,
            commands::repo_info,
            commands::open_in_editor,
        ])
        .run(tauri::generate_context!())
        .expect("LampixIA failed to start");
}
