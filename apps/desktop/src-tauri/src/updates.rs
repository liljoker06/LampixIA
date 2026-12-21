//! Updates of Djinio itself, from the project's GitHub releases.
//!
//! Each release carries a `latest.json` that lists, for every system, the file
//! to download and its signature. The app checks it when the UI asks: shortly
//! after startup unless turned off in Settings, or with "Check now". An update
//! is installed only if its signature matches the public key in
//! `tauri.conf.json` and was made for the version it announces, so neither a
//! tampered file nor an older release passed off as a newer one gets in.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context, anyhow};
use lampix_i18n::tr;
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::{error::CmdResult, models, state::AppState, storage};

pub const UPDATE_EVENT: &str = "lampix:update";

/// How often the download progress is reported.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

/// The update found by the last check, which `update_install` installs.
#[derive(Default)]
pub struct Updates {
    pending: Mutex<Option<Update>>,
    installing: AtomicBool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSettings {
    /// Whether the UI checks by itself, at startup and every few hours.
    pub auto_check: bool,
    pub current_version: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub current_version: String,
    /// When the release was published, in Unix seconds.
    pub date: Option<i64>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum UpdateEvent {
    /// Bytes received so far, and the size when the server gives it.
    Progress { downloaded: u64, total: Option<u64> },
    /// Downloaded and verified: the installer is starting.
    Installing,
}

/// The choice is a file of its own, like the language: `off` turns the checks off.
fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("updates")
}

fn auto_check(data_dir: &Path) -> bool {
    fs::read_to_string(file(data_dir)).map_or(true, |text| text.trim() != "off")
}

#[tauri::command]
pub fn update_settings(app: AppHandle, state: State<'_, AppState>) -> UpdateSettings {
    UpdateSettings {
        auto_check: auto_check(&state.data_dir),
        current_version: app.package_info().version.to_string(),
    }
}

#[tauri::command]
pub fn update_set_auto_check(state: State<'_, AppState>, enabled: bool) -> CmdResult<()> {
    fs::create_dir_all(&state.data_dir)
        .and_then(|()| fs::write(file(&state.data_dir), if enabled { "auto" } else { "off" }))
        .context(tr!(
            "Couldn't save the update setting",
            "Impossible d'enregistrer le réglage des mises à jour",
            "No se pudo guardar el ajuste de actualizaciones",
        ))?;
    Ok(())
}

/// Asks GitHub for the latest release. `None` when this version is the latest.
#[tauri::command]
pub async fn update_check(app: AppHandle, updates: State<'_, Updates>) -> CmdResult<Option<UpdateInfo>> {
    let checked = check(&app).await?;
    let info = checked.as_ref().map(|update| UpdateInfo {
        version: update.version.clone(),
        current_version: update.current_version.clone(),
        date: update.date.map(|date| date.unix_timestamp()),
        notes: update.body.clone().filter(|notes| !notes.trim().is_empty()),
    });
    *lock(&updates.pending) = checked;
    Ok(info)
}

async fn check(app: &AppHandle) -> anyhow::Result<Option<Update>> {
    async { app.updater()?.check().await }.await.context(tr!(
        "Couldn't check for updates",
        "Impossible de vérifier les mises à jour",
        "No se pudo comprobar si hay actualizaciones",
    ))
}

/// Downloads the update found by the last check (checking again if there is
/// none), verifies it, installs it and restarts the app. On Windows the
/// installer ends the app and starts it again.
#[tauri::command]
pub async fn update_install(
    app: AppHandle,
    state: State<'_, AppState>,
    updates: State<'_, Updates>,
) -> CmdResult<()> {
    storage::refuse_while_moving(&state)?;
    let pending = lock(&updates.pending).clone();
    let update = match pending {
        Some(update) => update,
        None => check(&app).await?.ok_or_else(|| {
            anyhow!(tr!(
                "Djinio is up to date: there is nothing to install.",
                "Djinio est à jour : il n'y a rien à installer.",
                "Djinio está al día: no hay nada que instalar.",
            ))
        })?,
    };
    if updates.installing.swap(true, Ordering::SeqCst) {
        return Err(anyhow!(tr!(
            "The update is already being installed.",
            "La mise à jour est déjà en cours d'installation.",
            "La actualización ya se está instalando.",
        ))
        .into());
    }
    let result = install(&app, &state, update).await;
    updates.installing.store(false, Ordering::SeqCst);
    result
}

async fn install(app: &AppHandle, state: &AppState, update: Update) -> CmdResult<()> {
    let mut downloaded = 0u64;
    let mut reported: Option<Instant> = None;
    let bytes = update
        .download(
            |chunk, total| {
                downloaded += chunk as u64;
                if reported.is_none_or(|at| at.elapsed() >= PROGRESS_EVERY) {
                    reported = Some(Instant::now());
                    emit(app, UpdateEvent::Progress { downloaded, total });
                }
            },
            || {},
        )
        .await
        .context(tr!(
            "Couldn't download the update",
            "Impossible de télécharger la mise à jour",
            "No se pudo descargar la actualización",
        ))?;
    // Installing ends the app: a move started meanwhile would be cut short.
    storage::refuse_while_moving(state)?;
    emit(app, UpdateEvent::Installing);

    // The built-in llama.cpp server must not outlive the app, and on Windows the
    // installer ends the app without going through the usual exit.
    models::unload(state).await;

    tauri::async_runtime::spawn_blocking(move || update.install(bytes))
        .await
        .map_err(anyhow::Error::from)?
        .context(tr!(
            "Couldn't install the update",
            "Impossible d'installer la mise à jour",
            "No se pudo instalar la actualización",
        ))?;
    app.restart()
}

fn emit(app: &AppHandle, event: UpdateEvent) {
    if let Err(error) = app.emit(UPDATE_EVENT, event) {
        eprintln!("lampix: update event not delivered: {error}");
    }
}

/// The lock only guards a value that is read or replaced whole: a panic
/// elsewhere cannot leave it half-written.
fn lock(pending: &Mutex<Option<Update>>) -> std::sync::MutexGuard<'_, Option<Update>> {
    pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_are_on_unless_turned_off() {
        let dir = std::env::temp_dir().join(format!("lampix-updates-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let _ = fs::remove_file(file(&dir));
        assert!(auto_check(&dir), "no file: on by default");

        fs::write(file(&dir), "off").unwrap();
        assert!(!auto_check(&dir));

        fs::write(file(&dir), "auto").unwrap();
        assert!(auto_check(&dir));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn events_are_tagged_for_the_ui() {
        let progress = serde_json::to_value(UpdateEvent::Progress { downloaded: 5, total: None }).unwrap();
        assert_eq!(progress, serde_json::json!({ "type": "progress", "downloaded": 5, "total": null }));
        let installing = serde_json::to_value(UpdateEvent::Installing).unwrap();
        assert_eq!(installing, serde_json::json!({ "type": "installing" }));
    }
}
