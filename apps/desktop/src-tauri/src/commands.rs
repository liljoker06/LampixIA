//! Commands the UI calls through `invoke`.

use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, anyhow};
use djinio_core::{
    AllowedCommand, Attachment, Document, EndedCommand, Message, Mode, ModelRef, PictureOptions, Project, PromptContext, Role, Thread,
    ThreadStatus, ThreadSummary, local_now, system_prompt,
};
use djinio_git::RepoInfo;
use djinio_i18n::{pick, tr};
use djinio_inference::{Endpoint, EndpointStatus};
use serde::Serialize;
use tauri::{AppHandle, Manager, State};
use tokio::sync::{Notify, oneshot};

use crate::{
    agents::Report,
    background::{self, Overview},
    documents,
    error::CmdResult,
    events::{self, ThreadEvent},
    knowledge::KnowledgeState,
    models,
    modes::{Asked, Effort},
    pictures, runner,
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

/// A command the user had allowed in a project asks again from now on.
#[tauri::command]
pub fn forget_command(state: State<'_, AppState>, project_id: String, command: AllowedCommand) -> CmdResult<()> {
    Ok(state.store().forget_command(&project_id, &command)?)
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

/// Puts threads away, or back; returns those that changed.
#[tauri::command]
pub fn archive_threads(state: State<'_, AppState>, thread_ids: Vec<String>, archived: bool) -> CmdResult<Vec<String>> {
    Ok(state.store().archive_threads(&thread_ids, archived)?)
}

/// `remove_worktree`: when the thread has a worktree, whether it goes with the thread
/// (the UI asks; absent or `false` keeps it, folder and branch).
#[tauri::command]
pub async fn delete_thread(
    app: AppHandle,
    state: State<'_, AppState>,
    thread_id: String,
    remove_worktree: Option<bool>,
) -> CmdResult<()> {
    // Its sub-agents go with it.
    let family = state.store().family(&thread_id);
    let stopped = {
        let mut runs = state.runs();
        let stopped: Vec<_> = family.iter().filter_map(|id| runs.remove(id)).collect();
        stopped.iter().for_each(|cancel| cancel.notify_one());
        !stopped.is_empty()
    };
    // Its commands too: they would hold on to the worktree's folder.
    state.background.close(&background::teller(&app), &thread_id).await;
    if remove_worktree.unwrap_or(false) {
        if stopped {
            // A command that was running there must let go of the folder.
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        worktrees::remove_with_thread(&state, &thread_id).await?;
    }
    state.store().delete_thread(&thread_id)?;
    pictures::forget(&state, &family);
    Ok(())
}

#[tauri::command]
pub async fn discover_models(state: State<'_, AppState>) -> CmdResult<Vec<EndpointStatus>> {
    let mut endpoints = known_endpoints();
    endpoints.extend(models::djinio_endpoint(&state));
    let mut found = djinio_inference::discover(&state.http, &endpoints).await;
    found.extend(models::images_endpoint(&state));
    Ok(found)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendResult {
    pub user_message: Message,
    pub assistant_message: Message,
    pub thread: ThreadSummary,
}

/// What goes with the messages of a thread: the tools the model gets, and its instructions.
pub struct Setup {
    pub tools: Toolsets,
    pub system: String,
    /// The instructions without the tools, for a model that turns out not to support them.
    offline_system: String,
    files_root: Option<PathBuf>,
    /// The commands in the background whose end the instructions tell.
    over: Vec<String>,
    /// The user asked for tools, but this model's server already refused them in this session.
    refused: bool,
    /// This model can use tools, as far as we know.
    takes_tools: bool,
}

impl Setup {
    /// The tools, with the one that reads on in the documents the model doesn't have in full.
    pub fn with_documents(&self, told: &documents::Told) -> Toolsets {
        Toolsets { documents: told.partial && self.takes_tools, ..self.tools }
    }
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
    let (project, worktree, sub_agent, root) = {
        let store = state.store();
        let thread = store.thread(thread_id)?;
        let project = thread.project_id.as_deref().and_then(|id| store.project(id)).cloned();
        // A sub-agent works where the thread it works for does.
        let root = store.root(thread_id)?;
        (project, root.worktree.clone(), thread.parent.is_some(), root.id.clone())
    };
    // The date of the software versions table, offered whenever it is installed and allowed.
    let versions = app.state::<KnowledgeState>().for_models(&state.data_dir);
    let files = asked.files && files_root.is_some();
    let wanted = Toolsets {
        web: asked.web,
        files,
        read_only: asked.mode == Mode::Plan,
        commands: files && asked.mode != Mode::Plan,
        // Without any tool, a sub-agent could do nothing more than the model itself.
        agents: asked.agents && !sub_agent && (asked.web || files),
        versions: versions.is_some(),
        documents: false,
    };
    let takes_tools = state.can_use_tools(&endpoint.id, model);
    let tools = if takes_tools { wanted } else { Toolsets::default() };

    let Overview { lines, over } =
        if tools.commands { state.background.overview(&root) } else { Overview::default() };
    let context = |tools: Toolsets| PromptContext {
        now: local_now(),
        os: std::env::consts::OS,
        project: project.as_ref(),
        web: tools.web,
        files: tools.files,
        mode: asked.mode,
        commands: tools.commands.then(djinio_shell::shell),
        background: &lines,
        agents: tools.agents,
        sub_agent,
        worktree: worktree.as_ref(),
        versions: versions.as_deref().filter(|_| tools.versions),
        language: pick("English", "French", "Spanish"),
    };
    Ok(Setup {
        tools,
        system: system_prompt(&context(tools)),
        offline_system: system_prompt(&context(Toolsets::default())),
        files_root: files_root.filter(|_| tools.files),
        over,
        // The versions table isn't asked for: without tools, the model just doesn't get it.
        refused: wanted.chosen() && !tools.chosen(),
        takes_tools,
    })
}

/// Adds the user's message and starts the answer in the background; the text
/// then arrives through `djinio:thread` events. Not on the main thread: it looks at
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
    // The same for the sub-agents.
    agents: Option<bool>,
    // What the model may do to the files, and when it asks first (without it: always).
    mode: Option<Mode>,
    // How hard a reasoning model thinks first (without it: it answers straight away).
    effort: Option<Effort>,
    // Whether the app may compact the conversation when it fills the context.
    auto_compact: Option<bool>,
    // What to ask of an image model.
    picture: Option<PictureOptions>,
    // The pictures the user joined.
    attachments: Option<Vec<pictures::Joined>>,
    // The PDFs they joined.
    documents: Option<Vec<documents::Joined>>,
) -> CmdResult<SendResult> {
    let content = content.trim().to_owned();
    let joined = attachments.unwrap_or_default();
    let papers = documents.unwrap_or_default();
    if content.is_empty() && joined.is_empty() && papers.is_empty() {
        return Err(anyhow!(pick("The message is empty.", "Le message est vide.", "El mensaje está vacío.")).into());
    }
    refuse_sub_agent(&state, &thread_id)?;
    let draws = model.endpoint_id == models::IMAGES_ENDPOINT;
    if draws && !papers.is_empty() {
        return Err(anyhow!(pick(
            "This model makes pictures: it can't read a document. Choose one that writes.",
            "Ce modèle crée des images : il ne peut pas lire un document. Choisissez-en un qui écrit.",
            "Este modelo crea imágenes: no puede leer un documento. Elige uno que escriba.",
        ))
        .into());
    }
    let attachments = pictures::join(&state.data_dir, &thread_id, joined)?;
    let (thread, kept) = (thread_id.clone(), attachments.clone());
    if draws {
        let launched = pictures::launch(&app, thread_id, content, attachments, picture);
        if launched.is_err() {
            pictures::leave(&state.data_dir, &thread, &kept);
        }
        return Ok(launched?);
    }
    let documents = documents::join(&state.data_dir, &thread_id, papers)
        .inspect_err(|_| pictures::leave(&state.data_dir, &thread, &kept))?;
    let papers = documents.clone();
    let asked = Asked {
        web: web.unwrap_or(false),
        files: files.unwrap_or(false),
        agents: agents.unwrap_or(false),
        mode: mode.unwrap_or_default(),
    };
    let launched = launch(
        &app,
        Launch {
            thread_id,
            content,
            attachments,
            documents,
            model,
            asked,
            effort: effort.unwrap_or_default(),
            auto_compact: auto_compact.unwrap_or(true),
            ended: Vec::new(),
            report: None,
        },
    );
    if launched.is_err() {
        pictures::leave(&state.data_dir, &thread, &kept);
        documents::leave(&state.data_dir, &thread, &papers);
    }
    Ok(launched?)
}

/// Answers in a row that the end of a command may start, without a word from the user: a model
/// that starts again what ends would never stop.
const MAX_REPORTS: usize = 8;

/// Tells the model which commands ended in the background since its last answer, and starts a new
/// one. `None`: nothing to tell, or nothing to say now (it is at work, or the user stopped it);
/// what ended then goes with their next message.
#[tauri::command(async)]
#[allow(clippy::too_many_arguments)] // a Tauri command takes its arguments one by one
pub fn background_report(
    app: AppHandle,
    state: State<'_, AppState>,
    thread_id: String,
    model: ModelRef,
    web: bool,
    agents: bool,
    mode: Mode,
    effort: Effort,
    auto_compact: bool,
) -> CmdResult<Option<SendResult>> {
    refuse_sub_agent(&state, &thread_id)?;
    let waits = {
        let store = state.store();
        let thread = store.thread(&thread_id)?;
        let reports = thread.messages.iter().rev().filter(|m| m.role == Role::User).take_while(|m| !m.ended.is_empty());
        thread.status == ThreadStatus::Done && reports.count() < MAX_REPORTS
    };
    if !waits {
        return Ok(None);
    }
    let Some((content, ended)) = state.background.report(&thread_id) else { return Ok(None) };
    let asked = Asked { web, files: true, agents, mode };
    let (attachments, documents) = (Vec::new(), Vec::new());
    let report =
        Launch { thread_id, content, attachments, documents, model, asked, effort, auto_compact, ended, report: None };
    Ok(Some(launch(&app, report)?))
}

/// The user talks to the thread a sub-agent works for, not to the sub-agent: its report has
/// gone, and nobody would read another one.
pub fn refuse_sub_agent(state: &AppState, thread_id: &str) -> anyhow::Result<()> {
    if state.store().thread(thread_id)?.parent.is_some() {
        return Err(anyhow!(pick(
            "This is a sub-agent's conversation: go on in the conversation it works for.",
            "C'est la conversation d'un sous-agent : continuez dans la conversation pour laquelle il travaille.",
            "Esta es la conversación de un subagente: continúa en la conversación para el que trabaja.",
        )));
    }
    Ok(())
}

/// A message to send in a thread, the user's or the task of a sub-agent.
pub struct Launch {
    pub thread_id: String,
    pub content: String,
    pub attachments: Vec<Attachment>,
    pub documents: Vec<Document>,
    pub model: ModelRef,
    pub asked: Asked,
    pub effort: Effort,
    pub auto_compact: bool,
    /// The message tells the end of these commands: the app wrote it.
    pub ended: Vec<EndedCommand>,
    /// Who waits for the end of a sub-agent.
    pub report: Option<oneshot::Sender<Report>>,
}

/// Adds the message to its thread and starts the answer in the background.
pub fn launch(app: &AppHandle, launch: Launch) -> anyhow::Result<SendResult> {
    let state = app.state::<AppState>();
    let Launch { thread_id, content, attachments, documents, model, asked, effort, auto_compact, ended, report } = launch;
    let endpoint = find_endpoint(&state, &model.endpoint_id)?;
    // Until the answer is registered as running, no worktree action may start in this thread.
    let _claim = worktrees::claim_for_answer(&thread_id)?;
    let setup = setup(app, &state, &thread_id, &endpoint, &model.model, asked)?;

    let mut runs = state.runs();
    if runs.contains_key(&thread_id) {
        return Err(anyhow!(runner::already_running()));
    }

    let (user_message, assistant_message, summary, asked_in, root) = {
        let mut store = state.store();
        let root = store.root(&thread_id)?.id.clone();
        let thread = store.thread_mut(&thread_id)?;
        let named = documents.first().map_or(pick("Picture", "Image", "Imagen"), |document| &document.name);
        thread.title_from(if content.is_empty() { named } else { &content });
        let user_message = Message { attachments, documents, ..Message::ended(content, ended) };
        thread.messages.push(user_message.clone());
        let asked_in = thread.clone();
        let mut assistant_message = Message::assistant(model.clone());
        assistant_message.plan = setup.tools.files && setup.tools.read_only;
        thread.messages.push(assistant_message.clone());
        thread.model = Some(model.clone());
        thread.status = ThreadStatus::Working;
        thread.touch();
        let summary = thread.summary();

        store.set_last_model(model.clone());
        store.save()?;
        (user_message, assistant_message, summary, asked_in, root)
    };

    if report.is_none() {
        state.approvals.start(&root, asked.mode);
        state.background.told(&background::teller(app), &setup.over);
    }
    let cancel = Arc::new(Notify::new());
    runs.insert(thread_id.clone(), cancel.clone());
    drop(runs);

    // The lock is free by now: this reads the pictures.
    let look = |picture: &Attachment| pictures::shown(&state.data_dir, &thread_id, picture);
    let window = state.context_of(&endpoint.id).or(state.known_context(&endpoint.id, &model.model).window);
    let told = documents::tell(&state.data_dir, &asked_in, window);
    let tools = setup.with_documents(&told);
    let history = runner::chat_history(setup.system, &asked_in, &told, look);
    let run = runner::Run {
        thread_id,
        message_id: assistant_message.id.clone(),
        endpoint,
        model: model.model,
        history,
        tools,
        documents: documents::of(&state.data_dir, &asked_in),
        offline_system: setup.offline_system,
        files_root: setup.files_root,
        mode: asked.mode,
        root,
        effort,
        auto_compact,
        report,
    };
    let notices = [setup.refused.then(runner::no_tools_notice), told.notice()];
    let notice = notices.into_iter().flatten().collect::<Vec<_>>().join(" ");
    runner::spawn(app.clone(), run, cancel, (!notice.is_empty()).then_some(notice));
    events::emit(app, ThreadEvent::Updated { thread: summary.clone() });
    Ok(SendResult { user_message, assistant_message, thread: summary })
}

/// The folder the file tools work in for this thread: its project's folder, while it exists.
pub fn files_root(state: &AppState, thread_id: &str) -> anyhow::Result<Option<PathBuf>> {
    let path = {
        let store = state.store();
        let thread = store.root(thread_id)?;
        // A thread with its own worktree works there, never in the user's checkout; and so do
        // the sub-agents of that thread.
        thread.worktree.as_ref().map(djinio_core::Worktree::project_dir).or_else(|| {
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
    Ok(tauri::async_runtime::spawn_blocking(move || djinio_git::repo_info(&path)).await??)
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
    if id == models::DJINIO_ENDPOINT {
        return models::djinio_endpoint(state).ok_or_else(|| {
            anyhow!(pick(
                "No model is loaded in the built-in runtime: load one from the Runtimes page.",
                "Aucun modèle n'est chargé dans le moteur intégré : chargez-en un depuis la page Moteurs.",
                "No hay ningún modelo cargado en el motor integrado: carga uno desde la página Motores.",
            ))
        });
    }
    if id == models::IMAGES_ENDPOINT {
        return Err(anyhow!(pick(
            "This model only makes pictures: choose one that writes text.",
            "Ce modèle ne crée que des images : choisissez-en un qui écrit du texte.",
            "Este modelo solo crea imágenes: elige uno que escriba texto.",
        )));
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
    let mut endpoints = djinio_inference::default_endpoints();
    if let Some(ollama) = endpoints.iter_mut().find(|e| e.id == "ollama") {
        ollama.base_url = format!("{}/v1", djinio_runtime::ollama::default_url().trim_end_matches('/'));
    }
    endpoints
}
