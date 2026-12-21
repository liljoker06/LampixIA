//! Commands the UI calls through `invoke`.

use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};

use anyhow::{Context, anyhow};
use lampix_core::{
    Message, Mode, ModelRef, Project, PromptContext, Thread, ThreadStatus, ThreadSummary, local_now,
    system_prompt,
};
use lampix_git::RepoInfo;
use lampix_i18n::{pick, tr};
use lampix_inference::{Endpoint, EndpointStatus};
use serde::Serialize;
use tauri::{AppHandle, Manager, State};
use tokio::sync::Notify;

use crate::{
    error::CmdResult,
    events::{self, ThreadEvent},
    knowledge::KnowledgeState,
    models,
    modes::{Asked, Effort},
    runner,
    state::AppState,
    tools::Toolsets,
    worktrees,
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    projects: Vec<Project>,
    threads: Vec<ThreadSummary>,
    last_model: Option<ModelRef>,
}

#[tauri::command]
pub fn snapshot(state: State<'_, AppState>) -> Snapshot {
    let store = state.store();
    let data = store.data();
    let mut threads: Vec<_> = data.threads.iter().map(Thread::summary).collect();
    threads.sort_by_key(|t| std::cmp::Reverse(t.updated_at));
    Snapshot { projects: data.projects.clone(), threads, last_model: data.last_model.clone() }
}

#[tauri::command]
pub fn add_project(state: State<'_, AppState>, path: PathBuf) -> CmdResult<Project> {
    Ok(state.store().add_project(path)?)
}

#[tauri::command]
pub fn remove_project(state: State<'_, AppState>, project_id: String) -> CmdResult<()> {
    Ok(state.store().remove_project(&project_id)?)
}

#[tauri::command]
pub fn create_thread(
    state: State<'_, AppState>,
    project_id: Option<String>,
    model: Option<ModelRef>,
) -> CmdResult<Thread> {
    Ok(state.store().create_thread(project_id, model)?)
}

#[tauri::command]
pub fn get_thread(state: State<'_, AppState>, thread_id: String) -> CmdResult<Thread> {
    Ok(state.store().thread(&thread_id)?.clone())
}

/// `remove_worktree`: when the thread has a worktree, whether it goes with the thread
/// (the UI asks; absent or `false` keeps it, folder and branch).
#[tauri::command]
pub async fn delete_thread(
    state: State<'_, AppState>,
    thread_id: String,
    remove_worktree: Option<bool>,
) -> CmdResult<()> {
    let cancel = state.runs().remove(&thread_id);
    if let Some(cancel) = cancel {
        cancel.notify_one();
    }
    if remove_worktree.unwrap_or(false) {
        worktrees::remove_with_thread(&state, &thread_id).await?;
    }
    Ok(state.store().delete_thread(&thread_id)?)
}

#[tauri::command]
pub async fn discover_models(state: State<'_, AppState>) -> CmdResult<Vec<EndpointStatus>> {
    let mut endpoints = known_endpoints();
    endpoints.extend(models::lampix_endpoint(&state));
    Ok(lampix_inference::discover(&state.http, &endpoints).await)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendResult {
    user_message: Message,
    assistant_message: Message,
    thread: ThreadSummary,
}

/// What goes with the messages of a thread: the tools the model gets, and its instructions.
pub struct Setup {
    pub tools: Toolsets,
    pub system: String,
    /// The instructions without the tools, for a model that turns out not to support them.
    offline_system: String,
    files_root: Option<PathBuf>,
    /// The user asked for tools, but this model's server already refused them in this session.
    refused: bool,
}

/// `asked`: what the user turned on. Rebuilt for every message: the date stays
/// right even in a thread that spans days.
pub fn setup(
    app: &AppHandle,
    state: &AppState,
    thread_id: &str,
    endpoint: &Endpoint,
    model: &str,
    asked: Asked,
) -> anyhow::Result<Setup> {
    let files_root = files_root(state, thread_id)?;
    // The date of the software versions table, offered whenever it is installed and allowed.
    let versions = app.state::<KnowledgeState>().for_models(&state.data_dir);
    let wanted = Toolsets {
        web: asked.web,
        files: asked.files && files_root.is_some(),
        read_only: asked.mode == Mode::Plan,
        versions: versions.is_some(),
    };
    let tools = if state.can_use_tools(&endpoint.id, model) { wanted } else { Toolsets::default() };

    let (project, worktree) = {
        let store = state.store();
        let thread = store.thread(thread_id)?;
        (thread.project_id.as_deref().and_then(|id| store.project(id)).cloned(), thread.worktree.clone())
    };
    let context = |web, files, versions| PromptContext {
        now: local_now(),
        os: std::env::consts::OS,
        project: project.as_ref(),
        web,
        files,
        mode: asked.mode,
        worktree: worktree.as_ref(),
        versions,
    };
    Ok(Setup {
        tools,
        system: system_prompt(&context(tools.web, tools.files, versions.as_deref().filter(|_| tools.versions))),
        offline_system: system_prompt(&context(false, false, None)),
        files_root: files_root.filter(|_| tools.files),
        // The versions table isn't asked for: without tools, the model just doesn't get it.
        refused: wanted.chosen() && !tools.chosen(),
    })
}

/// Adds the user's message and starts the answer in the background; the text
/// then arrives through `lampix:thread` events. Not on the main thread: it looks at
/// the project's folder, which can be on a slow or unplugged drive.
#[tauri::command(async)]
#[allow(clippy::too_many_arguments)] // a Tauri command takes its arguments one by one
pub fn send_message(
    app: AppHandle,
    state: State<'_, AppState>,
    thread_id: String,
    content: String,
    model: ModelRef,
    // Optional so an older UI that does not send it keeps working (no web then).
    web: Option<bool>,
    // The same for the project's files (the Files toggle).
    files: Option<bool>,
    // What the model may do to them, and when it asks first (without it: always).
    mode: Option<Mode>,
    // How hard a reasoning model thinks first (without it: it answers straight away).
    effort: Option<Effort>,
    // Whether the app may compact the conversation when it fills the context.
    auto_compact: Option<bool>,
) -> CmdResult<SendResult> {
    let content = content.trim().to_owned();
    if content.is_empty() {
        return Err(anyhow!(pick("The message is empty.", "Le message est vide.", "El mensaje está vacío.")).into());
    }
    let endpoint = find_endpoint(&state, &model.endpoint_id)?;
    // Until the answer is registered as running, no worktree action may start in this thread.
    let _claim = worktrees::claim_for_answer(&thread_id)?;
    let mode = mode.unwrap_or_default();
    let asked = Asked { web: web.unwrap_or(false), files: files.unwrap_or(false), mode };
    let setup = setup(&app, &state, &thread_id, &endpoint, &model.model, asked)?;

    let mut runs = state.runs();
    if runs.contains_key(&thread_id) {
        return Err(anyhow!(runner::already_running()).into());
    }

    let (user_message, assistant_message, summary, history) = {
        let mut store = state.store();
        let thread = store.thread_mut(&thread_id)?;
        thread.title_from(&content);
        let user_message = Message::user(content);
        thread.messages.push(user_message.clone());
        let history = runner::chat_history(setup.system, thread);
        let mut assistant_message = Message::assistant(model.clone());
        assistant_message.plan = setup.tools.files && setup.tools.read_only;
        thread.messages.push(assistant_message.clone());
        thread.model = Some(model.clone());
        thread.status = ThreadStatus::Working;
        thread.touch();
        let summary = thread.summary();

        store.set_last_model(model.clone());
        store.save()?;
        (user_message, assistant_message, summary, history)
    };

    let cancel = Arc::new(Notify::new());
    runs.insert(thread_id.clone(), cancel.clone());
    drop(runs);

    let run = runner::Run {
        thread_id,
        message_id: assistant_message.id.clone(),
        endpoint,
        model: model.model,
        history,
        tools: setup.tools,
        offline_system: setup.offline_system,
        files_root: setup.files_root,
        mode,
        effort: effort.unwrap_or_default(),
        auto_compact: auto_compact.unwrap_or(true),
    };
    runner::spawn(app.clone(), run, cancel, setup.refused.then(runner::no_tools_notice));
    events::emit(&app, ThreadEvent::Updated { thread: summary.clone() });
    Ok(SendResult { user_message, assistant_message, thread: summary })
}

/// The folder the file tools work in for this thread: its project's folder, while it exists.
fn files_root(state: &AppState, thread_id: &str) -> anyhow::Result<Option<PathBuf>> {
    let path = {
        let store = state.store();
        let thread = store.thread(thread_id)?;
        // A thread with its own worktree works there, never in the user's checkout.
        thread.worktree.as_ref().map(lampix_core::Worktree::project_dir).or_else(|| {
            thread.project_id.as_deref().and_then(|id| store.project(id)).map(|project| project.path.clone())
        })
    };
    // Looked at outside the lock: a slow or unplugged drive must not hold up the app.
    // A worktree whose folder vanished turns the tools off rather than falling back.
    Ok(path.filter(|path| path.is_dir()))
}

#[tauri::command]
pub fn stop_thread(state: State<'_, AppState>, thread_id: String) {
    if let Some(cancel) = state.runs().get(&thread_id) {
        cancel.notify_one();
    }
}

#[tauri::command]
pub async fn repo_info(state: State<'_, AppState>, project_id: String) -> CmdResult<RepoInfo> {
    let path = project_path(&state, &project_id)?;
    Ok(tauri::async_runtime::spawn_blocking(move || lampix_git::repo_info(&path)).await??)
}

#[tauri::command]
pub fn open_in_editor(state: State<'_, AppState>, project_id: String) -> CmdResult<()> {
    let path = project_path(&state, &project_id)?;
    Ok(open_path_in_editor(&path)?)
}

/// Opens a folder in VS Code (a project's, or a thread's worktree).
pub fn open_path_in_editor(path: &Path) -> anyhow::Result<()> {
    // On Windows the VS Code launcher is `code.cmd`; Rust runs it through cmd.exe
    // with safe argument quoting.
    let mut command = Command::new(if cfg!(windows) { "code.cmd" } else { "code" });
    command.arg(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command.spawn().with_context(|| {
        pick(
            "Could not start VS Code: the `code` command is not in the PATH",
            "Impossible de lancer VS Code : la commande `code` est introuvable dans le PATH",
            "No se pudo iniciar VS Code: el comando `code` no está en el PATH",
        )
    })?;
    Ok(())
}

fn project_path(state: &AppState, project_id: &str) -> anyhow::Result<PathBuf> {
    let store = state.store();
    let project = store
        .project(project_id)
        .ok_or_else(|| anyhow!(pick("Project not found", "Projet introuvable", "Proyecto no encontrado")))?;
    Ok(project.path.clone())
}

pub fn find_endpoint(state: &AppState, id: &str) -> anyhow::Result<Endpoint> {
    if id == models::LAMPIX_ENDPOINT {
        return models::lampix_endpoint(state).ok_or_else(|| {
            anyhow!(pick(
                "No model is loaded in the built-in runtime: load one from the Runtimes page.",
                "Aucun modèle n'est chargé dans le moteur intégré : chargez-en un depuis la page Moteurs.",
                "No hay ningún modelo cargado en el motor integrado: carga uno desde la página Motores.",
            ))
        });
    }
    known_endpoints()
        .into_iter()
        .find(|e| e.id == id)
        .ok_or_else(|| {
            anyhow!(tr!("Unknown model server: {id}", "Serveur de modèles inconnu : {id}", "Servidor de modelos desconocido: {id}"))
        })
}

/// The usual local servers, Ollama where `OLLAMA_HOST` says it is.
fn known_endpoints() -> Vec<Endpoint> {
    let mut endpoints = lampix_inference::default_endpoints();
    if let Some(ollama) = endpoints.iter_mut().find(|e| e.id == "ollama") {
        ollama.base_url = format!("{}/v1", lampix_runtime::ollama::default_url().trim_end_matches('/'));
    }
    endpoints
}
