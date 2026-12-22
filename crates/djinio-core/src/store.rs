//! Persistence in a single JSON file in the app data folder.
//!
//! Mutations go to memory first; `save` writes a temporary file, then renames it,
//! so a crash never leaves a half-written state behind.

use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
};

use djinio_i18n::tr;
use serde::{Deserialize, Serialize};

use crate::{AllowedCommand, Message, ModelRef, Project, Thread, ThreadParent, ThreadStatus, now_ms};

/// What a lookup in the store did not find.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    Project,
    Thread,
}

/// Errors from the store. Messages are shown to the user, in the language of
/// the moment they are displayed.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    Io { path: PathBuf, source: io::Error },
    Json(#[from] serde_json::Error),
    NotFound(Missing),
    /// The path given as a project is not a folder.
    NotAFolder(PathBuf),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Io { path, source } => {
                let path = path.display();
                tr!(
                    "cannot access {path}: {source}",
                    "accès impossible à {path} : {source}",
                    "no se puede acceder a {path}: {source}",
                )
            }
            Self::Json(error) => tr!(
                "cannot serialize the data: {error}",
                "sérialisation impossible : {error}",
                "no se pueden serializar los datos: {error}",
            ),
            Self::NotFound(Missing::Project) => {
                tr!("project not found", "projet introuvable", "proyecto no encontrado")
            }
            Self::NotFound(Missing::Thread) => tr!("conversation not found", "conversation introuvable", "conversación no encontrada"),
            Self::NotAFolder(path) => {
                let path = path.display();
                tr!("{path} is not a folder", "{path} n'est pas un dossier", "{path} no es una carpeta")
            }
        };
        f.write_str(&text)
    }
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

/// The built-in runtime's endpoint up to version 0.1.4, when the app was called LampixIA,
/// and its name now.
const RENAMED_ENDPOINT: (&str, &str) = ("lampix", "djinio");

impl Data {
    /// Brings what older versions saved up to date.
    fn upgrade(&mut self) {
        for thread in &mut self.threads {
            thread.upgrade_title();
        }
        let threads = self.threads.iter_mut().flat_map(|thread| {
            let answers = thread.messages.iter_mut().filter_map(|message| message.model.as_mut());
            let summaries = thread.compactions.iter_mut().map(|compaction| &mut compaction.model);
            thread.model.iter_mut().chain(answers).chain(summaries)
        });
        for model in self.last_model.iter_mut().chain(threads) {
            if model.endpoint_id == RENAMED_ENDPOINT.0 {
                RENAMED_ENDPOINT.1.clone_into(&mut model.endpoint_id);
            }
        }
    }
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
        let mut data = match fs::read(&path) {
            Ok(bytes) => {
                if let Ok(data) = serde_json::from_slice::<Data>(&bytes) {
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
        data.upgrade();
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
            return Err(StoreError::NotAFolder(path));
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
            return Err(StoreError::NotFound(Missing::Project));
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
            self.project(id).ok_or(StoreError::NotFound(Missing::Project))?;
        }
        let thread = Thread::new(project_id, model);
        self.data.threads.push(thread.clone());
        self.save()?;
        Ok(thread)
    }

    /// Adds the thread of a sub-agent, in its parent's project, named after its title or its
    /// task. Not saved yet: they come several at a time.
    pub fn create_sub_agent(
        &mut self,
        parent: ThreadParent,
        model: Option<ModelRef>,
        title: Option<&str>,
        task: &str,
    ) -> Result<Thread> {
        let mut thread = Thread::new(self.thread(&parent.thread_id)?.project_id.clone(), model);
        // Those of one step are created together: a millisecond apart, they keep their order.
        let last = self.data.threads.iter().filter(|t| t.parent.as_ref() == Some(&parent)).map(|t| t.created_at).max();
        thread.created_at = last.map_or(thread.created_at, |last| thread.created_at.max(last + 1));
        thread.parent = Some(parent);
        match title {
            Some(title) => title.clone_into(&mut thread.title),
            None => thread.title_from(task),
        }
        self.data.threads.push(thread.clone());
        Ok(thread)
    }

    pub fn thread(&self, id: &str) -> Result<&Thread> {
        self.data.threads.iter().find(|t| t.id == id).ok_or(StoreError::NotFound(Missing::Thread))
    }

    /// The thread a sub-agent works for, whatever its depth; itself for the others.
    pub fn root(&self, id: &str) -> Result<&Thread> {
        let mut thread = self.thread(id)?;
        // At most one step per thread: a damaged file must not turn it into a loop.
        for _ in 0..self.data.threads.len() {
            let Some(parent) = thread.parent.as_ref().and_then(|parent| self.thread(&parent.thread_id).ok()) else {
                break;
            };
            thread = parent;
        }
        Ok(thread)
    }

    /// Changes stay in memory until the next `save`.
    pub fn thread_mut(&mut self, id: &str) -> Result<&mut Thread> {
        self.data.threads.iter_mut().find(|t| t.id == id).ok_or(StoreError::NotFound(Missing::Thread))
    }

    /// Puts threads away, or back. Those at work stay where the user sees them; one that is gone
    /// is no reason to leave the others. Returns those that changed.
    pub fn archive_threads(&mut self, ids: &[String], archived: bool) -> Result<Vec<String>> {
        let mut changed = Vec::new();
        for thread in self.data.threads.iter_mut().filter(|t| ids.contains(&t.id)) {
            if thread.archived != archived && !(archived && thread.status == ThreadStatus::Working) {
                thread.archived = archived;
                changed.push(thread.id.clone());
            }
        }
        if !changed.is_empty() {
            self.save()?;
        }
        Ok(changed)
    }

    /// Deletes a thread, with the threads of its sub-agents.
    pub fn delete_thread(&mut self, id: &str) -> Result<()> {
        self.thread(id)?;
        let gone = self.family(id);
        self.data.threads.retain(|t| !gone.contains(&t.id));
        self.save()
    }

    /// A thread and those of its sub-agents, whatever their depth.
    pub fn family(&self, id: &str) -> Vec<String> {
        let mut family = vec![id.to_owned()];
        let mut next = 0;
        while let Some(parent) = family.get(next).cloned() {
            let children = self.data.threads.iter().filter(|t| t.parent.as_ref().is_some_and(|p| p.thread_id == parent));
            for child in children {
                if !family.contains(&child.id) {
                    family.push(child.id.clone());
                }
            }
            next += 1;
        }
        family
    }

    /// Lets a command run in a project without asking from now on.
    pub fn allow_command(&mut self, project_id: &str, command: AllowedCommand) -> Result<()> {
        let allowed = &mut self.project_mut(project_id)?.allowed_commands;
        if !allowed.contains(&command) {
            allowed.push(command);
        }
        self.save()
    }

    /// The command asks again from now on.
    pub fn forget_command(&mut self, project_id: &str, command: &AllowedCommand) -> Result<()> {
        self.project_mut(project_id)?.allowed_commands.retain(|c| c != command);
        self.save()
    }

    fn project_mut(&mut self, id: &str) -> Result<&mut Project> {
        self.data.projects.iter_mut().find(|p| p.id == id).ok_or(StoreError::NotFound(Missing::Project))
    }

    pub fn set_last_model(&mut self, model: ModelRef) {
        self.data.last_model = Some(model);
    }

    /// Threads still "working" were cut off when the app last closed: mark them
    /// stopped, and their unfinished answers as interrupted. The note is saved
    /// with the message, in the current language.
    pub fn recover_interrupted(&mut self) -> Result<usize> {
        let mut recovered = 0;
        for thread in &mut self.data.threads {
            if thread.status != ThreadStatus::Working {
                continue;
            }
            // A summary being written leaves no answer behind: the thread is as it was.
            let answering = thread.messages.iter().any(Message::is_pending);
            thread.status = if answering { ThreadStatus::Stopped } else { ThreadStatus::Done };
            thread.compacting = false;
            for message in thread.messages.iter_mut().filter(|m| m.is_pending()) {
                message.error = Some(tr!(
                    "Interrupted: the app was closed during the answer.",
                    "Interrompu : l'application a été fermée pendant la réponse.",
                    "Interrumpido: la aplicación se cerró durante la respuesta.",
                ));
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
    use crate::new_id;

    #[test]
    fn a_thread_put_away_comes_back_when_something_happens() {
        let dir = TempDir::new();
        let path = dir.0.join("state.json");
        let mut store = Store::open(&path).unwrap();
        let ids: Vec<_> = (0..3).map(|_| store.create_thread(None, None).unwrap().id).collect();
        store.thread_mut(&ids[1]).unwrap().status = ThreadStatus::Working;
        let asked = [ids[0].clone(), ids[1].clone(), "gone".into()];
        assert_eq!(store.archive_threads(&asked, true).unwrap(), [ids[0].clone()], "not the one at work");

        let mut store = Store::open(&path).unwrap();
        assert!(store.thread(&ids[0]).unwrap().summary().archived, "kept between sessions");
        store.thread_mut(&ids[0]).unwrap().touch();
        assert!(!store.thread(&ids[0]).unwrap().archived);
        assert!(store.archive_threads(&ids, false).unwrap().is_empty());
    }

    /// A fresh folder in the system temp dir; removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("djinio-test-{}", new_id()));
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
    fn sub_agents_go_with_their_thread() {
        let dir = TempDir::new();
        let mut store = Store::open(dir.0.join("state.json")).unwrap();
        let kept = store.create_thread(None, None).unwrap().id;
        let parent = store.create_thread(None, None).unwrap().id;
        let mut sub_agent = |parent: &str, title| {
            let link = ThreadParent { thread_id: parent.into(), message_id: "m".into(), step_id: "s".into() };
            store.create_sub_agent(link, Some(model()), title, "Read the code\nand report").unwrap()
        };
        let child = sub_agent(&parent, Some("Reader"));
        let grandchild = sub_agent(&child.id, None);
        assert_eq!((child.title.as_str(), grandchild.title.as_str()), ("Reader", "Read the code"));
        let team: Vec<_> = (0..3).map(|_| sub_agent(&kept, None).created_at).collect();
        assert!(team.is_sorted_by(|a, b| a < b), "in the order they were created: {team:?}");
        let (child, grandchild) = (child.id, grandchild.id);
        assert_eq!(store.family(&parent), [parent.clone(), child.clone(), grandchild.clone()]);
        assert_eq!(store.root(&grandchild).unwrap().id, parent);
        assert_eq!(store.root(&kept).unwrap().id, kept);
        store.delete_thread(&parent).unwrap();
        let left: Vec<_> = store.data().threads.iter().map(|t| t.id.clone()).collect();
        assert_eq!(left[0], kept);
        assert_eq!(left.len(), 4, "with its own sub-agents");
        assert!(store.delete_thread(&child).is_err(), "already gone");
    }

    #[test]
    fn commands_are_allowed_by_project_and_folder() {
        let dir = TempDir::new();
        let file = dir.0.join("state.json");
        let mut store = Store::open(&file).unwrap();
        let project = store.add_project(dir.0.clone()).unwrap().id;
        let command = |folder: &str| AllowedCommand { command: "npm test".into(), folder: folder.into() };
        store.allow_command(&project, command("")).unwrap();
        store.allow_command(&project, command("")).unwrap();
        store.allow_command(&project, command("web")).unwrap();
        let mut store = Store::open(&file).unwrap();
        assert_eq!(store.project(&project).unwrap().allowed_commands, [command(""), command("web")]);
        store.forget_command(&project, &command("")).unwrap();
        assert_eq!(store.project(&project).unwrap().allowed_commands, [command("web")]);
        assert!(store.allow_command("nope", command("")).is_err());
    }

    #[test]
    fn saves_and_reloads() {
        let dir = TempDir::new();
        let file = dir.0.join("state").join("state.json");
        let mut store = Store::open(&file).unwrap();
        let project = store.add_project(dir.0.clone()).unwrap();
        let thread = store.create_thread(Some(project.id.clone()), Some(model())).unwrap();
        store.thread_mut(&thread.id).unwrap().messages.push(Message::user("Hello"));
        store.set_last_model(model());
        store.save().unwrap();

        let reopened = Store::open(&file).unwrap();
        assert_eq!(reopened.data().projects, vec![project]);
        assert_eq!(reopened.thread(&thread.id).unwrap().messages[0].content, "Hello");
        assert_eq!(reopened.data().last_model, Some(model()));
    }

    /// The built-in runtime was the "lampix" endpoint up to version 0.1.4.
    #[test]
    fn models_of_the_built_in_runtime_follow_its_new_name() {
        let dir = TempDir::new();
        let file = dir.0.join("state.json");
        let model = |endpoint: &str| ModelRef { endpoint_id: endpoint.into(), model: "m".into() };
        let mut store = Store::open(&file).unwrap();
        let id = store.create_thread(None, Some(model("lampix"))).unwrap().id;
        store.set_last_model(model("lampix"));
        store.thread_mut(&id).unwrap().messages =
            vec![Message::user("q"), Message::assistant(model("lampix")), Message::assistant(model("ollama"))];
        store.save().unwrap();

        let store = Store::open(&file).unwrap();
        let thread = store.thread(&id).unwrap();
        assert_eq!(store.data().last_model, Some(model("djinio")));
        assert_eq!(thread.model, Some(model("djinio")));
        let answers: Vec<_> = thread.messages.iter().filter_map(|m| m.model.clone()).collect();
        assert_eq!(answers, [model("djinio"), model("ollama")], "the other servers keep theirs");
    }

    /// Older versions saved "Nouveau fil" as the title of an unnamed thread.
    #[test]
    fn threads_saved_with_the_old_placeholder_are_untitled() {
        let dir = TempDir::new();
        let file = dir.0.join("state.json");
        let mut store = Store::open(&file).unwrap();
        let unnamed = store.create_thread(None, None).unwrap();
        let named = store.create_thread(None, None).unwrap();
        store.thread_mut(&unnamed.id).unwrap().title = "Nouveau fil".to_owned();
        store.thread_mut(&named.id).unwrap().title = "Release notes".to_owned();
        store.save().unwrap();

        let mut reopened = Store::open(&file).unwrap();
        assert_eq!(reopened.thread(&unnamed.id).unwrap().title, crate::UNTITLED);
        assert_eq!(reopened.thread(&named.id).unwrap().title, "Release notes");
        let thread = reopened.thread_mut(&unnamed.id).unwrap();
        thread.title_from("Why does the build fail?");
        assert_eq!(thread.title, "Why does the build fail?");
    }

    #[test]
    fn errors_follow_the_language() {
        let error = StoreError::NotFound(Missing::Thread);
        assert_eq!(error.to_string(), "conversation not found");
        assert_eq!(djinio_i18n::with_lang(djinio_i18n::Lang::Fr, || error.to_string()), "conversation introuvable");
        assert_eq!(djinio_i18n::with_lang(djinio_i18n::Lang::Es, || error.to_string()), "conversación no encontrada");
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
        let error = store.add_project(dir.0.join("nope")).unwrap_err();
        assert!(matches!(error, StoreError::NotAFolder(_)), "{error:?}");
        assert!(error.to_string().ends_with("nope is not a folder"), "{error}");
        assert!(matches!(
            store.create_thread(Some("unknown".into()), None),
            Err(StoreError::NotFound(Missing::Project))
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
        assert_eq!(t.messages[1].error.as_deref(), Some("Interrupted: the app was closed during the answer."));
        assert!(t.messages[0].error.is_none());

        // Closed while the user's /compact was running: nothing was lost.
        let t = store.thread_mut(&thread.id).unwrap();
        (t.status, t.compacting) = (ThreadStatus::Working, true);
        assert_eq!(store.recover_interrupted().unwrap(), 1);
        let t = store.thread(&thread.id).unwrap();
        assert_eq!((t.status, t.compacting), (ThreadStatus::Done, false));
    }
}
