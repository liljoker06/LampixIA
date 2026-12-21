//! What the project's pipeline publishes every day on GitHub Pages: the software
//! versions table the `software_versions` tool reads, and the curated model catalog
//! the hub shows first (see the `lampix-knowledge` crate).
//!
//! The versions table is downloaded only once the user asks for it (Settings).
//! Then the manifest is checked shortly after startup and every 12 hours, and a newer
//! table is downloaded in the background. The catalog is read when the hub opens; it
//! never needs the versions table. "Update automatically" (Settings) covers everything
//! the app reads by itself here: turned off, only the buttons of Settings go online.
//!
//! Settings live in `<data dir>/knowledge.json`: `{ autoUpdate, enabled, baseUrl? }`.
//! `baseUrl` is only written by hand, for a mirror or a self-hosted copy.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use anyhow::Context;
use lampix_core::{Cancel, now_ms};
use lampix_i18n::tr;
use lampix_knowledge::{Catalog, Installed, Knowledge, SourceInfo};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use url::Url;

use crate::{error::CmdResult, state::AppState, tasks::TaskKind};

pub const KNOWLEDGE_EVENT: &str = "lampix:knowledge";
/// The server sees who is asking: the app, honestly named.
const USER_AGENT: &str = concat!("Djinio/", env!("CARGO_PKG_VERSION"), " (+https://github.com/liljoker06/LampixIA)");
/// Task subject of a download of the versions table.
const SUBJECT: &str = "knowledge";

/// The first automatic check, once the app has settled after startup.
const FIRST_CHECK: Duration = Duration::from_secs(20);
/// How often the clock is read to see whether a check is due: comparing wall-clock
/// times still checks on time after the computer sleeps.
const TICK: Duration = Duration::from_secs(10 * 60);
const CHECK_EVERY_MS: u64 = 12 * 60 * 60 * 1000;
/// The catalog is read again after this long (it changes once a day).
const CATALOG_TTL: Duration = Duration::from_secs(6 * 60 * 60);
/// After a failure (offline, site down), not before this long.
const CATALOG_RETRY: Duration = Duration::from_secs(5 * 60);
/// The hub waits this long for a first catalog, then shows the live search.
const CATALOG_WAIT: Duration = Duration::from_secs(8);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeSettings {
    /// Check for a newer table at startup and every 12 hours, once one is installed, and
    /// refresh the model catalog when the hub opens. Off: nothing is read without a click.
    #[serde(default = "on")]
    pub auto_update: bool,
    /// Whether models get `software_versions` (when the table is installed).
    #[serde(default = "on")]
    pub enabled: bool,
    /// A mirror of the published files, instead of the project's GitHub Pages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
}

fn on() -> bool {
    true
}

impl Default for KnowledgeSettings {
    fn default() -> Self {
        Self { auto_update: true, enabled: true, base_url: None }
    }
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("knowledge.json")
}

/// The saved settings, or the defaults when there are none (or they cannot be read).
pub fn load(data_dir: &Path) -> KnowledgeSettings {
    fs::read_to_string(file(data_dir)).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn save(data_dir: &Path, settings: &KnowledgeSettings) -> anyhow::Result<()> {
    let text = serde_json::to_string_pretty(settings)?;
    fs::create_dir_all(data_dir).and_then(|()| fs::write(file(data_dir), text)).context(tr!(
        "Couldn't save the software versions settings",
        "Impossible d'enregistrer les réglages des versions des logiciels",
        "No se pudieron guardar los ajustes de las versiones de software",
    ))
}

fn base(settings: &KnowledgeSettings) -> anyhow::Result<Url> {
    Ok(lampix_knowledge::base_url(settings.base_url.as_deref())?)
}

/// The data and what the last checks found. Managed by Tauri next to `AppState`.
pub struct KnowledgeState {
    pub data: Knowledge,
    checks: Mutex<Checks>,
}

#[derive(Default)]
struct Checks {
    /// The last manifest check, in ms, and why it failed.
    checked_at: Option<u64>,
    error: Option<String>,
    /// When the catalog may be read again; `None` when it wasn't this session.
    catalog_after: Option<Instant>,
}

impl Checks {
    /// Whether to read the catalog now. If so, the next reads wait for a few hours, or
    /// for a few minutes once this one has failed ([`Checks::catalog_failed`]).
    fn catalog_due(&mut self, now: Instant) -> bool {
        let due = self.catalog_after.is_none_or(|after| now >= after);
        if due {
            self.catalog_after = Some(now + CATALOG_TTL);
        }
        due
    }

    fn catalog_failed(&mut self, now: Instant) {
        self.catalog_after = Some(now + CATALOG_RETRY);
    }
}

impl KnowledgeState {
    pub fn open(data_dir: &Path) -> anyhow::Result<Self> {
        let data = Knowledge::open(data_dir.join("knowledge"), USER_AGENT)?;
        Ok(Self { data, checks: Mutex::default() })
    }

    fn checks(&self) -> MutexGuard<'_, Checks> {
        self.checks.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn checked(&self, result: Result<(), String>) {
        let mut checks = self.checks();
        checks.checked_at = Some(now_ms());
        checks.error = result.err();
    }

    /// The date of the table models may use for this message: installed, and not
    /// turned off in Settings.
    pub fn for_models(&self, data_dir: &Path) -> Option<String> {
        if !load(data_dir).enabled {
            return None;
        }
        self.data.installed().map(|installed| installed.version)
    }
}

/// The latest table published, as the last manifest read describes it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Latest {
    version: String,
    generated_at: String,
    /// Download size of the versions table.
    size: Option<u64>,
    sources: Vec<SourceInfo>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeStatus {
    installed: Option<Installed>,
    auto_update: bool,
    enabled: bool,
    /// The mirror in use, when the settings name one.
    base_url: Option<String>,
    latest: Option<Latest>,
    /// The latest table is newer than the installed one.
    update_available: bool,
    checked_at: Option<u64>,
    /// Why the last check failed, in the language of that moment.
    check_error: Option<String>,
    /// A download is running (from Settings, or in the background).
    updating: bool,
}

fn status(app_state: &AppState, knowledge: &KnowledgeState) -> KnowledgeStatus {
    let settings = load(&app_state.data_dir);
    let latest = knowledge.data.latest();
    let checks = knowledge.checks();
    KnowledgeStatus {
        installed: knowledge.data.installed(),
        auto_update: settings.auto_update,
        enabled: settings.enabled,
        base_url: settings.base_url,
        update_available: latest.as_ref().is_some_and(|m| knowledge.data.installed().is_some() && knowledge.data.has_update(m)),
        latest: latest.map(|m| Latest {
            size: m.files.versions.as_ref().map(|f| f.size),
            version: m.version,
            generated_at: m.generated_at,
            sources: m.sources,
        }),
        checked_at: checks.checked_at,
        check_error: checks.error.clone(),
        updating: knowledge.data.is_updating() || app_state.tasks.is_running(SUBJECT),
    }
}

#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum KnowledgeEvent {
    /// The versions table or its settings changed: read the status again.
    Status,
    /// A newer catalog arrived: read the hub's recommendations again.
    Catalog,
}

fn emit(app: &AppHandle, event: KnowledgeEvent) {
    if let Err(error) = app.emit(KNOWLEDGE_EVENT, event) {
        eprintln!("lampix: knowledge event not delivered: {error}");
    }
}

/// `refresh`: read the manifest first (to show the download size, or whether a newer
/// table exists), unless automatic updates are off: the user clicked nothing. A failed
/// read is reported in the status, never as an error.
#[tauri::command]
pub async fn knowledge_status(
    app: AppHandle,
    state: State<'_, AppState>,
    knowledge: State<'_, KnowledgeState>,
    refresh: Option<bool>,
) -> CmdResult<KnowledgeStatus> {
    if refresh.unwrap_or(false) && load(&state.data_dir).auto_update {
        check(&app, &state, &knowledge).await;
    }
    Ok(status(&state, &knowledge))
}

async fn check(app: &AppHandle, state: &AppState, knowledge: &KnowledgeState) {
    let result = async { anyhow::Ok(knowledge.data.manifest(&base(&load(&state.data_dir))?).await?) }.await;
    // Without a table, a failure only means its size is unknown: the user asked for
    // nothing, and Download says what is wrong if it still fails.
    let result = if knowledge.data.installed().is_some() { result.map(drop) } else { Ok(()) };
    knowledge.checked(result.map_err(|error| error.to_string()));
    emit(app, KnowledgeEvent::Status);
}

/// Downloads the latest table, in a task of the tray. Returns the task id.
#[tauri::command]
pub fn knowledge_install(app: AppHandle, state: State<'_, AppState>) -> CmdResult<String> {
    let title = tr!(
        "Downloading the software versions",
        "Téléchargement des versions des logiciels",
        "Descarga de las versiones de software",
    );
    Ok(spawn_download(&app, &state, title)?)
}

/// Reads the manifest and downloads a newer table if there is one. `None`: up to date.
#[tauri::command]
pub async fn knowledge_update(
    app: AppHandle,
    state: State<'_, AppState>,
    knowledge: State<'_, KnowledgeState>,
) -> CmdResult<Option<String>> {
    let base = base(&load(&state.data_dir))?;
    let manifest = match knowledge.data.manifest(&base).await {
        Ok(manifest) => manifest,
        Err(error) => {
            knowledge.checked(Err(error.to_string()));
            emit(&app, KnowledgeEvent::Status);
            return Err(anyhow::Error::from(error).into());
        }
    };
    knowledge.checked(Ok(()));
    if !knowledge.data.has_update(&manifest) {
        emit(&app, KnowledgeEvent::Status);
        return Ok(None);
    }
    let title = tr!(
        "Updating the software versions",
        "Mise à jour des versions des logiciels",
        "Actualización de las versiones de software",
    );
    Ok(Some(spawn_download(&app, &state, title)?))
}

fn spawn_download(app: &AppHandle, state: &AppState, title: String) -> anyhow::Result<String> {
    let settings = load(&state.data_dir);
    let base = base(&settings)?;
    let handle = app.clone();
    let task = state.tasks.spawn(app, TaskKind::KnowledgeUpdate, title, SUBJECT.into(), move |progress, cancel| async move {
        let knowledge = handle.state::<KnowledgeState>();
        let result = knowledge.data.update(&base, &*progress, &cancel).await;
        knowledge.checked(result.as_ref().map(drop).map_err(|error| error.to_string()));
        emit(&handle, KnowledgeEvent::Status);
        result?;
        Ok(())
    })?;
    emit(app, KnowledgeEvent::Status);
    Ok(task)
}

#[tauri::command]
pub fn knowledge_remove(
    app: AppHandle,
    state: State<'_, AppState>,
    knowledge: State<'_, KnowledgeState>,
) -> CmdResult<()> {
    if state.tasks.is_running(SUBJECT) {
        return Err(anyhow::Error::from(lampix_knowledge::Error::Busy).into());
    }
    knowledge.data.remove()?;
    emit(&app, KnowledgeEvent::Status);
    Ok(())
}

/// The two choices of Settings. The mirror address, if any, is kept as written.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsChange {
    auto_update: bool,
    enabled: bool,
}

#[tauri::command]
pub fn knowledge_set_settings(app: AppHandle, state: State<'_, AppState>, settings: SettingsChange) -> CmdResult<()> {
    let mut saved = load(&state.data_dir);
    saved.auto_update = settings.auto_update;
    saved.enabled = settings.enabled;
    save(&state.data_dir, &saved)?;
    emit(&app, KnowledgeEvent::Status);
    Ok(())
}

/// Starts the automatic updates of the versions table.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK).await;
        loop {
            auto_update(&app).await;
            tokio::time::sleep(TICK).await;
        }
    });
}

/// Checks for a newer table when one is installed, automatic updates are on and the
/// last check is 12 hours old. Silent: the result shows in Settings.
async fn auto_update(app: &AppHandle) {
    let (state, knowledge) = (app.state::<AppState>(), app.state::<KnowledgeState>());
    let settings = load(&state.data_dir);
    let due = knowledge.checks().checked_at.is_none_or(|at| now_ms().saturating_sub(at) >= CHECK_EVERY_MS);
    if !settings.auto_update
        || !due
        || knowledge.data.installed().is_none()
        || knowledge.data.is_updating()
        || state.tasks.is_running(SUBJECT)
    {
        return;
    }
    let result = async { anyhow::Ok(knowledge.data.update(&base(&settings)?, &|_| {}, &Cancel::default()).await?) }.await;
    match &result {
        Ok(Some(installed)) => eprintln!("lampix: software versions updated to {}", installed.version),
        Ok(None) => {}
        Err(error) => eprintln!("lampix: software versions not updated: {error:#}"),
    }
    knowledge.checked(result.map(drop).map_err(|error| error.to_string()));
    emit(app, KnowledgeEvent::Status);
}

/// The catalog for the hub. The one kept here comes back at once and is refreshed in
/// the background when it wasn't this session (or for a few hours); the network is
/// awaited only when there is none yet, and a catalog that comes later is announced by
/// an event. `None`: no catalog (the hub searches live). With automatic updates off,
/// only the catalog kept here is used.
pub async fn catalog(app: &AppHandle) -> Option<Arc<Catalog>> {
    let (state, knowledge) = (app.state::<AppState>(), app.state::<KnowledgeState>());
    let cached = knowledge.data.catalog();
    let settings = load(&state.data_dir);
    if !settings.auto_update || !knowledge.checks().catalog_due(Instant::now()) {
        return cached;
    }
    let Ok(base) = base(&settings) else { return cached };
    let refresh = {
        let (app, data) = (app.clone(), knowledge.data.clone());
        tauri::async_runtime::spawn(async move {
            match data.refresh_catalog(&base).await {
                Ok((catalog, changed)) => {
                    if changed {
                        emit(&app, KnowledgeEvent::Catalog);
                    }
                    Some(catalog)
                }
                Err(error) => {
                    eprintln!("lampix: model catalog not refreshed: {error}");
                    app.state::<KnowledgeState>().checks().catalog_failed(Instant::now());
                    None
                }
            }
        })
    };
    if cached.is_some() {
        return cached;
    }
    tokio::time::timeout(CATALOG_WAIT, refresh).await.ok()?.ok()?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_default_to_on_and_keep_the_mirror() {
        let dir = std::env::temp_dir().join(format!("lampix-knowledge-settings-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(load(&dir), KnowledgeSettings::default());
        assert!(load(&dir).auto_update && load(&dir).enabled);

        fs::create_dir_all(&dir).unwrap();
        fs::write(file(&dir), r#"{ "baseUrl": "https://mirror.example/data/v1" }"#).unwrap();
        let settings = load(&dir);
        assert!(settings.auto_update && settings.enabled, "missing choices read as on");
        assert_eq!(base(&settings).unwrap().as_str(), "https://mirror.example/data/v1/");

        let changed = KnowledgeSettings { enabled: false, ..settings };
        save(&dir, &changed).unwrap();
        let json: serde_json::Value = serde_json::from_str(&fs::read_to_string(file(&dir)).unwrap()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "autoUpdate": true, "enabled": false, "baseUrl": "https://mirror.example/data/v1" })
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failed_catalog_read_waits_a_few_minutes() {
        let mut checks = Checks::default();
        let start = Instant::now();
        assert!(checks.catalog_due(start), "first time the hub opens");
        assert!(!checks.catalog_due(start + CATALOG_RETRY), "read once every few hours");
        assert!(checks.catalog_due(start + CATALOG_TTL));
        checks.catalog_failed(start);
        assert!(!checks.catalog_due(start + Duration::from_secs(60)), "the site is down: not at every click");
        assert!(checks.catalog_due(start + CATALOG_RETRY));
    }

    #[test]
    fn events_are_tagged_for_the_ui() {
        assert_eq!(serde_json::to_value(KnowledgeEvent::Status).unwrap(), serde_json::json!({ "type": "status" }));
        assert_eq!(serde_json::to_value(KnowledgeEvent::Catalog).unwrap(), serde_json::json!({ "type": "catalog" }));
    }
}
