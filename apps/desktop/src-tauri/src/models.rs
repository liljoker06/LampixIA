//! Commands for the model hub (the Models page), the runtimes (the Runtimes
//! page) and the built-in llama.cpp server.

use std::{fmt, time::Duration};

use anyhow::{Context, anyhow, bail};
use lampix_core::{RuntimeId, RuntimeStatus};
use lampix_hardware::{Device, Gpu, Hardware};
use lampix_hub::{
    Fit, FitInput, ModelDetail, ModelSummary, SearchQuery, SortBy, Verdict, estimate,
    estimated_q4_size,
};
use lampix_i18n::{pick, tr};
use lampix_inference::{Endpoint, RuntimeKind};
use lampix_llama::{Builds, LocalModel, LlamaServer, ServerOptions};
use lampix_runtime::ollama::{self, OllamaModel};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use crate::{
    error::CmdResult,
    secrets,
    state::{AppState, ServerInfo},
    tasks::{Task, TaskKind},
};

/// Id of the built-in server in the model picker.
pub const LAMPIX_ENDPOINT: &str = "lampix";

const SEARCH_LIMIT: u32 = 40;

// ---------------------------------------------------------------- hardware

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareInfo {
    hardware: Hardware,
    usable_gpu: u64,
    usable_ram: u64,
    main_gpu: Option<Gpu>,
}

#[tauri::command]
pub async fn hardware_info(state: State<'_, AppState>, refresh: Option<bool>) -> CmdResult<HardwareInfo> {
    let hardware = state.hardware(refresh.unwrap_or(false)).await?;
    Ok(HardwareInfo {
        usable_gpu: hardware.usable_gpu_memory(),
        usable_ram: hardware.usable_ram(),
        main_gpu: hardware.main_gpu().cloned(),
        hardware,
    })
}

// ---------------------------------------------------------------- hub

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HubHit {
    model: ModelSummary,
    /// Q4 size estimated from the parameter count: search results carry no file sizes.
    estimated_size: Option<u64>,
    fit: Option<Fit>,
}

#[tauri::command]
pub async fn hub_search(
    state: State<'_, AppState>,
    text: String,
    sort: SortBy,
    context: u64,
    device: Device,
) -> CmdResult<Vec<HubHit>> {
    let query = SearchQuery { text: text.trim().to_owned(), sort, limit: SEARCH_LIMIT };
    let token = state.hf_token().await;
    let (models, hardware) =
        tokio::join!(lampix_hub::search(&state.http, &query, token.as_deref()), state.hardware(false));
    let (models, hardware) = (models?, hardware?);
    Ok(models
        .into_iter()
        .map(|model| {
            let estimated_size = model.params.map(estimated_q4_size);
            let fit = estimated_size.map(|weights| {
                estimate(&hardware, &FitInput { weights, meta: None, params: model.params, context, device })
            });
            HubHit { model, estimated_size, fit }
        })
        .collect())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HubModel {
    detail: ModelDetail,
    /// One per variant, same order.
    fits: Vec<Fit>,
    installed: Installed,
}

#[derive(Serialize)]
pub struct Installed {
    /// Quants of this repo in LampixIA's library.
    lampix: Vec<String>,
    /// Quants of this repo pulled into Ollama.
    ollama: Vec<String>,
}

#[tauri::command]
pub async fn hub_model(
    state: State<'_, AppState>,
    repo_id: String,
    context: u64,
    device: Device,
) -> CmdResult<HubModel> {
    let (detail, hardware, ollama_models) = tokio::join!(
        state.model_detail(&repo_id),
        state.hardware(false),
        ollama_models(&state),
    );
    let (detail, hardware) = (detail?, hardware?);

    let fits = detail
        .variants
        .iter()
        .map(|variant| {
            let input = FitInput {
                weights: variant.size,
                meta: detail.meta.as_ref(),
                params: detail.summary.params,
                context,
                device,
            };
            estimate(&hardware, &input)
        })
        .collect();

    let lampix = state
        .library
        .list()?
        .into_iter()
        .filter(|m| m.repo.eq_ignore_ascii_case(&repo_id))
        .map(|m| m.quant)
        .collect();
    let pulled: Vec<String> =
        ollama_models.unwrap_or_default().into_iter().map(|m| m.name.to_lowercase()).collect();
    let ollama = detail
        .variants
        .iter()
        .filter(|v| pulled.contains(&ollama::hf_model_name(&repo_id, &v.quant).to_lowercase()))
        .map(|v| v.quant.clone())
        .collect();

    Ok(HubModel { detail, fits, installed: Installed { lampix, ollama } })
}

// ---------------------------------------------------------------- runtimes

#[tauri::command]
pub async fn runtimes_status(state: State<'_, AppState>) -> CmdResult<Vec<RuntimeStatus>> {
    let running = state.loaded().is_some();
    let mut all = vec![state.llama.status(running)];
    all.extend(state.engines.status_all().await);
    Ok(all)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LlamaVariants {
    #[serde(flatten)]
    builds: Builds,
    installed: Option<InstalledBuildRef>,
}

#[derive(Serialize)]
pub struct InstalledBuildRef {
    tag: String,
    variant: String,
    backend: String,
}

#[tauri::command]
pub async fn llama_variants(state: State<'_, AppState>) -> CmdResult<LlamaVariants> {
    let hardware = state.hardware(false).await?;
    let builds = state.llama_builds(&hardware).await?;
    let installed = state.llama.installed().map(|b| InstalledBuildRef {
        tag: b.tag,
        variant: b.variant,
        backend: b.backend,
    });
    Ok(LlamaVariants { builds, installed })
}

#[tauri::command]
pub async fn runtime_install(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RuntimeId,
    variant: Option<String>,
) -> CmdResult<String> {
    ensure_idle(&state, id)?;
    if id == RuntimeId::LlamaCpp && state.llama.installed().is_some() {
        // Switching to another build replaces the one the server may be running.
        unload(&state).await;
    }
    let hardware = state.hardware(false).await?;
    let (llama, engines) = (state.llama.clone(), state.engines.clone());
    let (name, of_name) = (runtime_name(id), of(runtime_name(id)));
    let title = tr!("Installing {name}", "Installation {of_name}", "Instalación de {name}");
    let task = state.tasks.spawn(&app, TaskKind::RuntimeInstall, title, runtime_subject(id), move |progress, cancel| async move {
        match id {
            RuntimeId::LlamaCpp => {
                llama.install(variant.as_deref(), &hardware, &*progress, &cancel).await?;
            }
            other => engines.install(other, &*progress, &cancel).await?,
        }
        Ok(())
    })?;
    state.forget_builds();
    Ok(task)
}

#[tauri::command]
pub async fn runtime_uninstall(app: AppHandle, state: State<'_, AppState>, id: RuntimeId) -> CmdResult<String> {
    ensure_idle(&state, id)?;
    if id == RuntimeId::LlamaCpp {
        // The server's binary cannot be deleted while it runs (Windows).
        unload(&state).await;
    }
    let (llama, engines) = (state.llama.clone(), state.engines.clone());
    let (name, of_name) = (runtime_name(id), of(runtime_name(id)));
    let title = tr!("Uninstalling {name}", "Désinstallation {of_name}", "Desinstalación de {name}");
    let task = state.tasks.spawn(&app, TaskKind::RuntimeUninstall, title, runtime_subject(id), move |progress, cancel| async move {
        match id {
            RuntimeId::LlamaCpp => llama.uninstall().await?,
            other => engines.uninstall(other, &*progress, &cancel).await?,
        }
        Ok(())
    })?;
    Ok(task)
}

#[tauri::command]
pub async fn runtime_update(app: AppHandle, state: State<'_, AppState>, id: RuntimeId) -> CmdResult<String> {
    ensure_idle(&state, id)?;
    if id == RuntimeId::LlamaCpp {
        unload(&state).await;
    }
    let hardware = state.hardware(false).await?;
    let (llama, engines) = (state.llama.clone(), state.engines.clone());
    let (name, of_name) = (runtime_name(id), of(runtime_name(id)));
    let title = tr!("Updating {name}", "Mise à jour {of_name}", "Actualización de {name}");
    let task = state.tasks.spawn(&app, TaskKind::RuntimeUpdate, title, runtime_subject(id), move |progress, cancel| async move {
        match id {
            RuntimeId::LlamaCpp => {
                llama.update(&hardware, &*progress, &cancel).await?;
            }
            other => engines.update(other, &*progress, &cancel).await?,
        }
        Ok(())
    })?;
    state.forget_builds();
    Ok(task)
}

#[tauri::command]
pub async fn runtime_start(state: State<'_, AppState>, id: RuntimeId) -> CmdResult<()> {
    if id == RuntimeId::LlamaCpp {
        return Err(anyhow!(pick(
            "The built-in runtime starts when you load an installed model (Runtimes page).",
            "Le moteur intégré démarre quand vous chargez un modèle installé (page Moteurs).",
            "El motor integrado se inicia cuando cargas un modelo instalado (página Motores).",
        ))
        .into());
    }
    Ok(state.engines.start(id).await?)
}

#[tauri::command]
pub async fn runtime_stop(state: State<'_, AppState>, id: RuntimeId) -> CmdResult<()> {
    if id == RuntimeId::LlamaCpp {
        unload(&state).await;
        return Ok(());
    }
    Ok(state.engines.stop(id).await?)
}

// ---------------------------------------------------------------- local models

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    Lampix,
    Ollama,
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Target::Lampix => "lampix",
            Target::Ollama => "ollama",
        })
    }
}

#[tauri::command]
pub async fn model_install(
    app: AppHandle,
    state: State<'_, AppState>,
    repo_id: String,
    quant: String,
    target: Target,
) -> CmdResult<String> {
    let subject = format!("model:{target}:{repo_id}:{quant}");
    let http = state.http.clone();
    let task = match target {
        Target::Lampix => {
            let detail = state.model_detail(&repo_id).await?;
            let variant = detail
                .variants
                .iter()
                .find(|v| v.quant == quant)
                .cloned()
                .ok_or_else(|| {
                    anyhow!(tr!(
                        "Variant {quant} not found in {repo_id}",
                        "Variante {quant} introuvable pour {repo_id}",
                        "No se encuentra la variante {quant} en {repo_id}",
                    ))
                })?;
            let library = state.library.clone();
            let token = state.hf_token().await;
            let name = &detail.summary.name;
            let of_name = of(name);
            let title = tr!(
                "Downloading {name} ({quant})",
                "Téléchargement {of_name} ({quant})",
                "Descarga de {name} ({quant})",
            );
            state.tasks.spawn(&app, TaskKind::ModelInstall, title, subject, move |progress, cancel| async move {
                let token = token.as_deref();
                library
                    .install(&http, &detail.summary, &variant, detail.meta.as_ref(), token, &*progress, &cancel)
                    .await?;
                Ok(())
            })?
        }
        Target::Ollama => {
            let name = ollama::hf_model_name(&repo_id, &quant);
            let short = short_name(&repo_id);
            let of_short = of(short);
            let title = tr!(
                "Downloading {short} into Ollama ({quant})",
                "Téléchargement dans Ollama {of_short} ({quant})",
                "Descarga en Ollama de {short} ({quant})",
            );
            state.tasks.spawn(&app, TaskKind::ModelInstall, title, subject, move |progress, cancel| async move {
                ollama::pull(&http, &ollama::default_url(), &name, &*progress, &cancel).await?;
                Ok(())
            })?
        }
    };
    Ok(task)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalModels {
    lampix: Vec<LocalModel>,
    ollama: Vec<OllamaModel>,
    ollama_reachable: bool,
}

#[tauri::command]
pub async fn local_models(state: State<'_, AppState>) -> CmdResult<LocalModels> {
    let lampix = state.library.list()?;
    let (ollama, ollama_reachable) = match ollama_models(&state).await {
        Some(models) => (models, true),
        None => (Vec::new(), false),
    };
    Ok(LocalModels { lampix, ollama, ollama_reachable })
}

#[tauri::command]
pub async fn model_delete(state: State<'_, AppState>, target: Target, id: String) -> CmdResult<()> {
    match target {
        Target::Lampix => {
            if state.tasks.list().iter().any(|t| t.subject.starts_with("model:lampix:") && is_running(t)) {
                return Err(anyhow!(pick(
                    "Wait for the current downloads to finish before deleting a model.",
                    "Attendez la fin des téléchargements en cours avant de supprimer un modèle.",
                    "Espera a que terminen las descargas en curso antes de eliminar un modelo.",
                ))
                .into());
            }
            let served = state.loaded().as_ref().is_some_and(|(info, _)| info.model_id == id);
            if served {
                unload(&state).await;
            }
            state.library.delete(&id)?;
        }
        Target::Ollama => ollama::delete(&state.http, &ollama::default_url(), &id).await?,
    }
    Ok(())
}

// ---------------------------------------------------------------- built-in server

#[tauri::command]
pub async fn server_status(state: State<'_, AppState>) -> CmdResult<Option<ServerInfo>> {
    // While a model loads the lock is taken: report what is known.
    if let Ok(mut server) = state.server.try_lock()
        && let Some(running) = server.as_mut()
        && !running.is_alive()
    {
        *server = None;
        *state.loaded() = None;
    }
    Ok(state.loaded().as_ref().map(|(info, _)| info.clone()))
}

#[tauri::command]
pub async fn server_load(
    state: State<'_, AppState>,
    model_id: String,
    device: Device,
    context: u32,
) -> CmdResult<ServerInfo> {
    Ok(load(&state, model_id, device, context).await?)
}

async fn load(state: &AppState, model_id: String, device: Device, context: u32) -> anyhow::Result<ServerInfo> {
    let build = state
        .llama
        .installed()
        .ok_or_else(|| {
            anyhow!(pick(
                "Install the built-in llama.cpp runtime first (Runtimes page).",
                "Installez d'abord le moteur intégré llama.cpp (page Moteurs).",
                "Instala primero el motor llama.cpp integrado (página Motores).",
            ))
        })?;
    let model = state.library.get(&model_id)?.ok_or_else(|| {
        anyhow!(tr!("Model not found: {model_id}", "Modèle introuvable : {model_id}", "Modelo no encontrado: {model_id}"))
    })?;
    let context = match model.meta.as_ref().and_then(|m| m.context_length) {
        Some(max) if max > 0 => context.min(u32::try_from(max).unwrap_or(u32::MAX)),
        _ => context,
    };

    let mut server = state.server.lock().await;
    if let Some(old) = server.take() {
        *state.loaded() = None;
        if let Err(error) = old.stop().await {
            eprintln!("lampix: llama-server did not stop cleanly: {error:#}");
        }
        // Let the driver release the memory before measuring it again.
        tokio::time::sleep(Duration::from_millis(400)).await;
    }

    // Free memory is measured now, not when the app started.
    let hardware = state.hardware(true).await?;
    let fit = estimate(
        &hardware,
        &FitInput {
            weights: model.size,
            meta: model.meta.as_ref(),
            params: model.params,
            context: u64::from(context),
            device,
        },
    );
    let gpu_layers = match (device, fit.verdict) {
        (Device::Cpu, _) | (_, Verdict::Cpu) => Some(0),
        (_, Verdict::NoGpu) => bail!(pick(
            "No usable GPU was found: choose Auto or CPU.",
            "Aucun GPU utilisable n'a été détecté : choisissez Auto ou CPU.",
            "No se detectó ninguna GPU utilizable: elige Auto o CPU.",
        )),
        (_, Verdict::TooBig) => {
            let needed = gib(fit.needed);
            bail!(tr!(
                "Not enough memory: this model needs about {needed} with a {context}-token context. \
                 Try a shorter context or a lighter quantization.",
                "Mémoire insuffisante : ce modèle demande environ {needed} avec un contexte de {context} jetons. \
                 Essayez un contexte plus court ou une quantification plus légère.",
                "Memoria insuficiente: este modelo necesita unos {needed} con un contexto de {context} tokens. \
                 Prueba un contexto más corto o una cuantización más ligera.",
            ))
        }
        // Everything fits: all layers, the output layer included (llama.cpp
        // counts one more layer than the GGUF block count).
        (_, Verdict::Gpu) => None,
        (_, Verdict::Hybrid) => fit.gpu_layers,
    };
    let all_layers = model.meta.as_ref().and_then(|m| m.block_count).map(|n| n + 1);

    let logs = state.data_dir.join("logs");
    std::fs::create_dir_all(&logs).with_context(|| {
        pick(
            "Could not create the logs folder",
            "Impossible de créer le dossier des journaux",
            "No se pudo crear la carpeta de registros",
        )
    })?;
    let alias = format!("{}:{}", short_name(&model.repo), model.quant);
    let options = ServerOptions {
        model_path: model.path.clone(),
        alias: alias.clone(),
        context,
        device,
        gpu_layers,
        threads: None,
    };
    let started = LlamaServer::start(&build, options, &logs.join("llama-server.log")).await?;

    let info = ServerInfo {
        model_id,
        alias,
        device,
        context,
        gpu_layers: all_layers.map_or(started.gpu_layers(), |n| started.gpu_layers().min(n)),
        port: started.port(),
    };
    let endpoint = Endpoint::new(LAMPIX_ENDPOINT, RuntimeKind::LlamaCpp, "LampixIA (llama.cpp)", started.base_url());
    *state.loaded() = Some((info.clone(), endpoint));
    *server = Some(started);
    Ok(info)
}

#[tauri::command]
pub async fn server_unload(state: State<'_, AppState>) -> CmdResult<()> {
    unload(&state).await;
    Ok(())
}

/// Stops the built-in server, if any. Never fails: a server that will not stop
/// cleanly is killed when dropped.
pub async fn unload(state: &AppState) {
    let mut server = state.server.lock().await;
    *state.loaded() = None;
    if let Some(running) = server.take()
        && let Err(error) = running.stop().await
    {
        eprintln!("lampix: llama-server did not stop cleanly: {error:#}");
    }
}

/// The built-in endpoint, when a model is loaded.
pub fn lampix_endpoint(state: &AppState) -> Option<Endpoint> {
    state.loaded().as_ref().map(|(_, endpoint)| endpoint.clone())
}

// ---------------------------------------------------------------- Hugging Face token

#[derive(Serialize)]
pub struct HfTokenStatus {
    set: bool,
    user: Option<String>,
    error: Option<String>,
}

#[tauri::command]
pub async fn hf_token_status(state: State<'_, AppState>) -> CmdResult<HfTokenStatus> {
    let read = tauri::async_runtime::spawn_blocking(secrets::hf_token).await?;
    let token = match read {
        Ok(token) => token,
        Err(error) => return Ok(HfTokenStatus { set: false, user: None, error: Some(secrets::describe(&error)) }),
    };
    let known_user = {
        let mut hf = state.hf();
        if hf.token != token {
            hf.user = None;
        }
        hf.loaded = true;
        hf.token = token.clone();
        hf.user.clone()
    };
    let Some(token) = token else {
        return Ok(HfTokenStatus { set: false, user: None, error: None });
    };
    if known_user.is_some() {
        return Ok(HfTokenStatus { set: true, user: known_user, error: None });
    }
    // Offline is not an error: the token stays set, the name comes later.
    let (user, error) = match lampix_hub::whoami(&state.http, &token).await {
        Ok(user) => (Some(user.name), None),
        Err(error @ lampix_hub::Error::InvalidToken) => (None, Some(error.to_string())),
        Err(_) => (None, None),
    };
    state.hf().user.clone_from(&user);
    Ok(HfTokenStatus { set: true, user, error })
}

#[tauri::command]
pub async fn hf_token_set(state: State<'_, AppState>, token: String) -> CmdResult<HfTokenStatus> {
    let token = token.trim().to_owned();
    if token.is_empty() {
        return Err(anyhow!(pick("The token is empty.", "Le jeton est vide.", "El token está vacío.")).into());
    }
    // Checked before it is stored: a typo never ends up in the keychain.
    let user = lampix_hub::whoami(&state.http, &token).await?;
    let stored = token.clone();
    tauri::async_runtime::spawn_blocking(move || secrets::set_hf_token(&stored))
        .await?
        .map_err(|e| anyhow!(secrets::describe(&e)))?;
    {
        let mut hf = state.hf();
        hf.loaded = true;
        hf.token = Some(token);
        hf.user = Some(user.name.clone());
    }
    state.forget_details();
    Ok(HfTokenStatus { set: true, user: Some(user.name), error: None })
}

#[tauri::command]
pub async fn hf_token_clear(state: State<'_, AppState>) -> CmdResult<()> {
    tauri::async_runtime::spawn_blocking(secrets::clear_hf_token)
        .await?
        .map_err(|e| anyhow!(secrets::describe(&e)))?;
    *state.hf() = crate::state::HfAuth { loaded: true, token: None, user: None };
    state.forget_details();
    Ok(())
}

// ---------------------------------------------------------------- tasks

#[tauri::command]
pub fn tasks_list(state: State<'_, AppState>) -> Vec<Task> {
    state.tasks.list()
}

#[tauri::command]
pub fn task_cancel(state: State<'_, AppState>, task_id: String) {
    state.tasks.cancel(&task_id);
}

// ---------------------------------------------------------------- helpers

fn runtime_name(id: RuntimeId) -> &'static str {
    match id {
        RuntimeId::LlamaCpp => "llama.cpp",
        RuntimeId::Ollama => "Ollama",
        RuntimeId::LmStudio => "LM Studio",
        RuntimeId::Vllm => "vLLM",
    }
}

/// Same ids as the IPC (`RuntimeId`'s serde names).
fn runtime_subject(id: RuntimeId) -> String {
    let id = match id {
        RuntimeId::LlamaCpp => "llama-cpp",
        RuntimeId::Ollama => "ollama",
        RuntimeId::LmStudio => "lm-studio",
        RuntimeId::Vllm => "vllm",
    };
    format!("runtime:{id}")
}

/// Refuses to remove or update a runtime while another task works on it.
fn ensure_idle(state: &AppState, id: RuntimeId) -> anyhow::Result<()> {
    if state.tasks.is_running(&runtime_subject(id)) {
        let name = runtime_name(id);
        bail!(tr!(
            "An operation is already running on {name}.",
            "Une opération est déjà en cours sur {name}.",
            "Ya hay una operación en curso en {name}.",
        ));
    }
    Ok(())
}

fn is_running(task: &Task) -> bool {
    task.state == crate::tasks::TaskState::Running
}

/// The models pulled into Ollama, or `None` when it does not answer. A running
/// Ollama answers in milliseconds, while on Windows a refused connection to
/// localhost takes about 2 s: the short timeout keeps pages fast.
async fn ollama_models(state: &AppState) -> Option<Vec<OllamaModel>> {
    let url = ollama::default_url();
    let list = ollama::list(&state.http, &url);
    tokio::time::timeout(Duration::from_millis(500), list).await.ok()?.ok()
}

/// "unsloth/Qwen3-0.6B-GGUF" → "Qwen3-0.6B-GGUF".
fn short_name(repo: &str) -> &str {
    repo.rsplit('/').next().unwrap_or(repo)
}

/// French elision, for the `fr` texts: "d'Ollama", "de LM Studio".
fn of(name: &str) -> String {
    if name.starts_with(['A', 'E', 'I', 'O', 'U', 'a', 'e', 'i', 'o', 'u']) {
        format!("d'{name}")
    } else {
        format!("de {name}")
    }
}

/// "1.5 GB", "1,5 Go", "1,5 GB".
fn gib(bytes: u64) -> String {
    let size = format!("{:.1}", bytes as f64 / (1u64 << 30) as f64);
    let comma = size.replace('.', ",");
    tr!("{size} GB", "{comma} Go", "{comma} GB")
}

#[cfg(test)]
mod tests {
    use lampix_i18n::{Lang, with_lang};

    use super::*;

    #[test]
    fn subjects_use_the_ipc_ids() {
        assert_eq!(runtime_subject(RuntimeId::LmStudio), "runtime:lm-studio");
        assert_eq!(runtime_subject(RuntimeId::LlamaCpp), "runtime:llama-cpp");
    }

    #[test]
    fn helpers() {
        assert_eq!(short_name("unsloth/Qwen3-0.6B-GGUF"), "Qwen3-0.6B-GGUF");
        assert_eq!(short_name("no-author"), "no-author");
        assert_eq!(gib(3 << 29), "1.5 GB");
        assert_eq!(with_lang(Lang::Fr, || gib(3 << 29)), "1,5 Go");
        assert_eq!(with_lang(Lang::Es, || gib(3 << 29)), "1,5 GB");
    }

    #[test]
    fn french_elides_before_vowels() {
        assert_eq!(of("Ollama"), "d'Ollama");
        assert_eq!(of("LM Studio"), "de LM Studio");
    }
}
