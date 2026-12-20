//! Persistence in a single JSON file in the app data folder.
//!
//! Mutations go to memory first; `save` writes a temporary file, then renames it,
//! so a crash never leaves a half-written state behind.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{ModelRef, Project, Thread, ThreadStatus, now_ms};

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("accès impossible à {path} : {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("sérialisation impossible : {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0} introuvable")]
    NotFound(&'static str),
    #[error("{0}")]
    Invalid(String),
}

type Result<T, E = StoreError> = std::result::Result<T, E>;

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> StoreError + '_ {
    move |source| StoreError::Io { path: path.to_owned(), source }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Data {
    #[serde(default)]
    pub projects: Vec<Project>,
    #[serde(default)]
    pub threads: Vec<Thread>,
    #[serde(default)]
    pub last_model: Option<ModelRef>,
}

#[derive(Debug)]
pub struct Store {
    path: PathBuf,
    data: Data,
}

impl Store {
    /// Opens the state file, or starts empty if it does not exist. A corrupt file
    /// is set aside (renamed) rather than overwritten.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        let data = match fs::read(&path) {
            Ok(bytes) => {
                if let Ok(data) = serde_json::from_slice(&bytes) {
                    data
                } else {
                    let backup = path.with_extension(format!("corrupt-{}.json", now_ms()));
                    fs::rename(&path, &backup).map_err(io_error(&backup))?;
                    Data::default()
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Data::default(),
            Err(e) => return Err(io_error(&path)(e)),
        };
        Ok(Self { path, data })
    }

    pub fn data(&self) -> &Data {
        &self.data
    }

    pub fn save(&self) -> Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(io_error(dir))?;
        }
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(&self.data)?).map_err(io_error(&tmp))?;
        fs::rename(&tmp, &self.path).map_err(io_error(&self.path))
    }

    // --- Projects -----------------------------------------------------------

    /// Adds a folder as a project; adding the same folder twice returns the first one.
    pub fn add_project(&mut self, path: PathBuf) -> Result<Project> {
        if !path.is_dir() {
            return Err(StoreError::Invalid(format!("{} n'est pas un dossier", path.display())));
        }
        if let Some(existing) = self.data.projects.iter().find(|p| same_path(&p.path, &path)) {
            return Ok(existing.clone());
        }
        let project = Project::new(path);
        self.data.projects.push(project.clone());
        self.save()?;
        Ok(project)
    }

    /// Removes a project. Its threads are kept, detached from it.
    pub fn remove_project(&mut self, id: &str) -> Result<()> {
        let before = self.data.projects.len();
        self.data.projects.retain(|p| p.id != id);
        if self.data.projects.len() == before {
            return Err(StoreError::NotFound("projet"));
        }
        for thread in &mut self.data.threads {
            if thread.project_id.as_deref() == Some(id) {
                thread.project_id = None;
            }
        }
        self.save()
    }

    pub fn project(&self, id: &str) -> Option<&Project> {
        self.data.projects.iter().find(|p| p.id == id)
    }

    // --- Threads ------------------------------------------------------------

    pub fn create_thread(
        &mut self,
        project_id: Option<String>,
        model: Option<ModelRef>,
    ) -> Result<Thread> {
        if let Some(id) = &project_id {
            self.project(id).ok_or(StoreError::NotFound("projet"))?;
        }
        let thread = Thread::new(project_id, model);
        self.data.threads.push(thread.clone());
        self.save()?;
        Ok(thread)
    }

    pub fn thread(&self, id: &str) -> Result<&Thread> {
        self.data.threads.iter().find(|t| t.id == id).ok_or(StoreError::NotFound("fil"))
    }

    /// Changes stay in memory until the next `save`.
    pub fn thread_mut(&mut self, id: &str) -> Result<&mut Thread> {
        self.data.threads.iter_mut().find(|t| t.id == id).ok_or(StoreError::NotFound("fil"))
    }

    pub fn delete_thread(&mut self, id: &str) -> Result<()> {
        let before = self.data.threads.len();
        self.data.threads.retain(|t| t.id != id);
        if self.data.threads.len() == before {
            return Err(StoreError::NotFound("fil"));
        }
        self.save()
    }

    pub fn set_last_model(&mut self, model: ModelRef) {
        self.data.last_model = Some(model);
    }

    /// Threads still "working" were cut off when the app last closed: mark them
    /// stopped, and their unfinished answers as interrupted.
    pub fn recover_interrupted(&mut self) -> Result<usize> {
        let mut recovered = 0;
        for thread in &mut self.data.threads {
            if thread.status != ThreadStatus::Working {
                continue;
            }
            thread.status = ThreadStatus::Stopped;
            for message in thread.messages.iter_mut().filter(|m| m.is_pending()) {
                message.error =
                    Some("Interrompu : l'application a été fermée pendant la réponse.".to_owned());
            }
            recovered += 1;
        }
        if recovered > 0 {
            self.save()?;
        }
        Ok(recovered)
    }
}

/// Compares folders the way the OS does (case-insensitive on Windows, symlinks resolved).
fn same_path(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Message, new_id};

    /// A fresh folder in the system temp dir; removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("lampix-test-{}", new_id()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn model() -> ModelRef {
        ModelRef { endpoint_id: "ollama".into(), model: "qwen:7b".into() }
    }

    #[test]
    fn saves_and_reloads() {
        let dir = TempDir::new();
        let file = dir.0.join("state").join("state.json");
        let mut store = Store::open(&file).unwrap();
        let project = store.add_project(dir.0.clone()).unwrap();
        let thread = store.create_thread(Some(project.id.clone()), Some(model())).unwrap();
        store.thread_mut(&thread.id).unwrap().messages.push(Message::user("Bonjour"));
        store.set_last_model(model());
        store.save().unwrap();

        let reopened = Store::open(&file).unwrap();
        assert_eq!(reopened.data().projects, vec![project]);
        assert_eq!(reopened.thread(&thread.id).unwrap().messages[0].content, "Bonjour");
        assert_eq!(reopened.data().last_model, Some(model()));
    }

    #[test]
    fn same_folder_is_added_once() {
        let dir = TempDir::new();
        let mut store = Store::open(dir.0.join("state.json")).unwrap();
        let a = store.add_project(dir.0.clone()).unwrap();
        let b = store.add_project(dir.0.join(".")).unwrap();
        assert_eq!(a.id, b.id);
        assert_eq!(store.data().projects.len(), 1);
    }

    #[test]
    fn rejects_missing_folder_and_unknown_project() {
        let dir = TempDir::new();
        let mut store = Store::open(dir.0.join("state.json")).unwrap();
        assert!(matches!(store.add_project(dir.0.join("nope")), Err(StoreError::Invalid(_))));
        assert!(matches!(
            store.create_thread(Some("unknown".into()), None),
            Err(StoreError::NotFound("projet"))
        ));
    }

    #[test]
    fn removing_a_project_keeps_its_threads() {
        let dir = TempDir::new();
        let mut store = Store::open(dir.0.join("state.json")).unwrap();
        let project = store.add_project(dir.0.clone()).unwrap();
        let thread = store.create_thread(Some(project.id.clone()), None).unwrap();
        store.remove_project(&project.id).unwrap();
        assert_eq!(store.thread(&thread.id).unwrap().project_id, None);
    }

    #[test]
    fn corrupt_file_is_set_aside() {
        let dir = TempDir::new();
        let file = dir.0.join("state.json");
        fs::write(&file, b"{ not json").unwrap();
        let store = Store::open(&file).unwrap();
        assert!(store.data().threads.is_empty());
        let backups = fs::read_dir(&dir.0)
            .unwrap()
            .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().contains("corrupt"))
            .count();
        assert_eq!(backups, 1);
    }

    #[test]
    fn recovers_threads_cut_off_by_a_crash() {
        let dir = TempDir::new();
        let mut store = Store::open(dir.0.join("state.json")).unwrap();
        let thread = store.create_thread(None, None).unwrap();
        {
            let t = store.thread_mut(&thread.id).unwrap();
            t.status = ThreadStatus::Working;
            t.messages.push(Message::user("q"));
            t.messages.push(Message::assistant(model()));
        }
        assert_eq!(store.recover_interrupted().unwrap(), 1);
        let t = store.thread(&thread.id).unwrap();
        assert_eq!(t.status, ThreadStatus::Stopped);
        assert!(t.messages[1].error.is_some());
        assert!(t.messages[0].error.is_none());
    }
}
