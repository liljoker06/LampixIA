//! Commands the UI calls through `invoke`.

use std::{path::PathBuf, process::Command, sync::Arc};

use anyhow::{Context, anyhow};
use lampix_core::{
    Message, ModelRef, Project, PromptContext, Thread, ThreadStatus, ThreadSummary, local_now,
    system_prompt,
};
use lampix_git::RepoInfo;
use lampix_i18n::{pick, tr};
use lampix_inference::{Endpoint, EndpointStatus};
use serde::Serialize;
use tauri::{AppHandle, State};
use tokio::sync::Notify;

use crate::{
    error::CmdResult,
    events::{self, ThreadEvent},
    models, runner,
    state::AppState,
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

#[tauri::command]
pub fn delete_thread(state: State<'_, AppState>, thread_id: String) -> CmdResult<()> {
    if let Some(cancel) = state.runs().remove(&thread_id) {
        cancel.notify_one();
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

/// Adds the user's message and starts the answer in the background; the text
/// then arrives through `lampix:thread` events.
#[tauri::command]
pub fn send_message(
    app: AppHandle,
    state: State<'_, AppState>,
    thread_id: String,
    content: String,
    model: ModelRef,
) -> CmdResult<SendResult> {
    let content = content.trim().to_owned();
    if content.is_empty() {
        return Err(anyhow!(pick("The message is empty.", "Le message est vide.", "El mensaje está vacío.")).into());
    }
    let endpoint = find_endpoint(&state, &model.endpoint_id)?;

    let mut runs = state.runs();
    if runs.contains_key(&thread_id) {
        return Err(anyhow!(pick(
            "An answer is already in progress in this thread.",
            "Une réponse est déjà en cours dans ce fil.",
            "Ya hay una respuesta en curso en este hilo.",
        ))
        .into());
    }

    let (user_message, assistant_message, summary, history) = {
        let mut store = state.store();
        let project = {
            let thread = store.thread(&thread_id)?;
            thread.project_id.as_deref().and_then(|id| store.project(id)).cloned()
        };
        // Rebuilt on every message: the date stays right even in a thread that spans days.
        let system = system_prompt(&PromptContext {
            now: local_now(),
            os: std::env::consts::OS,
            project: project.as_ref(),
        });

        let thread = store.thread_mut(&thread_id)?;
        thread.title_from(&content);
        let user_message = Message::user(content);
        thread.messages.push(user_message.clone());
        let history = runner::chat_history(system, &thread.messages);
        let assistant_message = Message::assistant(model.clone());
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
    };
    runner::spawn(app.clone(), run, cancel);
    events::emit(&app, ThreadEvent::Updated { thread: summary.clone() });
    Ok(SendResult { user_message, assistant_message, thread: summary })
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
    // On Windows the VS Code launcher is `code.cmd`; Rust runs it through cmd.exe
    // with safe argument quoting.
    let mut command = Command::new(if cfg!(windows) { "code.cmd" } else { "code" });
    command.arg(&path);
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

fn find_endpoint(state: &AppState, id: &str) -> anyhow::Result<Endpoint> {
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
