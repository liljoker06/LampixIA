//! Commands for the model hub (the Models page), the runtimes (the Runtimes
//! page) and the built-in server: llama.cpp, or stable-diffusion.cpp for the models
//! that make pictures. The one that takes dictation is run by `voice`.

use std::{fmt, time::Duration};

use anyhow::{Context, anyhow, bail};
use djinio_core::{Cancel, ModelRef, Progress, RuntimeId, RuntimeStatus};
use djinio_hardware::{Device, Gpu, Hardware};
use djinio_hub::{
    Family, Fit, FitInput, ModelDetail, ModelKind, ModelSummary, Next, PartRole, SearchQuery, SortBy, Verdict, estimate,
    estimate_picture, estimated_q4_size, is_encoder,
};
use djinio_i18n::{pick, tr};
use djinio_inference::{Endpoint, EndpointStatus, RuntimeKind};
use djinio_knowledge::{Capabilities, CatalogLicense, CatalogModel};
use djinio_llama::{
    Builds, Eyes, LlamaServer, LocalModel, PictureServer, PictureSetup, PinnedEngine, ServerOptions, find_eyes,
    find_part,
};
use djinio_runtime::ollama::{self, OllamaModel};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};

use crate::{
    commands,
    error::CmdResult,
    knowledge::{self, KnowledgeState},
    secrets,
    state::{AppState, Loaded, Server, ServerInfo},
    storage,
    tasks::{ProgressFn, Task, TaskKind},
    trial, voice,
};

/// Id of the built-in server in the model picker.
pub const DJINIO_ENDPOINT: &str = "djinio";
/// Its id while it holds an image model: what tells the two apart everywhere.
pub const IMAGES_ENDPOINT: &str = "djinio-images";
/// The engine of the image models.
const SD: &str = "stable-diffusion.cpp";
/// whisper.cpp publishes no server for macOS: Homebrew has one.
pub const HOMEBREW_WHISPER: bool = cfg!(target_os = "macos");

/// What reading a picture takes, besides the file that does it.
const SIGHT_MEMORY: u64 = 512 << 20;
/// The time a driver needs to give back the memory of a server that ended.
const RELEASE: Duration = Duration::from_millis(400);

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

#[derive(Serialize)]
pub struct HubHits {
    hits: Vec<HubHit>,
    /// How many models matched that Djinio can't run: video, voice…
    hidden: usize,
    /// Made for adults: left out when nothing is searched for.
    adult: usize,
    /// To give back for the next page; `None` when there is nothing more.
    next: Option<Next>,
}

#[tauri::command]
pub async fn hub_search(
    state: State<'_, AppState>,
    kind: ModelKind,
    text: String,
    sort: SortBy,
    context: u64,
    device: Device,
    after: Option<Next>,
) -> CmdResult<HubHits> {
    let query = SearchQuery { text: text.trim().to_owned(), sort, kind, after };
    let token = state.hf_token().await;
    let (found, hardware) =
        tokio::join!(djinio_hub::search(&state.http, &query, token.as_deref()), state.hardware(false));
    let (found, hardware) = (found?, hardware?);
    let hits = found.models.into_iter().map(|model| hub_hit(&hardware, model, context, device)).collect();
    Ok(HubHits { hits, hidden: found.hidden, adult: found.adult, next: found.next })
}

/// Models the app already knows (the user's favorites), with what runs here today: nothing is
/// asked of Hugging Face.
#[tauri::command]
pub async fn hub_known(
    state: State<'_, AppState>,
    models: Vec<ModelSummary>,
    context: u64,
    device: Device,
) -> CmdResult<Vec<HubHit>> {
    let hardware = state.hardware(false).await?;
    Ok(models.into_iter().map(|model| hub_hit(&hardware, model, context, device)).collect())
}

fn hub_hit(hardware: &Hardware, model: ModelSummary, context: u64, device: Device) -> HubHit {
    let estimated_size = model.params.map(estimated_q4_size);
    let fit = estimated_size.map(|weights| match Family::of_model(&model) {
        Some(family) => estimate_picture(hardware, weights, family, device),
        None => estimate(hardware, &FitInput { weights, meta: None, params: model.params, context, device }),
    });
    HubHit { model, estimated_size, fit }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HubModel {
    detail: ModelDetail,
    /// One per variant, same order.
    fits: Vec<Fit>,
    installed: Installed,
    /// What the curated catalog says of it, when it is listed there.
    catalog: Option<CatalogInfo>,
    /// What an image model needs; `None` when Djinio doesn't know its family.
    image: Option<ImageNeeds>,
}

/// What it takes to run an image model, besides its own file.
#[derive(Serialize)]
pub struct ImageNeeds {
    family: &'static str,
    parts: Vec<ImagePart>,
    /// Whether it can also change pictures, and what more it needs for that.
    edits: bool,
    eyes: Option<ImagePart>,
    engine: ImageEngine,
}

#[derive(Serialize)]
pub struct ImageEngine {
    name: &'static str,
    installed: bool,
    /// Of the build that suits this machine.
    size: Option<u64>,
}

/// A piece that goes with image models: those of a family share it.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ImagePart {
    /// In the library: what it is there, or will be.
    id: String,
    role: &'static str,
    name: &'static str,
    repo: &'static str,
    size: u64,
    installed: bool,
}

fn image_parts(family: &Family, installed: &[LocalModel]) -> Vec<ImagePart> {
    let parts = family.parts().into_iter().map(|part| {
        let found = find_part(installed, part);
        ImagePart {
            id: found.map_or_else(|| djinio_llama::Library::id_for(part.repo, part.label), |model| model.id.clone()),
            role: match part.role {
                PartRole::Encoder => "encoder",
                PartRole::Decoder => "decoder",
            },
            name: part.name,
            repo: part.repo,
            size: found.map_or(part.size, |model| model.size),
            installed: found.is_some(),
        }
    });
    parts.collect()
}

/// What the text encoder needs besides, for the families that change pictures with it.
fn eyes_part(family: &Family, installed: &[LocalModel]) -> Option<ImagePart> {
    let (eyes, encoder) = (family.eyes?, family.encoder);
    let there = find_eyes(installed, family);
    let id = find_part(installed, encoder).map(|model| model.id.clone());
    Some(ImagePart {
        id: id.unwrap_or_else(|| djinio_llama::Library::id_for(encoder.repo, encoder.label)),
        role: "eyes",
        name: eyes.path,
        repo: encoder.repo,
        size: there.map_or(eyes.size, |file| file.size),
        installed: there.is_some(),
    })
}

/// The family of an image model's page, which then only keeps the files Djinio can run: some
/// repositories hold a text encoder, or another model, next to it.
fn keep_family(detail: &mut ModelDetail) -> Option<&'static Family> {
    if detail.summary.kind != ModelKind::Image
        || is_encoder(detail.meta.as_ref().and_then(|meta| meta.architecture.as_deref()))
    {
        return None;
    }
    let (repo, base) = (&detail.summary.id, detail.summary.base_model.as_deref());
    let of = |variant: &djinio_hub::Variant| Family::of(&variant.files.first()?.path, repo, base);
    let family = detail.variants.iter().find_map(of)?;
    detail.variants.retain(|variant| of(variant) == Some(family));
    Some(family)
}

/// The catalog's own words on a model: what the hub search can't know.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogInfo {
    family: Option<String>,
    capabilities: Capabilities,
    uses: Vec<String>,
    note: Option<String>,
    license: Option<CatalogLicense>,
}

impl CatalogInfo {
    fn of(entry: &CatalogModel) -> Self {
        Self {
            family: entry.family.clone(),
            capabilities: entry.capabilities,
            uses: entry.uses.clone(),
            note: entry.note.clone(),
            license: entry.license.clone(),
        }
    }
}

#[derive(Serialize)]
pub struct Installed {
    /// Quants of this repo in Djinio's library.
    djinio: Vec<String>,
    /// Quants of this repo pulled into Ollama.
    ollama: Vec<String>,
}

#[tauri::command]
pub async fn hub_model(
    state: State<'_, AppState>,
    knowledge: State<'_, KnowledgeState>,
    repo_id: String,
    context: u64,
    device: Device,
) -> CmdResult<HubModel> {
    // A model of the catalog comes with its files and shape: no need to ask Hugging Face.
    let listed = knowledge.data.catalog().and_then(|c| c.model(&repo_id).cloned());
    let detail = async {
        match listed.as_ref().filter(|entry| !entry.variants.is_empty()) {
            Some(entry) => Ok(catalog_detail(entry)),
            None => state.model_detail(&repo_id).await,
        }
    };
    let (detail, hardware, ollama_models) = tokio::join!(detail, state.hardware(false), ollama_models(&state));
    let (mut detail, hardware) = (detail?, hardware?);
    let family = keep_family(&mut detail);

    let fits = detail
        .variants
        .iter()
        .map(|variant| {
            if let Some(family) = family {
                return estimate_picture(&hardware, variant.size, family, device);
            }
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

    let library = state.library.list()?;
    let image = family.map(|family| ImageNeeds {
        family: family.name,
        parts: image_parts(family, &library),
        edits: family.edits.is_some(),
        eyes: eyes_part(family, &library),
        engine: ImageEngine {
            name: SD,
            installed: state.sd.installed().is_some(),
            size: state.sd.variants(&hardware).ok().and_then(|builds| {
                builds.variants.iter().find(|variant| variant.recommended).map(|variant| variant.size)
            }),
        },
    });
    let djinio = library.into_iter().filter(|m| m.repo.eq_ignore_ascii_case(&repo_id)).map(|m| m.quant).collect();
    let pulled: Vec<String> =
        ollama_models.unwrap_or_default().into_iter().map(|m| m.name.to_lowercase()).collect();
    let ollama = detail
        .variants
        .iter()
        .filter(|v| pulled.contains(&ollama::hf_model_name(&repo_id, &v.quant).to_lowercase()))
        .map(|v| v.quant.clone())
        .collect();

    let catalog = listed.as_ref().map(CatalogInfo::of);
    Ok(HubModel { detail, fits, installed: Installed { djinio, ollama }, catalog, image })
}

/// One model of the curated catalog, as its card shows it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogHit {
    model: ModelSummary,
    #[serde(flatten)]
    info: CatalogInfo,
    /// The variant the card speaks for: the one the model page recommends here.
    quant: Option<String>,
    /// Its size, or an estimate from the parameter count when the catalog lists no files.
    size: Option<u64>,
    estimated: bool,
    fit: Option<Fit>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogView {
    generated_at: String,
    models: Vec<CatalogHit>,
}

/// The hub's recommendations: the curated catalog, each model with whether it runs
/// here, computed from the catalog alone (nothing is asked of Hugging Face). `None`
/// when there is no catalog: the hub then shows its live search.
#[tauri::command]
pub async fn hub_catalog(
    app: AppHandle,
    state: State<'_, AppState>,
    context: u64,
    device: Device,
) -> CmdResult<Option<CatalogView>> {
    let Some(catalog) = knowledge::catalog(&app).await else { return Ok(None) };
    let hardware = state.hardware(false).await?;
    let models = catalog.models.iter().map(|entry| catalog_hit(&hardware, entry, context, device)).collect();
    Ok(Some(CatalogView { generated_at: catalog.generated_at.clone(), models }))
}

fn catalog_hit(hardware: &Hardware, entry: &CatalogModel, context: u64, device: Device) -> CatalogHit {
    let detail = catalog_detail(entry);
    let fit_of = |weights| {
        estimate(hardware, &FitInput { weights, meta: entry.meta.as_ref(), params: entry.summary.params, context, device })
    };
    let fits: Vec<Fit> = detail.variants.iter().map(|v| fit_of(v.size)).collect();
    let (quant, size, estimated, fit) = match recommended_variant(&detail.variants, &fits) {
        Some(i) => (Some(detail.variants[i].quant.clone()), Some(detail.variants[i].size), false, fits.get(i).cloned()),
        None => {
            let size = entry.summary.params.map(estimated_q4_size);
            (None, size, true, size.map(fit_of))
        }
    };
    CatalogHit { model: detail.summary, info: CatalogInfo::of(entry), quant, size, estimated, fit }
}

/// The model page of a catalog entry. Its id is the catalog's (the one cards open),
/// and a summary that leaves out the author or the name gets them from the id.
fn catalog_detail(entry: &CatalogModel) -> ModelDetail {
    let mut summary = entry.summary.clone();
    summary.id.clone_from(&entry.id);
    let (author, name) = entry.id.split_once('/').unwrap_or(("", entry.id.as_str()));
    if summary.author.is_empty() {
        summary.author = author.to_owned();
    }
    if summary.name.is_empty() {
        summary.name = name.to_owned();
    }
    ModelDetail { summary, variants: entry.variants.clone(), meta: entry.meta.clone(), projector: None }
}

/// The variant to show on a card, chosen as the model page does: the largest that fits
/// on the GPU (Q8 at most), else a usual 4-bit one that runs, else the smallest that
/// runs. When none runs, the smallest, so the card says it is too big.
fn recommended_variant(variants: &[djinio_hub::Variant], fits: &[Fit]) -> Option<usize> {
    const PREFERRED: [&str; 4] = ["q4_k_m", "q4_k_s", "iq4_xs", "q4_0"];
    let indexed: Vec<usize> = (0..variants.len().min(fits.len())).collect();
    let smallest = |pool: &[usize]| pool.iter().copied().min_by_key(|&i| variants[i].size);
    let on_gpu: Vec<usize> = indexed.iter().copied().filter(|&i| fits[i].verdict == Verdict::Gpu).collect();
    if !on_gpu.is_empty() {
        let full = |i: &usize| matches!(variants[*i].quant.to_ascii_lowercase().as_str(), "f16" | "bf16" | "f32");
        let sensible: Vec<usize> = on_gpu.iter().copied().filter(|i| !full(i)).collect();
        let pool = if sensible.is_empty() { on_gpu } else { sensible };
        return pool.into_iter().max_by_key(|&i| variants[i].size);
    }
    let runs: Vec<usize> =
        indexed.iter().copied().filter(|&i| matches!(fits[i].verdict, Verdict::Hybrid | Verdict::Cpu)).collect();
    if runs.is_empty() {
        return smallest(&indexed);
    }
    PREFERRED
        .iter()
        .find_map(|quant| {
            runs.iter().copied().find(|&i| {
                let name = variants[i].quant.to_ascii_lowercase();
                name.strip_prefix("ud-").unwrap_or(&name) == *quant
            })
        })
        .or_else(|| smallest(&runs))
}

/// What the catalog says each model can do, for the model picker: read from the
/// catalog kept on this computer, never from the network.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelCapabilities {
    id: String,
    #[serde(flatten)]
    capabilities: Capabilities,
}

#[tauri::command]
pub fn catalog_capabilities(knowledge: State<'_, KnowledgeState>) -> Vec<ModelCapabilities> {
    knowledge.data.catalog().map_or_else(Vec::new, |catalog| {
        catalog.models.iter().map(|m| ModelCapabilities { id: m.id.clone(), capabilities: m.capabilities }).collect()
    })
}

// ---------------------------------------------------------------- runtimes

#[tauri::command]
pub async fn runtimes_status(state: State<'_, AppState>) -> CmdResult<Vec<RuntimeStatus>> {
    let running = state.loaded().as_ref().map(|loaded| loaded.info.kind);
    let mut all = vec![
        state.llama.status(running == Some(ModelKind::Text)),
        state.sd.status(running == Some(ModelKind::Image)),
        if HOMEBREW_WHISPER {
            state.engines.status(RuntimeId::WhisperCpp).await
        } else {
            // It starts with the microphone: nothing to tell here.
            state.whisper.status(false)
        },
    ];
    all.extend(state.engines.status_all().await);
    Ok(all)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeVariants {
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

/// The builds of a built-in runtime.
#[tauri::command]
pub async fn runtime_variants(state: State<'_, AppState>, id: RuntimeId) -> CmdResult<RuntimeVariants> {
    let hardware = state.hardware(false).await?;
    let (builds, installed) = match id {
        RuntimeId::LlamaCpp => (state.llama_builds(&hardware).await?, state.llama.installed()),
        RuntimeId::StableDiffusionCpp => (state.sd.variants(&hardware)?, state.sd.installed()),
        RuntimeId::WhisperCpp => (state.whisper.variants(&hardware)?, state.whisper.installed()),
        other => return Err(anyhow!("{} has no variants", runtime_name(other)).into()),
    };
    let installed = installed.map(|b| InstalledBuildRef { tag: b.tag, variant: b.variant, backend: b.backend });
    Ok(RuntimeVariants { builds, installed })
}

/// The engines Djinio brings and runs itself.
fn is_built_in(id: RuntimeId) -> bool {
    match id {
        RuntimeId::LlamaCpp | RuntimeId::StableDiffusionCpp => true,
        RuntimeId::WhisperCpp => !HOMEBREW_WHISPER,
        RuntimeId::Ollama | RuntimeId::LmStudio | RuntimeId::Vllm => false,
    }
}

/// The engines that come as files Djinio installs, to be used in a task.
fn pinned(state: &AppState, id: RuntimeId) -> Option<PinnedEngine> {
    match id {
        RuntimeId::StableDiffusionCpp => Some(state.sd.clone()),
        RuntimeId::WhisperCpp if !HOMEBREW_WHISPER => Some(state.whisper.clone()),
        _ => None,
    }
}

#[tauri::command]
pub async fn runtime_install(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RuntimeId,
    variant: Option<String>,
) -> CmdResult<String> {
    ensure_idle(&state, id)?;
    // Switching to another build replaces the one the server may be running.
    unload_from(&state, id).await;
    let hardware = state.hardware(false).await?;
    let (llama, pinned, engines) = (state.llama.clone(), pinned(&state, id), state.engines.clone());
    let (name, of_name) = (runtime_name(id), of(runtime_name(id)));
    let title = tr!("Installing {name}", "Installation {of_name}", "Instalación de {name}");
    let task = state.tasks.spawn(&app, TaskKind::RuntimeInstall, title, runtime_subject(id), move |progress, cancel| async move {
        match (id, pinned) {
            (RuntimeId::LlamaCpp, _) => {
                llama.install(variant.as_deref(), &hardware, &*progress, &cancel).await?;
            }
            (_, Some(engine)) => {
                engine.install(variant.as_deref(), &hardware, &*progress, &cancel).await?;
            }
            (other, None) => engines.install(other, &*progress, &cancel).await?,
        }
        Ok(())
    })?;
    state.forget_builds();
    Ok(task)
}

#[tauri::command]
pub async fn runtime_uninstall(app: AppHandle, state: State<'_, AppState>, id: RuntimeId) -> CmdResult<String> {
    ensure_idle(&state, id)?;
    // The server's binary cannot be deleted while it runs (Windows).
    unload_from(&state, id).await;
    let (llama, pinned, engines) = (state.llama.clone(), pinned(&state, id), state.engines.clone());
    let (name, of_name) = (runtime_name(id), of(runtime_name(id)));
    let title = tr!("Uninstalling {name}", "Désinstallation {of_name}", "Desinstalación de {name}");
    let task = state.tasks.spawn(&app, TaskKind::RuntimeUninstall, title, runtime_subject(id), move |progress, cancel| async move {
        match (id, pinned) {
            (RuntimeId::LlamaCpp, _) => llama.uninstall().await?,
            (_, Some(engine)) => engine.uninstall().await?,
            (other, None) => engines.uninstall(other, &*progress, &cancel).await?,
        }
        Ok(())
    })?;
    Ok(task)
}

#[tauri::command]
pub async fn runtime_update(app: AppHandle, state: State<'_, AppState>, id: RuntimeId) -> CmdResult<String> {
    ensure_idle(&state, id)?;
    unload_from(&state, id).await;
    let hardware = state.hardware(false).await?;
    let (llama, pinned, engines) = (state.llama.clone(), pinned(&state, id), state.engines.clone());
    let (name, of_name) = (runtime_name(id), of(runtime_name(id)));
    let title = tr!("Updating {name}", "Mise à jour {of_name}", "Actualización de {name}");
    let task = state.tasks.spawn(&app, TaskKind::RuntimeUpdate, title, runtime_subject(id), move |progress, cancel| async move {
        match (id, pinned) {
            (RuntimeId::LlamaCpp, _) => {
                llama.update(&hardware, &*progress, &cancel).await?;
            }
            (_, Some(engine)) => {
                engine.update(&hardware, &*progress, &cancel).await?;
            }
            (other, None) => engines.update(other, &*progress, &cancel).await?,
        }
        Ok(())
    })?;
    state.forget_builds();
    Ok(task)
}

#[tauri::command]
pub async fn runtime_start(state: State<'_, AppState>, id: RuntimeId) -> CmdResult<()> {
    if is_built_in(id) {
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
    if is_built_in(id) {
        unload_from(&state, id).await;
        return Ok(());
    }
    Ok(state.engines.stop(id).await?)
}

// ---------------------------------------------------------------- local models

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    Djinio,
    Ollama,
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Target::Djinio => "djinio",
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
        Target::Djinio => {
            let mut detail = state.model_detail(&repo_id).await?;
            let family = keep_family(&mut detail);
            runnable(detail.summary.kind, family)?;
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
            let rest = match family {
                Some(family) => Some(Rest::of(&state, family).await?),
                None => None,
            };
            let name = &detail.summary.name;
            let of_name = of(name);
            let title = tr!(
                "Downloading {name} ({quant})",
                "Téléchargement {of_name} ({quant})",
                "Descarga de {name} ({quant})",
            );
            // Checked last: the move may have started while the model page was read.
            storage::refuse_while_moving(&state)?;
            state.tasks.spawn(&app, TaskKind::ModelInstall, title, subject, move |progress, cancel| async move {
                let token = token.as_deref();
                if let Some(rest) = &rest {
                    library.room_for(rest.family, Some((&detail.summary.id, &variant)))?;
                }
                let model = library
                    .install(&http, &detail.summary, &variant, detail.meta.as_ref(), token, &*progress, &cancel)
                    .await?;
                if let Some(file) = detail.projector.filter(|_| model.kind == ModelKind::Text) {
                    let eyes = library.install_projector(&http, &model, &file, token, &*progress, &cancel).await;
                    if let Err(error) = eyes {
                        bail!(tr!(
                            "The model is installed, but not the file it reads pictures with: {error}",
                            "Le modèle est installé, mais pas le fichier qui lui sert à lire les images : {error}",
                            "El modelo está instalado, pero no el archivo con el que lee imágenes: {error}",
                        ));
                    }
                }
                // Last, so that a download stopped on the way still shows what it was for.
                if let Some(rest) = rest {
                    rest.install(token, &progress, &cancel).await?;
                }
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

/// What an image model needs besides its own file: its pieces, and the engine.
struct Rest {
    family: &'static Family,
    library: djinio_llama::Library,
    sd: PinnedEngine,
    http: reqwest::Client,
    hardware: Hardware,
}

impl Rest {
    /// Fails when there is no engine for this machine: better known before the download.
    async fn of(state: &AppState, family: &'static Family) -> anyhow::Result<Self> {
        let hardware = state.hardware(false).await?;
        if state.sd.installed().is_none() {
            state.sd.variants(&hardware)?;
        }
        Ok(Self { family, library: state.library.clone(), sd: state.sd.clone(), http: state.http.clone(), hardware })
    }

    /// Downloads what isn't there yet.
    async fn install(self, token: Option<&str>, progress: &ProgressFn, cancel: &Cancel) -> anyhow::Result<()> {
        for part in self.family.parts() {
            self.library.install_part(&self.http, part, token, &**progress, cancel).await?;
        }
        if self.sd.installed().is_none() {
            self.sd.install(None, &self.hardware, &**progress, cancel).await?;
        }
        // Last: without it, it already makes pictures.
        if let Err(error) = self.library.install_eyes(&self.http, self.family, token, &**progress, cancel).await {
            bail!(tr!(
                "The model can make pictures, but the file it needs to change some is missing: {error}",
                "Le modèle peut créer des images, mais il lui manque le fichier qui sert à en modifier : {error}",
                "El modelo puede crear imágenes, pero le falta el archivo para modificarlas: {error}",
            ));
        }
        Ok(())
    }
}

/// Downloads what an installed model lacks: an image model to run or to change pictures, the
/// others to look at them.
#[tauri::command]
pub async fn model_complete(app: AppHandle, state: State<'_, AppState>, model_id: String) -> CmdResult<String> {
    let model = state.library.get(&model_id)?.ok_or_else(|| not_found(&model_id))?;
    if model.kind == ModelKind::Text {
        return Ok(give_sight(app, &state, model).await?);
    }
    let family = model.family();
    runnable(model.kind, family)?;
    let family = family.ok_or_else(|| anyhow!("{model_id} lacks nothing"))?;
    let rest = Rest::of(&state, family).await?;
    let token = state.hf_token().await;
    let (name, quant) = (short_name(&model.repo).to_owned(), &model.quant);
    let title = tr!(
        "Downloading what {name} ({quant}) needs",
        "Téléchargement de ce qu'il faut à {name} ({quant})",
        "Descarga de lo que necesita {name} ({quant})",
    );
    let subject = format!("model:{}:{}:{quant}", Target::Djinio, model.repo);
    storage::refuse_while_moving(&state)?;
    let handle = app.clone();
    let task = state.tasks.spawn(&app, TaskKind::ModelInstall, title, subject, move |progress, cancel| async move {
        rest.library.room_for(family, None)?;
        rest.install(token.as_deref(), &progress, &cancel).await?;
        load_again(&handle.state::<AppState>(), &model.id, &name, &progress).await
    })?;
    Ok(task)
}

/// Downloads what lets an installed model look at pictures.
async fn give_sight(app: AppHandle, state: &AppState, model: LocalModel) -> anyhow::Result<String> {
    let (name, quant) = (short_name(&model.repo).to_owned(), &model.quant);
    let file = state.model_detail(&model.repo).await?.projector.ok_or_else(|| {
        anyhow!(tr!("{name} can't read pictures.", "{name} ne sait pas lire les images.", "{name} no sabe leer imágenes."))
    })?;
    let token = state.hf_token().await;
    let title = tr!(
        "Downloading what {name} ({quant}) needs to read pictures",
        "Téléchargement de ce qu'il faut à {name} ({quant}) pour lire les images",
        "Descarga de lo que {name} ({quant}) necesita para leer imágenes",
    );
    let subject = format!("model:{}:{}:{quant}", Target::Djinio, model.repo);
    let (library, http) = (state.library.clone(), state.http.clone());
    storage::refuse_while_moving(state)?;
    let handle = app.clone();
    state.tasks.spawn(&app, TaskKind::ModelInstall, title, subject, move |progress, cancel| async move {
        library.install_projector(&http, &model, &file, token.as_deref(), &*progress, &cancel).await?;
        load_again(&handle.state::<AppState>(), &model.id, &name, &progress).await
    })
}

/// Loads a model again with the file it just got, when it is the one at work: the user is about
/// to show it something. Not in the middle of an answer: they are told to do it later.
async fn load_again(state: &AppState, model_id: &str, name: &str, progress: &ProgressFn) -> anyhow::Result<()> {
    let served = state.loaded().as_ref().map(|loaded| loaded.info.clone()).filter(|info| info.model_id == model_id);
    if let Some(info) = served
        && !info.sees
        && !is_answering(state, DJINIO_ENDPOINT)
    {
        let of_name = of(name);
        progress(Progress::step(tr!("Loading {name} again…", "Rechargement {of_name}…", "Recargando {name}…")));
        load(state, info.model_id, info.device, info.context).await?;
    }
    Ok(())
}

/// Whether an answer needs this server (the built-in one, whatever it makes).
pub fn is_answering(state: &AppState, endpoint_id: &str) -> bool {
    let runs = state.runs();
    let store = state.store();
    runs.keys()
        .filter_map(|id| store.thread(id).ok()?.model.as_ref())
        .any(|model| model.endpoint_id == endpoint_id || (is_ours(endpoint_id) && is_ours(&model.endpoint_id)))
}

/// Whether this is the built-in server, whatever it makes.
fn is_ours(endpoint_id: &str) -> bool {
    [DJINIO_ENDPOINT, IMAGES_ENDPOINT].contains(&endpoint_id)
}

/// Whether a model can look at pictures. `None`: only trying tells.
pub async fn sees(state: &AppState, endpoint: &Endpoint, model: &str) -> Option<bool> {
    if endpoint.id == DJINIO_ENDPOINT {
        return state.loaded().as_ref().map(|loaded| loaded.info.sees);
    }
    let told = djinio_inference::sees_pictures(&state.http, endpoint, model).await;
    told.or_else(|| state.is_blind(&endpoint.id, model).then_some(false))
}

/// Whether the model can look at the pictures the user is joining, or change them if it makes
/// some, and what it lacks for that.
#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Sight {
    Sees,
    Blind,
    /// Only trying tells.
    Unknown,
    /// A file to download: see [`model_complete`].
    Lacks { model_id: String, size: u64 },
    /// The file came after the model was loaded.
    Reload { model_id: String },
    /// The engine could not use the file.
    Failed,
}

#[tauri::command]
pub async fn model_sight(state: State<'_, AppState>, model: ModelRef) -> CmdResult<Sight> {
    if !is_ours(&model.endpoint_id) {
        let endpoint = commands::find_endpoint(&state, &model.endpoint_id)?;
        let told = sees(&state, &endpoint, &model.model).await;
        return Ok(told.map_or(Sight::Unknown, |sees| if sees { Sight::Sees } else { Sight::Blind }));
    }
    let served = state.loaded().as_ref().map(|loaded| (loaded.info.clone(), loaded.sight_failed));
    let Some((info, failed)) = served else { return Ok(Sight::Unknown) };
    if info.sees {
        return Ok(Sight::Sees);
    }
    let model_id = info.model_id;
    let Some(model) = state.library.get(&model_id)? else { return Ok(Sight::Blind) };
    if failed {
        return Ok(Sight::Failed);
    }
    if let Some(family) = model.family() {
        return Ok(match eyes_part(family, &state.library.list()?) {
            Some(eyes) if eyes.installed => Sight::Reload { model_id },
            Some(eyes) => Sight::Lacks { model_id, size: eyes.size },
            None => Sight::Blind,
        });
    }
    if model.projector.is_some() {
        return Ok(Sight::Reload { model_id });
    }
    // Without the network, nothing tells what it lacks: it answers without the pictures.
    Ok(state.model_detail(&model.repo).await.map_or(Sight::Unknown, |detail| {
        detail.projector.map_or(Sight::Blind, |file| Sight::Lacks { model_id, size: file.size })
    }))
}

/// Said before gigabytes are downloaded, or read, for nothing.
fn runnable(kind: ModelKind, family: Option<&Family>) -> anyhow::Result<()> {
    match kind {
        ModelKind::Text => Ok(()),
        ModelKind::Image if family.is_some() => Ok(()),
        ModelKind::Image => bail!(pick(
            "Djinio doesn't know how to run this image model yet: it is of a kind that needs other pieces, or it changes \
             pictures instead of making them.",
            "Djinio ne sait pas encore lancer ce modèle d'images : il est d'un type qui demande d'autres pièces, ou il \
             modifie des images au lieu d'en créer.",
            "Djinio todavía no sabe ejecutar este modelo de imágenes: es de un tipo que necesita otras piezas, o modifica \
             imágenes en lugar de crearlas.",
        )),
        ModelKind::Part => bail!(pick(
            "This file is a piece of image models: load one of them instead.",
            "Ce fichier est une pièce de modèles d'images : chargez plutôt l'un d'eux.",
            "Este archivo es una pieza de modelos de imágenes: carga uno de ellos.",
        )),
        ModelKind::Voice => bail!(pick(
            "This model writes down what you dictate: use the microphone of the message box.",
            "Ce modèle écrit ce que vous dictez : utilisez le micro de la zone de message.",
            "Este modelo escribe lo que dictas: usa el micrófono del cuadro de mensaje.",
        )),
        ModelKind::Other => bail!(pick(
            "This model doesn't write text (it is for video, voice, search…): Djinio can't run it.",
            "Ce modèle n'écrit pas de texte (il sert à la vidéo, à la voix, à la recherche…) : Djinio ne peut pas le lancer.",
            "Este modelo no escribe texto (sirve para vídeo, voz, búsqueda…): Djinio no puede ejecutarlo.",
        )),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Installation {
    #[serde(flatten)]
    model: LocalModel,
    /// For a model that makes pictures.
    image: Option<LocalImage>,
    /// The installed image models this one is a piece of, by name.
    used_by: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalImage {
    /// `None` when Djinio can't run it.
    family: Option<&'static str>,
    parts: Vec<ImagePart>,
    /// Whether it can also change pictures, and what more it needs for that.
    edits: bool,
    eyes: Option<ImagePart>,
    engine_missing: bool,
}

/// The installed models, with what ties them together.
fn installations(models: &[LocalModel], engine_missing: bool) -> Vec<Installation> {
    let images: Vec<(&LocalModel, &Family)> = models.iter().filter_map(|m| Some((m, m.family()?))).collect();
    let installation = |model: &LocalModel| {
        let uses = |family: &Family| {
            family.parts().iter().any(|part| find_part(models, part).is_some_and(|piece| piece.id == model.id))
        };
        let mut used_by: Vec<String> =
            images.iter().filter(|(_, family)| uses(family)).map(|(m, _)| short_name(&m.repo).to_owned()).collect();
        used_by.sort_unstable();
        used_by.dedup();
        let family = model.family();
        Installation {
            image: (model.kind == ModelKind::Image).then(|| LocalImage {
                family: family.map(|family| family.name),
                parts: family.map(|family| image_parts(family, models)).unwrap_or_default(),
                edits: family.is_some_and(|family| family.edits.is_some()),
                eyes: family.and_then(|family| eyes_part(family, models)),
                engine_missing,
            }),
            used_by,
            model: model.clone(),
        }
    };
    models.iter().map(installation).collect()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalModels {
    djinio: Vec<Installation>,
    ollama: Vec<OllamaModel>,
    ollama_reachable: bool,
}

#[tauri::command]
pub async fn local_models(state: State<'_, AppState>) -> CmdResult<LocalModels> {
    let djinio = installations(&state.library.list()?, state.sd.installed().is_none());
    let (ollama, ollama_reachable) = match ollama_models(&state).await {
        Some(models) => (models, true),
        None => (Vec::new(), false),
    };
    Ok(LocalModels { djinio, ollama, ollama_reachable })
}

#[tauri::command]
pub async fn model_delete(state: State<'_, AppState>, target: Target, id: String) -> CmdResult<()> {
    match target {
        Target::Djinio => {
            storage::refuse_while_moving(&state)?;
            if state.tasks.list().iter().any(|t| t.subject.starts_with("model:djinio:") && is_running(t)) {
                return Err(anyhow!(pick(
                    "Wait for the current downloads to finish before deleting a model.",
                    "Attendez la fin des téléchargements en cours avant de supprimer un modèle.",
                    "Espera a que terminen las descargas en curso antes de eliminar un modelo.",
                ))
                .into());
            }
            let served = state.loaded().as_ref().is_some_and(|loaded| loaded.files_of.contains(&id));
            if served {
                unload(&state).await;
            }
            if state.library.get(&id)?.is_some_and(|model| model.kind == ModelKind::Voice) {
                voice::stop(&state).await;
            }
            state.library.delete(&id)?;
            trial::forget(&state.data_dir, |trial| trial.model_id.as_deref() == Some(id.as_str()));
        }
        Target::Ollama => {
            ollama::delete(&state.http, &ollama::default_url(), &id).await?;
            trial::forget(&state.data_dir, |trial| trial.model.endpoint_id == "ollama" && trial.model.model == id);
        }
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
    Ok(state.loaded().as_ref().map(|loaded| loaded.info.clone()))
}

#[tauri::command]
pub async fn server_load(
    state: State<'_, AppState>,
    model_id: String,
    device: Device,
    context: u32,
) -> CmdResult<ServerInfo> {
    trial::refuse_while_testing(&state)?;
    Ok(load(&state, model_id, device, context).await?)
}

/// Loads a model to test it; one already loaded with these settings stays as it is.
pub async fn load_for_test(
    state: &AppState,
    model_id: &str,
    device: Device,
    context: u32,
) -> anyhow::Result<ServerInfo> {
    let alive = state.server.lock().await.as_mut().is_some_and(Server::is_alive);
    let same = |info: &ServerInfo| info.model_id == model_id && info.device == device && info.context == context;
    let served = state.loaded().as_ref().map(|loaded| loaded.info.clone()).filter(|info| alive && same(info));
    match served {
        Some(info) => Ok(info),
        None => load(state, model_id.to_owned(), device, context).await,
    }
}

/// The name of an installed model that writes, or why it can't be tested.
pub fn library_name(state: &AppState, model_id: &str) -> anyhow::Result<String> {
    let model = state.library.get(model_id)?.ok_or_else(|| not_found(model_id))?;
    if model.kind != ModelKind::Text {
        bail!(pick(
            "Only the models that write can be tested.",
            "Seuls les modèles qui écrivent peuvent être testés.",
            "Solo se pueden probar los modelos que escriben.",
        ));
    }
    Ok(short_name(&model.repo).to_owned())
}

async fn load(state: &AppState, model_id: String, device: Device, context: u32) -> anyhow::Result<ServerInfo> {
    storage::refuse_while_moving(state)?;
    let model = state.library.get(&model_id)?.ok_or_else(|| not_found(&model_id))?;
    let family = model.family();
    runnable(model.kind, family)?;
    match family {
        Some(family) => load_images(state, model, family, device).await,
        None => load_text(state, model, device, context).await,
    }
}

fn not_found(model_id: &str) -> anyhow::Error {
    anyhow!(tr!("Model not found: {model_id}", "Modèle introuvable : {model_id}", "Modelo no encontrado: {model_id}"))
}

/// Stops the model at work, so that the next one finds its memory free.
async fn make_room(state: &AppState, server: &mut Option<Server>) {
    voice::make_room(state).await;
    let Some(old) = server.take() else { return };
    *state.loaded() = None;
    if let Err(error) = old.stop().await {
        eprintln!("djinio: the built-in server did not stop cleanly: {error:#}");
    }
    tokio::time::sleep(RELEASE).await;
}

fn no_gpu() -> anyhow::Error {
    anyhow!(pick(
        "No usable GPU was found: choose Auto or CPU.",
        "Aucun GPU utilisable n'a été détecté : choisissez Auto ou CPU.",
        "No se detectó ninguna GPU utilizable: elige Auto o CPU.",
    ))
}

pub fn logs_folder(state: &AppState) -> anyhow::Result<std::path::PathBuf> {
    let logs = state.data_dir.join("logs");
    std::fs::create_dir_all(&logs).with_context(|| {
        pick(
            "Could not create the logs folder",
            "Impossible de créer le dossier des journaux",
            "No se pudo crear la carpeta de registros",
        )
    })?;
    Ok(logs)
}

fn alias(model: &LocalModel) -> String {
    format!("{}:{}", short_name(&model.repo), model.quant)
}

/// Loads a model that makes pictures, with the two pieces that go with it.
async fn load_images(
    state: &AppState,
    model: LocalModel,
    family: &'static Family,
    device: Device,
) -> anyhow::Result<ServerInfo> {
    let build = state.sd.installed().ok_or_else(|| {
        anyhow!(pick(
            "The engine that makes the pictures isn't installed: download what is missing first (Runtimes page).",
            "Le moteur qui crée les images n'est pas installé : téléchargez d'abord ce qui manque (page Moteurs).",
            "El motor que crea las imágenes no está instalado: descarga primero lo que falta (página Motores).",
        ))
    })?;
    let installed = state.library.list()?;
    let piece = |part: &djinio_hub::Part| {
        let name = part.name;
        find_part(&installed, part).ok_or_else(|| {
            anyhow!(tr!(
                "This model needs {name}, which isn't there: download what is missing first (Runtimes page).",
                "Ce modèle a besoin de {name}, qui n'est pas là : téléchargez d'abord ce qui manque (page Moteurs).",
                "Este modelo necesita {name}, que no está: descarga primero lo que falta (página Motores).",
            ))
        })
    };
    let (encoder, decoder) = (piece(family.encoder)?, piece(family.decoder)?);

    let mut server = state.server.lock().await;
    make_room(state, &mut server).await;
    let hardware = state.hardware(true).await?;
    let fit = estimate_picture(&hardware, model.size, family, device);
    let device = match fit.verdict {
        Verdict::NoGpu => return Err(no_gpu()),
        Verdict::TooBig => {
            let needed = gib(fit.needed);
            bail!(tr!(
                "Not enough memory: this model needs about {needed}. Try a lighter version of it.",
                "Mémoire insuffisante : ce modèle demande environ {needed}. Essayez une version plus légère.",
                "Memoria insuficiente: este modelo necesita unos {needed}. Prueba una versión más ligera.",
            ))
        }
        Verdict::Cpu => Device::Cpu,
        Verdict::Gpu | Verdict::Hybrid => device,
    };
    let mut setup = PictureSetup {
        model: model.path.clone(),
        encoder: encoder.path.clone(),
        eyes: find_eyes(&installed, family).map(|file| file.path.clone()),
        decoder: decoder.path.clone(),
        family,
        device,
    };
    let log = logs_folder(state)?.join("sd-server.log");
    let with_eyes = setup.eyes.is_some();
    let started = match PictureServer::start(&build, setup.clone(), &log).await {
        // A model that only makes pictures is better than none.
        Err(error @ djinio_llama::Error::ServerExited { .. }) if with_eyes => {
            eprintln!("djinio: not loaded with what it changes pictures with: {error}");
            tokio::time::sleep(RELEASE).await;
            setup.eyes = None;
            PictureServer::start(&build, setup, &log).await?
        }
        result => result?,
    };
    let painter = started.painter();

    let alias = alias(&model);
    let files_of = vec![model.id.clone(), encoder.id.clone(), decoder.id.clone()];
    let port = started.port();
    let info = ServerInfo {
        model_id: model.id,
        alias,
        kind: ModelKind::Image,
        device,
        context: 0,
        gpu_layers: 0,
        port,
        sees: painter.edits(),
    };
    let endpoint = Endpoint::new(
        IMAGES_ENDPOINT,
        RuntimeKind::StableDiffusionCpp,
        "Djinio (stable-diffusion.cpp)",
        format!("http://127.0.0.1:{port}"),
    );
    let sight_failed = with_eyes && !info.sees;
    *state.loaded() = Some(Loaded { info: info.clone(), endpoint, painter: Some(painter), files_of, sight_failed });
    *server = Some(Server::Pictures(started));
    Ok(info)
}

async fn load_text(state: &AppState, model: LocalModel, device: Device, context: u32) -> anyhow::Result<ServerInfo> {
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
    let context = match model.meta.as_ref().and_then(|m| m.context_length) {
        Some(max) if max > 0 => context.min(u32::try_from(max).unwrap_or(u32::MAX)),
        _ => context,
    };

    let mut server = state.server.lock().await;
    make_room(state, &mut server).await;

    // Free memory is measured now, not when the app started.
    let hardware = state.hardware(true).await?;
    let input = FitInput {
        weights: model.size,
        meta: model.meta.as_ref(),
        params: model.params,
        context: u64::from(context),
        device,
    };
    let fit = estimate(&hardware, &input);
    let gpu_layers = match (device, fit.verdict) {
        (Device::Cpu, _) | (_, Verdict::Cpu) => Some(0),
        (_, Verdict::NoGpu) => return Err(no_gpu()),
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

    let alias = alias(&model);
    let mut options = ServerOptions {
        model_path: model.path.clone(),
        alias: alias.clone(),
        context,
        device,
        gpu_layers,
        threads: None,
        eyes: None,
    };
    let log = logs_folder(state)?.join("llama-server.log");
    // The model comes first on the GPU: what it looks at pictures with goes there only when
    // everything fits. A model that can't see is better than none.
    let mut eyes = Vec::new();
    if let Some(projector) = &model.projector {
        let both = FitInput { weights: model.size + projector.size + SIGHT_MEMORY, ..input };
        if fit.verdict == Verdict::Gpu && estimate(&hardware, &both).verdict == Verdict::Gpu {
            eyes.push(Some(Eyes { path: projector.path.clone(), on_gpu: true }));
        }
        eyes.push(Some(Eyes { path: projector.path.clone(), on_gpu: false }));
    }
    eyes.push(None);
    let mut eyes = eyes.into_iter();
    let started = loop {
        options.eyes = eyes.next().flatten();
        match LlamaServer::start(&build, options.clone(), &log).await {
            Err(error @ djinio_llama::Error::ServerExited { .. }) if options.eyes.is_some() => {
                eprintln!("djinio: not loaded with what it reads pictures with: {error}");
                tokio::time::sleep(RELEASE).await;
            }
            result => break result?,
        }
    };
    let sees = started.sees();

    let files_of = vec![model.id.clone()];
    let info = ServerInfo {
        model_id: model.id,
        alias,
        kind: ModelKind::Text,
        device,
        context,
        gpu_layers: all_layers.map_or(started.gpu_layers(), |n| started.gpu_layers().min(n)),
        port: started.port(),
        sees,
    };
    let endpoint = Endpoint::new(DJINIO_ENDPOINT, RuntimeKind::LlamaCpp, "Djinio (llama.cpp)", started.base_url());
    let sight_failed = model.projector.is_some() && !sees;
    *state.loaded() = Some(Loaded { info: info.clone(), endpoint, painter: None, files_of, sight_failed });
    *server = Some(Server::Text(started));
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
    stop(state, |_| true).await;
}

/// The same when it is this engine that runs: the other one can go on.
async fn unload_from(state: &AppState, id: RuntimeId) {
    if id == RuntimeId::WhisperCpp {
        return voice::stop(state).await;
    }
    stop(state, |server| server.engine() == id).await;
}

async fn stop(state: &AppState, concerned: impl Fn(&Server) -> bool) {
    let mut server = state.server.lock().await;
    let Some(running) = server.take_if(|server| concerned(server)) else { return };
    *state.loaded() = None;
    if let Err(error) = running.stop().await {
        eprintln!("djinio: the built-in server did not stop cleanly: {error:#}");
    }
}

/// The built-in endpoint, when a model that writes is loaded.
pub fn djinio_endpoint(state: &AppState) -> Option<Endpoint> {
    let loaded = state.loaded();
    loaded.as_ref().filter(|loaded| loaded.info.kind == ModelKind::Text).map(|loaded| loaded.endpoint.clone())
}

/// The built-in server while it holds an image model, as the model picker lists it. It has
/// no list of models to ask for.
pub fn images_endpoint(state: &AppState) -> Option<EndpointStatus> {
    let loaded = state.loaded();
    loaded.as_ref().filter(|loaded| loaded.painter.is_some()).map(|loaded| EndpointStatus {
        endpoint: loaded.endpoint.clone(),
        online: true,
        models: vec![loaded.info.alias.clone()],
        error: None,
    })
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
    let (user, error) = match djinio_hub::whoami(&state.http, &token).await {
        Ok(user) => (Some(user.name), None),
        Err(error @ djinio_hub::Error::InvalidToken) => (None, Some(error.to_string())),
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
    let user = djinio_hub::whoami(&state.http, &token).await?;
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
        RuntimeId::StableDiffusionCpp => SD,
        RuntimeId::WhisperCpp => "whisper.cpp",
        RuntimeId::Ollama => "Ollama",
        RuntimeId::LmStudio => "LM Studio",
        RuntimeId::Vllm => "vLLM",
    }
}

/// Same ids as the IPC (`RuntimeId`'s serde names).
fn runtime_subject(id: RuntimeId) -> String {
    let id = match id {
        RuntimeId::LlamaCpp => "llama-cpp",
        RuntimeId::StableDiffusionCpp => "stable-diffusion-cpp",
        RuntimeId::WhisperCpp => "whisper-cpp",
        RuntimeId::Ollama => "ollama",
        RuntimeId::LmStudio => "lm-studio",
        RuntimeId::Vllm => "vllm",
    };
    format!("runtime:{id}")
}

/// Refuses to remove or update a runtime while another task works on it.
pub fn ensure_idle(state: &AppState, id: RuntimeId) -> anyhow::Result<()> {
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
pub fn of(name: &str) -> String {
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
    use djinio_i18n::{Lang, with_lang};

    use super::*;

    #[test]
    fn subjects_use_the_ipc_ids() {
        assert_eq!(runtime_subject(RuntimeId::LmStudio), "runtime:lm-studio");
        assert_eq!(runtime_subject(RuntimeId::LlamaCpp), "runtime:llama-cpp");
    }

    #[test]
    fn an_image_model_tells_its_pieces_and_they_tell_who_uses_them() {
        let model = |repo: &str, quant: &str, file: &str, kind| LocalModel {
            id: djinio_llama::Library::id_for(repo, quant),
            repo: repo.into(),
            quant: quant.into(),
            size: 5,
            path: file.into(),
            files: vec![file.into()],
            meta: None,
            kind,
            params: None,
            base_model: None,
            projector: None,
            installed_at: 1,
        };
        let turbo = model("someone/Z-Image-Turbo-GGUF", "Q4_0", "z_image_turbo-Q4_0.gguf", ModelKind::Image);
        let family = turbo.family().unwrap();
        let encoder = model(family.encoder.repo, "Q8_0", "encoder-Q8_0.gguf", ModelKind::Text);
        let unknown = model("someone/Tomorrow", "Q4_0", "tomorrow.gguf", ModelKind::Image);

        let all = installations(&[turbo, encoder.clone(), unknown], true);
        let image = all[0].image.as_ref().unwrap();
        assert_eq!((image.family, image.engine_missing), (Some("Z-Image Turbo"), true));
        assert_eq!(
            image.parts.iter().map(|p| (p.role, p.installed, p.size)).collect::<Vec<_>>(),
            [("encoder", true, 5), ("decoder", false, family.decoder.size)]
        );
        assert_eq!(image.parts[0].id, encoder.id, "the version that is there");
        assert_eq!(all[1].used_by, ["Z-Image-Turbo-GGUF"]);
        assert!(all[1].image.is_none() && all[0].used_by.is_empty());
        assert!(all[2].image.as_ref().is_some_and(|image| image.family.is_none() && image.parts.is_empty()));
        assert!(!image.edits && image.eyes.is_none(), "it only makes pictures");

        // What it changes pictures with goes with its text encoder.
        let qwen = model("someone/Qwen-Image-2.1-GGUF", "Q4_0", "qwen.gguf", ModelKind::Image);
        let family = qwen.family().unwrap();
        let mut encoder = model(family.encoder.repo, "Q4_K_M", "encoder.gguf", ModelKind::Text);
        let eyes = |encoder: &LocalModel| {
            let all = installations(&[qwen.clone(), encoder.clone()], false);
            let image = all.into_iter().next().unwrap().image.unwrap();
            assert!(image.edits && image.parts.len() == 2);
            image.eyes.map(|eyes| (eyes.id, eyes.size, eyes.installed)).unwrap()
        };
        assert_eq!(eyes(&encoder), (encoder.id.clone(), 1_159_029_824, false));
        encoder.projector = Some(djinio_llama::Projector { path: "mmproj-Q8_0.gguf".into(), size: 7 });
        assert_eq!(eyes(&encoder), (encoder.id.clone(), 7, true), "another version of it does too");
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
    fn cards_show_the_variant_the_model_page_recommends() {
        use djinio_hub::{RemoteFile, Variant};
        let variant = |quant: &str, size: u64| Variant {
            quant: quant.into(),
            files: vec![RemoteFile { path: format!("m-{quant}.gguf"), size, sha256: None }],
            size,
        };
        let fit = |verdict| Fit {
            verdict,
            needed: 0,
            weights: 0,
            kv_cache: 0,
            gpu_share: 0.0,
            gpu_layers: None,
            usable_gpu: 0,
            usable_ram: 0,
        };
        let variants = [variant("Q3_K_M", 3), variant("Q4_K_M", 4), variant("Q8_0", 8), variant("F16", 16)];
        let all = |v| vec![fit(v); 4];
        let gpu = vec![fit(Verdict::Gpu), fit(Verdict::Gpu), fit(Verdict::Gpu), fit(Verdict::Gpu)];
        assert_eq!(recommended_variant(&variants, &gpu), Some(2), "the largest below full precision");
        assert_eq!(recommended_variant(&variants, &all(Verdict::Cpu)), Some(1), "a usual 4-bit one");
        assert_eq!(recommended_variant(&variants, &all(Verdict::TooBig)), Some(0), "the smallest, too big");
        assert_eq!(recommended_variant(&[], &[]), None);
    }

    #[test]
    fn catalog_entries_fill_in_their_names_from_the_id() {
        let entry: CatalogModel =
            serde_json::from_str(r#"{ "id": "org/Tiny-GGUF", "summary": { "id": "something-else" } }"#).unwrap();
        let detail = catalog_detail(&entry);
        assert_eq!((detail.summary.id.as_str(), detail.summary.author.as_str(), detail.summary.name.as_str()), ("org/Tiny-GGUF", "org", "Tiny-GGUF"));
    }

    #[test]
    fn french_elides_before_vowels() {
        assert_eq!(of("Ollama"), "d'Ollama");
        assert_eq!(of("LM Studio"), "de LM Studio");
    }
}
