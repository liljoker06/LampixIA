// No console window behind the app in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agents;
mod approvals;
mod artifacts;
mod background;
mod commands;
mod compact;
mod documents;
mod error;
mod events;
mod knowledge;
mod language;
mod legacy;
mod logos;
mod models;
mod modes;
mod pictures;
mod runner;
mod secrets;
mod state;
mod storage;
mod tasks;
mod tools;
mod trial;
mod updates;
mod voice;
mod web;
mod worktrees;

use djinio_core::Store;
use tauri::{Manager, RunEvent};

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        // A file dropped on the window must never open in place of the app.
        .plugin(tauri::plugin::Builder::<_, ()>::new("stay").on_navigation(|_, url| url.scheme() != "file").build())
        .manage(updates::Updates::default())
        // Apps written by a model run from their own scheme, isolated (see artifacts.rs).
        .manage(artifacts::Artifacts::default())
        .register_asynchronous_uri_scheme_protocol(artifacts::SCHEME, artifacts::protocol)
        .register_asynchronous_uri_scheme_protocol(pictures::SCHEME, pictures::protocol)
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            language::restore(&data_dir);
            let mut store = Store::open(data_dir.join("state.json"))?;
            store.recover_interrupted()?;
            // Worktree folders deleted while the app was closed: forgotten, not fatal.
            let pruned = worktrees::forget_vanished(&mut store).unwrap_or_else(|error| {
                eprintln!("djinio: vanished worktrees not cleared: {error:#}");
                Vec::new()
            });
            worktrees::prune_in_background(pruned);
            // The software versions table and the model catalog (see knowledge.rs).
            app.manage(knowledge::KnowledgeState::open(&data_dir)?);
            app.manage(state::AppState::new(store, data_dir)?);
            knowledge::start(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::snapshot,
            storage::storage_info,
            storage::storage_move,
            storage::storage_delete_unfinished,
            commands::add_project,
            commands::remove_project,
            commands::forget_command,
            commands::create_thread,
            commands::get_thread,
            commands::delete_thread,
            commands::archive_threads,
            commands::discover_models,
            commands::send_message,
            commands::stop_thread,
            commands::background_report,
            background::background_list,
            background::background_stop,
            background::background_forget,
            background::background_send,
            compact::compact_thread,
            compact::context_usage,
            commands::repo_info,
            commands::open_in_editor,
            approvals::tool_decide,
            approvals::set_mode,
            models::hardware_info,
            logos::maker_logo,
            models::hub_search,
            models::hub_known,
            models::hub_catalog,
            models::catalog_capabilities,
            models::hub_model,
            models::runtimes_status,
            models::runtime_variants,
            models::runtime_install,
            models::runtime_uninstall,
            models::runtime_update,
            models::runtime_start,
            models::runtime_stop,
            models::model_install,
            models::model_complete,
            models::model_sight,
            models::local_models,
            models::model_delete,
            models::server_status,
            models::server_load,
            models::server_unload,
            models::hf_token_status,
            models::hf_token_set,
            models::hf_token_clear,
            models::tasks_list,
            models::task_cancel,
            trial::trials_list,
            trial::trial_start,
            documents::document_look,
            documents::document_open,
            documents::pdf_open,
            documents::pdf_save,
            pictures::picture_save,
            pictures::picture_bytes,
            language::set_language,
            updates::update_settings,
            updates::update_set_auto_check,
            updates::update_check,
            updates::update_install,
            artifacts::artifact_put,
            artifacts::artifact_open_external,
            artifacts::artifact_save,
            knowledge::knowledge_status,
            knowledge::knowledge_install,
            knowledge::knowledge_update,
            knowledge::knowledge_remove,
            knowledge::knowledge_set_settings,
            voice::voice_status,
            voice::voice_set_settings,
            voice::voice_microphones,
            voice::voice_setup,
            voice::voice_start,
            voice::voice_stop,
            voice::voice_cancel,
            web::web_settings,
            web::web_set_settings,
            web::web_test_searxng,
            worktrees::worktree_settings,
            worktrees::worktree_set_settings,
            worktrees::worktree_create,
            worktrees::worktree_status,
            worktrees::worktree_diff,
            worktrees::worktree_commit,
            worktrees::worktree_merge,
            worktrees::worktree_remove,
            worktrees::worktree_open_in_editor,
        ])
        .build(tauri::generate_context!())
        .expect("Djinio failed to start");

    // Before the window and the setup above, which both start with `run`.
    legacy::take_over(&app);
    app.run(|app, event| {
        if let RunEvent::Exit = event {
            djinio_shell::end_all();
            // The built-in servers must not outlive the app.
            let state = app.state::<state::AppState>();
            state.voice.end();
            drop(state.server.blocking_lock().take());
        }
    });
}
