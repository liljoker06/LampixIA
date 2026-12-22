//! Long operations (installs, uninstalls, downloads) run in the background as
//! tasks. The UI follows them through `djinio:task` events and can cancel them.

use std::{
    cmp::Reverse,
    collections::HashMap,
    future::Future,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use anyhow::{anyhow, bail};
use djinio_core::{Cancel, Progress, new_id, now_ms};
use djinio_i18n::{pick, tr};
use serde::Serialize;
use tauri::{AppHandle, Emitter};

pub const TASK_EVENT: &str = "djinio:task";

/// Byte counters are sent at most this often; a new step message is sent at once.
const THROTTLE: Duration = Duration::from_millis(200);
/// Finished tasks kept for the tasks panel.
const KEEP_FINISHED: usize = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TaskKind {
    RuntimeInstall,
    RuntimeUninstall,
    RuntimeUpdate,
    ModelInstall,
    /// Downloading the software versions table (`knowledge.rs`).
    KnowledgeUpdate,
    /// Moving the models to another folder or drive (`storage.rs`).
    ModelsMove,
    /// Testing what a model can do on this computer (`trial/`).
    ModelTrial,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskState {
    Running,
    Done,
    Error,
    Cancelled,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub kind: TaskKind,
    /// "Installing Ollama", in the language of the moment the task started.
    pub title: String,
    pub state: TaskState,
    pub progress: Option<Progress>,
    pub error: Option<String>,
    pub started_at: u64,
    pub finished_at: Option<u64>,
    /// What the task works on ("runtime:ollama", "model:djinio:repo:quant"):
    /// two running tasks never share one.
    pub subject: String,
}

/// Progress callback handed to a task's job.
pub type ProgressFn = Arc<dyn Fn(Progress) + Send + Sync>;

struct Entry {
    task: Task,
    cancel: Cancel,
    last_emit: Option<Instant>,
}

#[derive(Clone, Default)]
pub struct Tasks(Arc<Mutex<HashMap<String, Entry>>>);

impl Tasks {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Entry>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Most recent first.
    pub fn list(&self) -> Vec<Task> {
        let mut tasks: Vec<_> = self.lock().values().map(|e| e.task.clone()).collect();
        tasks.sort_by_key(|t| Reverse(t.started_at));
        tasks
    }

    pub fn cancel(&self, id: &str) {
        if let Some(entry) = self.lock().get(id) {
            entry.cancel.cancel();
        }
    }

    pub fn is_running(&self, subject: &str) -> bool {
        self.lock().values().any(|e| e.task.state == TaskState::Running && e.task.subject == subject)
    }

    /// Starts `job` in the background and returns the task id at once.
    pub fn spawn<F, Fut>(
        &self,
        app: &AppHandle,
        kind: TaskKind,
        title: String,
        subject: String,
        job: F,
    ) -> anyhow::Result<String>
    where
        F: FnOnce(ProgressFn, Cancel) -> Fut + Send + 'static,
        Fut: Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        let cancel = Cancel::default();
        let task = Task {
            id: new_id(),
            kind,
            title,
            state: TaskState::Running,
            progress: None,
            error: None,
            started_at: now_ms(),
            finished_at: None,
            subject,
        };
        {
            let mut map = self.lock();
            if map.values().any(|e| e.task.state == TaskState::Running && e.task.subject == task.subject) {
                bail!(pick(
                    "A task is already running for this item.",
                    "Une tâche est déjà en cours pour cet élément.",
                    "Ya hay una tarea en curso para este elemento.",
                ));
            }
            prune(&mut map);
            map.insert(task.id.clone(), Entry { task: task.clone(), cancel: cancel.clone(), last_emit: None });
        }
        emit(app, &task);

        let id = task.id;
        let progress: ProgressFn = {
            let (tasks, app, id) = (self.clone(), app.clone(), id.clone());
            Arc::new(move |p| tasks.report(&app, &id, p))
        };
        let (tasks, app, task_id) = (self.clone(), app.clone(), id.clone());
        tauri::async_runtime::spawn(async move {
            // The job runs in its own task so that a panic still ends this one in `Error`.
            let job = tauri::async_runtime::spawn(job(progress, cancel.clone()));
            let result = match job.await {
                Ok(result) => result,
                Err(error) => Err(anyhow!(tr!(
                    "The task stopped unexpectedly: {error}",
                    "La tâche s'est arrêtée de façon inattendue : {error}",
                    "La tarea se detuvo de forma inesperada: {error}",
                ))),
            };
            tasks.finish(&app, &task_id, result, cancel.is_cancelled());
        });
        Ok(id)
    }

    fn report(&self, app: &AppHandle, id: &str, progress: Progress) {
        let snapshot = {
            let mut map = self.lock();
            let Some(entry) = map.get_mut(id) else { return };
            let new_step = entry.task.progress.as_ref().is_none_or(|p| p.message != progress.message);
            entry.task.progress = Some(progress);
            let now = Instant::now();
            if !new_step && entry.last_emit.is_some_and(|last| now - last < THROTTLE) {
                return;
            }
            entry.last_emit = Some(now);
            entry.task.clone()
        };
        emit(app, &snapshot);
    }

    fn finish(&self, app: &AppHandle, id: &str, result: anyhow::Result<()>, cancelled: bool) {
        let snapshot = {
            let mut map = self.lock();
            let Some(entry) = map.get_mut(id) else { return };
            entry.task.state = match result {
                Ok(()) => TaskState::Done,
                Err(_) if cancelled => TaskState::Cancelled,
                Err(error) => {
                    entry.task.error = Some(format!("{error:#}"));
                    TaskState::Error
                }
            };
            entry.task.finished_at = Some(now_ms());
            entry.task.clone()
        };
        emit(app, &snapshot);
    }
}

/// Keeps the `KEEP_FINISHED` most recent finished tasks.
fn prune(map: &mut HashMap<String, Entry>) {
    let mut finished: Vec<(u64, String)> = map
        .values()
        .filter(|e| e.task.state != TaskState::Running)
        .map(|e| (e.task.started_at, e.task.id.clone()))
        .collect();
    if finished.len() <= KEEP_FINISHED {
        return;
    }
    finished.sort_unstable();
    for (_, id) in &finished[..finished.len() - KEEP_FINISHED] {
        map.remove(id);
    }
}

fn emit(app: &AppHandle, task: &Task) {
    if let Err(error) = app.emit(TASK_EVENT, task) {
        eprintln!("djinio: task event not delivered: {error}");
    }
}
