//! A git worktree per thread: the model works on a branch of its own, in a folder
//! of its own (`<data dir>/worktrees/<project id>/<thread id>`, never inside the
//! user's repository), and its edits reach the user's checkout only when the user
//! merges the branch.
//!
//! Git runs on a blocking thread, with no lock held while it does. While an answer
//! is running in a thread, its worktree can be looked at but not changed.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Mutex,
};

use anyhow::anyhow;
use djinio_core::{Store, ThreadSummary, UNTITLED, Worktree, now_ms};
use djinio_git::{Diff, GitError, MergeOutcome, Removed, WorktreeStatus};
use djinio_i18n::{pick, tr};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use crate::{
    background, commands,
    error::CmdResult,
    events::{self, ThreadEvent},
    state::AppState,
};

/// The most diff text sent to the UI at once.
const DIFF_MAX_BYTES: usize = 256 * 1024;
/// The longest part of a branch name taken from the thread's title.
const SLUG_MAX: usize = 40;

// --- Settings ---------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeSettings {
    /// New threads in a git project start in a worktree of their own. The UI applies
    /// it when it sends the first message of a new thread (the branch is then named
    /// after that message).
    #[serde(default)]
    pub auto: bool,
}

fn settings_file(data_dir: &Path) -> PathBuf {
    data_dir.join("worktrees.json")
}

/// The saved settings, or the defaults when there are none (or they cannot be read).
fn load_settings(data_dir: &Path) -> WorktreeSettings {
    fs::read_to_string(settings_file(data_dir)).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

#[tauri::command]
pub fn worktree_settings(state: State<'_, AppState>) -> WorktreeSettings {
    load_settings(&state.data_dir)
}

#[tauri::command]
pub fn worktree_set_settings(state: State<'_, AppState>, settings: WorktreeSettings) -> CmdResult<()> {
    let text = serde_json::to_string_pretty(&settings)?;
    fs::create_dir_all(&state.data_dir)
        .and_then(|()| fs::write(settings_file(&state.data_dir), text))
        .map_err(|error| {
            anyhow!(tr!(
                "Couldn't save the worktree setting: {error}",
                "Impossible d'enregistrer le réglage des worktrees : {error}",
                "No se pudo guardar el ajuste de los worktrees: {error}",
            ))
        })?;
    Ok(())
}

// --- Commands ---------------------------------------------------------------

/// Gives the thread a worktree on a new branch, from the commit the project is on.
/// `name_hint` names the branch while the thread has no title yet (its first message,
/// about to be sent).
#[tauri::command]
pub async fn worktree_create(
    app: AppHandle,
    state: State<'_, AppState>,
    thread_id: String,
    name_hint: Option<String>,
) -> CmdResult<ThreadSummary> {
    let _claim = claim(&thread_id)?;
    commands::refuse_sub_agent(&state, &thread_id)?;
    refuse_while_running(&state, &thread_id)?;
    let (project_id, repo, title) = {
        let store = state.store();
        let thread = store.thread(&thread_id)?;
        if thread.worktree.is_some() {
            return Err(anyhow!(pick(
                "This conversation already has a worktree.",
                "Cette conversation a déjà un worktree.",
                "Esta conversación ya tiene un worktree.",
            ))
            .into());
        }
        let project = thread.project_id.as_deref().and_then(|id| store.project(id)).ok_or_else(|| {
            anyhow!(pick(
                "A worktree needs a project: this conversation is linked to none.",
                "Un worktree a besoin d'un projet : cette conversation n'est liée à aucun.",
                "Un worktree necesita un proyecto: esta conversación no está vinculada a ninguno.",
            ))
        })?;
        (project.id.clone(), project.path.clone(), thread.title.clone())
    };
    // The hint is a whole message: its first line names the thread, so it names the branch.
    let name = if title == UNTITLED {
        name_hint.as_deref().and_then(|hint| hint.lines().map(str::trim).find(|l| !l.is_empty())).unwrap_or("").to_owned()
    } else {
        title
    };
    let wanted = branch_name(&name, &thread_id);
    let folder = state.data_dir.join("worktrees").join(&project_id);
    let folder_name = thread_id.clone();

    let worktree = blocking(move || {
        let target = free_folder(&folder, &folder_name);
        // A worktree of this thread deleted by hand would keep its place taken.
        let _ = djinio_git::forget_worktree(&repo, &target);
        let branch = unique_branch(&repo, &wanted)?;
        let created = djinio_git::add_worktree(&repo, &branch, &target)?;
        Ok(Worktree {
            path: target,
            branch,
            base_branch: created.base_branch,
            base_commit: created.base_commit,
            subdir: created.subdir,
            created_at: now_ms(),
        })
    })
    .await?;

    let saved = {
        let mut store = state.store();
        let summary = store.thread_mut(&thread_id).map(|thread| {
            thread.worktree = Some(worktree.clone());
            thread.touch();
            thread.summary()
        });
        if summary.is_ok() {
            store.save()?;
        }
        summary
    };
    match saved {
        Ok(summary) => {
            events::emit(&app, ThreadEvent::Updated { thread: summary.clone() });
            Ok(summary)
        }
        Err(error) => {
            // The thread was deleted meanwhile: take back the worktree made for it. Its
            // branch is brand new, with nothing of value on it.
            let target = Target { worktree, title: String::new(), project: None };
            let all = Removal { delete_branch: true, discard_uncommitted: true, discard_commits: true };
            let _ = blocking(move || target.remove(all)).await;
            Err(error.into())
        }
    }
}

/// Files changed since the base, lines added and removed, commits ahead and behind.
#[tauri::command]
pub async fn worktree_status(state: State<'_, AppState>, thread_id: String) -> CmdResult<WorktreeStatus> {
    let target = Target::of(&state, &thread_id)?;
    Ok(blocking(move || {
        let wt = &target.worktree;
        Ok(djinio_git::worktree_status(target.folder()?, &wt.branch, &wt.base_branch, &wt.base_commit)?)
    })
    .await?)
}

/// The unified diff against the base, of the whole worktree or of one file (`path`,
/// relative to the worktree's root, as the status lists it).
#[tauri::command]
pub async fn worktree_diff(state: State<'_, AppState>, thread_id: String, path: Option<String>) -> CmdResult<Diff> {
    let target = Target::of(&state, &thread_id)?;
    Ok(blocking(move || {
        let wt = &target.worktree;
        let path = path.as_deref();
        Ok(djinio_git::worktree_diff(target.folder()?, &wt.base_branch, &wt.base_commit, path, DIFF_MAX_BYTES)?)
    })
    .await?)
}

/// Commits everything in the worktree. Returns the commit's short id.
#[tauri::command]
pub async fn worktree_commit(state: State<'_, AppState>, thread_id: String, message: String) -> CmdResult<String> {
    let _claim = claim(&thread_id)?;
    refuse_while_running(&state, &thread_id)?;
    let target = Target::of(&state, &thread_id)?;
    Ok(blocking(move || Ok(djinio_git::commit_all(target.folder()?, &message)?)).await?)
}

/// Merges the thread's branch into its base branch, in the user's checkout.
#[tauri::command]
pub async fn worktree_merge(state: State<'_, AppState>, thread_id: String) -> CmdResult<MergeOutcome> {
    let _claim = claim(&thread_id)?;
    refuse_while_running(&state, &thread_id)?;
    let target = Target::of(&state, &thread_id)?;
    Ok(blocking(move || {
        let wt = &target.worktree;
        let message = merge_message(&wt.branch, &wt.base_branch, &target.title);
        let checkout = target.checkout()?;
        Ok(djinio_git::merge_worktree(&checkout, target.folder()?, &wt.branch, &wt.base_branch, &message)?)
    })
    .await?)
}

/// Removes the thread's worktree, and its branch when `delete_branch`. Two things can be
/// lost, and the user agrees to each on its own: files not committed
/// (`discard_uncommitted`), and commits of the branch not merged into the base
/// (`discard_commits`). Both are read again here, whatever the UI last showed: what the
/// user has not agreed to lose refuses the removal before anything is touched.
#[tauri::command]
pub async fn worktree_remove(
    app: AppHandle,
    state: State<'_, AppState>,
    thread_id: String,
    delete_branch: bool,
    discard_uncommitted: bool,
    discard_commits: bool,
) -> CmdResult<ThreadSummary> {
    let _claim = claim(&thread_id)?;
    refuse_while_running(&state, &thread_id)?;
    let target = Target::of(&state, &thread_id)?;
    let removal = Removal { delete_branch, discard_uncommitted, discard_commits };
    // A server at work there would hold on to the folder.
    state.background.close(&background::teller(&app), &thread_id).await;
    let leftover = blocking(move || target.remove(removal)).await?;

    let summary = {
        let mut store = state.store();
        let thread = store.thread_mut(&thread_id)?;
        thread.worktree = None;
        thread.touch();
        let summary = thread.summary();
        store.save()?;
        summary
    };
    events::emit(&app, ThreadEvent::Updated { thread: summary.clone() });
    // The thread is free of its worktree: what could not be finished is only told.
    leftover?;
    Ok(summary)
}

/// Opens the project's folder inside the worktree in the editor.
#[tauri::command]
pub fn worktree_open_in_editor(state: State<'_, AppState>, thread_id: String) -> CmdResult<()> {
    let target = Target::of(&state, &thread_id)?;
    target.folder()?;
    Ok(commands::open_path_in_editor(&target.worktree.project_dir())?)
}

/// For `delete_thread`, when the user chose to remove the worktree with the thread:
/// the folder goes, uncommitted changes included (the UI reads the state right before,
/// and warns); the branch goes only once merged, so committed work is never lost with a
/// thread.
pub async fn remove_with_thread(state: &AppState, thread_id: &str) -> anyhow::Result<()> {
    let _claim = claim(thread_id)?;
    let target = match Target::of(state, thread_id) {
        Ok(target) => target,
        Err(_) => return Ok(()), // no worktree (or no thread: deleting it says so)
    };
    blocking(move || {
        let merged = target.repository()?.is_some_and(|repo| target.unmerged(&repo).is_ok_and(|commits| commits == 0));
        let removal = Removal { delete_branch: merged, discard_uncommitted: true, discard_commits: false };
        if let Err(error) = target.remove(removal)? {
            // Not worth keeping the thread for.
            eprintln!("djinio: worktree removed with its thread: {error:#}");
        }
        Ok(())
    })
    .await
}

// --- Startup ----------------------------------------------------------------

/// A worktree git should forget: its repository, and the folder it had.
pub type Vanished = (PathBuf, PathBuf);

/// Threads whose worktree folder is gone (deleted by hand, disk cleaned up) lose it.
/// Returns those worktrees, for git to forget them too.
pub fn forget_vanished(store: &mut Store) -> anyhow::Result<Vec<Vanished>> {
    let data = store.data();
    let gone_ids: Vec<(String, Option<Vanished>)> = data
        .threads
        .iter()
        .filter_map(|thread| {
            let folder = &thread.worktree.as_ref().filter(|wt| gone(&wt.path))?.path;
            let project = thread.project_id.as_deref().and_then(|id| store.project(id));
            Some((thread.id.clone(), project.map(|project| (project.path.clone(), folder.clone()))))
        })
        .collect();
    if gone_ids.is_empty() {
        return Ok(Vec::new());
    }
    for (id, _) in &gone_ids {
        // Not `touch`ed: nothing happened in the thread, it keeps its place in the list.
        store.thread_mut(id)?.worktree = None;
    }
    store.save()?;
    Ok(gone_ids.into_iter().filter_map(|(_, vanished)| vanished).collect())
}

/// Drops git's record of these worktrees (and only these), off the startup path.
pub fn prune_in_background(vanished: Vec<Vanished>) {
    if vanished.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        for (repo, folder) in vanished.iter().filter(|(repo, _)| repo.is_dir()) {
            if let Err(error) = djinio_git::forget_worktree(repo, folder) {
                eprintln!("djinio: worktree not forgotten in {}: {error}", repo.display());
            }
        }
    });
}

// --- Helpers ----------------------------------------------------------------

/// A thread's worktree, copied out of the store so no lock is held while git runs.
struct Target {
    worktree: Worktree,
    title: String,
    /// The project's folder: the user's checkout, where merges happen.
    project: Option<PathBuf>,
}

/// How far a removal may go.
#[derive(Debug, Clone, Copy)]
struct Removal {
    delete_branch: bool,
    /// The user agreed to lose the files not committed.
    discard_uncommitted: bool,
    /// The user agreed to lose the branch's commits the base does not have.
    discard_commits: bool,
}

impl Target {
    fn of(state: &AppState, thread_id: &str) -> anyhow::Result<Self> {
        let store = state.store();
        let thread = store.thread(thread_id)?;
        let worktree = thread.worktree.clone().ok_or_else(|| {
            anyhow!(pick("This conversation has no worktree.", "Cette conversation n'a pas de worktree.", "Esta conversación no tiene worktree."))
        })?;
        let project = thread.project_id.as_deref().and_then(|id| store.project(id)).map(|p| p.path.clone());
        Ok(Self { worktree, title: thread.title.clone(), project })
    }

    /// The worktree's root, refused when the folder is gone or no longer a checkout (git
    /// would then look for a repository in the folders above, and work on that one).
    fn folder(&self) -> anyhow::Result<&Path> {
        let path = &self.worktree.path;
        if gone(path) || !djinio_git::is_checkout(path) {
            let shown = path.display();
            return Err(anyhow!(tr!(
                "The worktree's folder is gone or incomplete ({shown}): remove the worktree to clean up.",
                "Le dossier du worktree a disparu ou est incomplet ({shown}) : supprimez le worktree pour faire le ménage.",
                "La carpeta del worktree ha desaparecido o está incompleta ({shown}): elimina el worktree para limpiar.",
            )));
        }
        Ok(path)
    }

    /// The user's checkout: the project's folder, or, when the project was removed
    /// from Djinio, the main checkout of the worktree's repository.
    fn checkout(&self) -> anyhow::Result<PathBuf> {
        match &self.project {
            Some(path) if path.is_dir() => Ok(path.clone()),
            _ => Ok(djinio_git::main_checkout(self.folder()?)?),
        }
    }

    /// The repository to clean, `None` when it cannot be found any more (the project's
    /// folder was moved, renamed or deleted).
    fn repository(&self) -> anyhow::Result<Option<PathBuf>> {
        Ok(djinio_git::repository_of(&self.worktree.path, self.project.as_deref())?)
    }

    /// Commits of the thread's branch the base branch does not have.
    fn unmerged(&self, repo: &Path) -> anyhow::Result<u64> {
        let wt = &self.worktree;
        Ok(djinio_git::unmerged_commits(repo, &wt.branch, &wt.base_branch, &wt.base_commit)?)
    }

    /// Removes the worktree, and its branch if asked. An error means nothing was touched;
    /// the inner one, that the worktree is gone but something could not be finished.
    fn remove(&self, removal: Removal) -> anyhow::Result<anyhow::Result<()>> {
        let wt = &self.worktree;
        let repo = self.repository()?;
        if let Some(repo) = &repo
            && removal.delete_branch
            && !removal.discard_commits
            && self.unmerged(repo)? > 0
        {
            return Err(GitError::BranchNotMerged { branch: wt.branch.clone(), base: wt.base_branch.clone() }.into());
        }
        let removed = djinio_git::remove_worktree(repo.as_deref(), &wt.path, removal.discard_uncommitted)?;

        // From here on the worktree is gone: a problem must not keep it on the thread.
        if removal.delete_branch {
            let branch = &wt.branch;
            let deleted = match &repo {
                Some(repo) => {
                    let (base, start) = (&wt.base_branch, &wt.base_commit);
                    djinio_git::delete_branch(repo, branch, base, start, removal.discard_commits).map_err(Into::into)
                }
                None => Err(anyhow!(tr!(
                    "The worktree is removed. Its repository is no longer where it was, so the branch {branch} is still in it.",
                    "Le worktree est supprimé. Son dépôt n'est plus à sa place : la branche {branch} y est toujours.",
                    "El worktree se ha eliminado. Su repositorio ya no está donde estaba: la rama {branch} sigue en él.",
                ))),
            };
            if deleted.is_err() {
                return Ok(deleted);
            }
        }
        if removed == Removed::FilesInUse {
            let shown = wt.path.display();
            return Ok(Err(anyhow!(tr!(
                "The worktree is removed, but a program still has some of its files open: close it, then delete the folder {shown}.",
                "Le worktree est supprimé, mais un programme garde certains de ses fichiers ouverts : fermez-le, puis supprimez le dossier {shown}.",
                "El worktree se ha eliminado, pero un programa mantiene abiertos algunos de sus archivos: ciérralo y luego elimina la carpeta {shown}.",
            ))));
        }
        Ok(Ok(()))
    }
}

/// Where a thread's worktree goes: `<folder>/<name>`, or `<name>-2`, `-3`… when files an
/// earlier worktree could not delete (see [`Removed::FilesInUse`]) are still there.
fn free_folder(folder: &Path, name: &str) -> PathBuf {
    let occupied = |path: &Path| fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_some());
    let first = folder.join(name);
    if !occupied(&first) {
        return first;
    }
    (2..100).map(|n| folder.join(format!("{name}-{n}"))).find(|path| !occupied(path)).unwrap_or(first)
}

/// Only a folder certainly missing counts as gone, not one that cannot be read right now.
fn gone(path: &Path) -> bool {
    matches!(fs::symlink_metadata(path), Err(error) if error.kind() == io::ErrorKind::NotFound)
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> anyhow::Result<T> + Send + 'static) -> anyhow::Result<T> {
    tauri::async_runtime::spawn_blocking(f).await?
}

/// Threads with a worktree action in progress: two clicks must not make two worktrees.
static BUSY: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Keeps a thread's worktree to one action (or one message being sent) while it lives.
#[must_use = "the thread is free again as soon as the claim is dropped"]
pub(crate) struct Claim(String);

impl Drop for Claim {
    fn drop(&mut self) {
        busy().retain(|id| *id != self.0);
    }
}

fn busy() -> std::sync::MutexGuard<'static, Vec<String>> {
    BUSY.lock().unwrap_or_else(|e| e.into_inner())
}

fn try_claim(thread_id: &str) -> Option<Claim> {
    let mut busy = busy();
    if busy.iter().any(|id| id == thread_id) {
        return None;
    }
    busy.push(thread_id.to_owned());
    Some(Claim(thread_id.to_owned()))
}

fn claim(thread_id: &str) -> anyhow::Result<Claim> {
    try_claim(thread_id).ok_or_else(|| {
        anyhow!(pick(
            "Another worktree action is in progress in this conversation.",
            "Une autre action sur le worktree est en cours dans cette conversation.",
            "Ya hay otra acción sobre el worktree en curso en esta conversación.",
        ))
    })
}

/// For `send_message`: refused while the thread's worktree is being created, merged or
/// removed, as the model would work in the wrong folder (the user's own checkout, before
/// the worktree is ready). Take it before looking up the thread's folder, and keep it
/// until the answer is in `AppState::runs`: worktree actions then see it and wait.
pub(crate) fn claim_for_answer(thread_id: &str) -> anyhow::Result<Claim> {
    try_claim(thread_id).ok_or_else(|| {
        anyhow!(pick(
            "This conversation's worktree is being prepared or changed: send your message once that is done.",
            "Le worktree de cette conversation est en cours de préparation ou de modification : envoyez votre message une fois que c'est terminé.",
            "El worktree de esta conversación se está preparando o modificando: envía tu mensaje cuando termine.",
        ))
    })
}

fn refuse_while_running(state: &AppState, thread_id: &str) -> anyhow::Result<()> {
    if state.runs().contains_key(thread_id) {
        return Err(anyhow!(pick(
            "Wait for the answer to finish: the worktree can't change while the model works in it.",
            "Attendez la fin de la réponse : le worktree ne peut pas changer pendant que le modèle y travaille.",
            "Espera a que termine la respuesta: el worktree no puede cambiar mientras el modelo trabaja en él.",
        )));
    }
    Ok(())
}

/// `djinio/<the title in plain ASCII, at most 40 characters>-<the thread id's first 6 characters>`.
fn branch_name(title: &str, thread_id: &str) -> String {
    let mut slug = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if let Some(plain) = ascii_of(c) {
            slug.push_str(plain);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let mut slug = slug.trim_matches('-').to_owned();
    slug.truncate(SLUG_MAX); // ASCII only: a byte is a character
    let slug = slug.trim_end_matches('-');
    let slug = if slug.is_empty() { "thread" } else { slug };
    let id: String = thread_id.chars().filter(char::is_ascii_alphanumeric).take(6).collect();
    format!("djinio/{slug}-{id}")
}

/// Latin letters with accents, as the plain letters a branch name can hold.
fn ascii_of(c: char) -> Option<&'static str> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => "a",
        'æ' => "ae",
        'ç' | 'ć' | 'č' => "c",
        'ď' | 'đ' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => "e",
        'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' => "i",
        'ł' => "l",
        'ñ' | 'ń' | 'ň' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => "o",
        'œ' => "oe",
        'ŕ' | 'ř' => "r",
        'ś' | 'š' | 'ş' => "s",
        'ß' => "ss",
        'ť' | 'ţ' => "t",
        'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => "u",
        'ý' | 'ÿ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        _ => return None,
    })
}

/// The wanted name, or the same with `-2`, `-3`… when a branch already has it.
fn unique_branch(repo: &Path, wanted: &str) -> anyhow::Result<String> {
    for n in 1..100 {
        let name = if n == 1 { wanted.to_owned() } else { format!("{wanted}-{n}") };
        if !djinio_git::branch_exists(repo, &name)? {
            return Ok(name);
        }
    }
    Err(anyhow!(tr!(
        "Every branch name tried for this conversation is taken ({wanted}…).",
        "Tous les noms de branche essayés pour cette conversation sont pris ({wanted}…).",
        "Todos los nombres de rama probados para esta conversación están ocupados ({wanted}…).",
    )))
}

/// Git's usual merge subject, then where the work comes from. In English, like the
/// rest of the repository's history, whatever the UI language.
fn merge_message(branch: &str, base: &str, title: &str) -> String {
    let mut message = format!("Merge branch '{branch}' into {base}");
    if !title.trim().is_empty() {
        message.push_str(&format!("\n\nDjinio thread: {}", title.trim()));
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branch_names_are_plain_short_and_unique_per_thread() {
        let id = "3f2a9c1e-0000-4000-8000-000000000000";
        assert_eq!(branch_name("Fix the login bug", id), "djinio/fix-the-login-bug-3f2a9c");
        assert_eq!(branch_name("Corrige l'écran « Paramètres » !", id), "djinio/corrige-l-ecran-parametres-3f2a9c");
        assert_eq!(branch_name("Straße, Œuvre & ñandú", id), "djinio/strasse-oeuvre-nandu-3f2a9c");
        assert_eq!(branch_name("", id), "djinio/thread-3f2a9c");
        assert_eq!(branch_name("修复登录", id), "djinio/thread-3f2a9c");
        let long = branch_name(&"word ".repeat(30), id);
        let slug = long.strip_prefix("djinio/").unwrap().strip_suffix("-3f2a9c").unwrap();
        assert!(slug.len() <= SLUG_MAX && !slug.ends_with('-'), "{long}");
    }

    #[test]
    fn merge_messages_say_where_the_work_comes_from() {
        assert_eq!(
            merge_message("djinio/fix-abc123", "main", " Fix the login bug "),
            "Merge branch 'djinio/fix-abc123' into main\n\nDjinio thread: Fix the login bug"
        );
        assert_eq!(merge_message("djinio/x", "dev", ""), "Merge branch 'djinio/x' into dev");
    }

    #[test]
    fn settings_default_to_off_and_round_trip() {
        let dir = std::env::temp_dir().join(format!("djinio-wt-settings-{}", djinio_core::new_id()));
        assert_eq!(load_settings(&dir), WorktreeSettings::default());
        assert!(!WorktreeSettings::default().auto);
        fs::create_dir_all(&dir).unwrap();
        fs::write(settings_file(&dir), r#"{ "auto": true }"#).unwrap();
        assert!(load_settings(&dir).auto);
        assert_eq!(serde_json::to_value(WorktreeSettings { auto: true }).unwrap(), serde_json::json!({ "auto": true }));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_second_action_on_the_same_thread_is_refused_until_the_first_ends() {
        let first = claim("thread-a").unwrap();
        assert!(claim("thread-a").is_err());
        let other = claim("thread-b").unwrap();
        drop(first);
        drop(claim("thread-a").unwrap());
        drop(other);
    }

    #[test]
    fn a_message_and_a_worktree_action_exclude_each_other() {
        let action = claim("thread-c").unwrap();
        let refused = claim_for_answer("thread-c").err().unwrap().to_string();
        assert!(refused.contains("send your message once that is done"), "{refused}");
        drop(action);
        let sending = claim_for_answer("thread-c").unwrap();
        assert!(claim("thread-c").is_err());
        drop(sending);
        drop(claim("thread-c").unwrap());
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let settings = ["-c", "user.name=test", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false"];
        let output = std::process::Command::new("git").arg("-C").arg(dir).args(settings).args(args).output().unwrap();
        assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    /// A throwaway repository on `main`, and a thread's worktree of it.
    fn sandbox(name: &str) -> (PathBuf, Target) {
        let root = std::env::temp_dir().join(format!("djinio-wt-{name}-{}", djinio_core::new_id()));
        let repo = root.join("repo");
        fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        fs::write(repo.join("a.txt"), "one\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "init"]);
        let path = free_folder(&root.join("worktrees"), "thread");
        let created = djinio_git::add_worktree(&repo, "djinio/x", &path).unwrap();
        let worktree = Worktree {
            path,
            branch: "djinio/x".into(),
            base_branch: created.base_branch,
            base_commit: created.base_commit,
            subdir: created.subdir,
            created_at: 0,
        };
        (root, Target { worktree, title: String::new(), project: Some(repo) })
    }

    const CAREFUL: Removal = Removal { delete_branch: true, discard_uncommitted: false, discard_commits: false };

    #[test]
    fn agreeing_to_lose_files_is_not_agreeing_to_lose_commits() {
        let (root, target) = sandbox("consents");
        let folder = target.worktree.path.clone();
        let repo = target.project.clone().unwrap();
        fs::write(folder.join("draft.txt"), "d\n").unwrap();
        assert!(target.remove(CAREFUL).is_err(), "files not committed");

        // The user saw the file in Djinio, then committed it from their editor, and
        // confirms the removal they had been shown: "1 file will be lost".
        git(&folder, &["add", "."]);
        git(&folder, &["commit", "-q", "-m", "From the editor"]);
        let refused = target.remove(Removal { discard_uncommitted: true, ..CAREFUL }).unwrap_err();
        assert!(matches!(refused.downcast_ref(), Some(GitError::BranchNotMerged { .. })), "{refused:#}");
        assert!(folder.join("draft.txt").exists(), "nothing was touched");

        // The same the other way round, with the worktree moved to another branch.
        git(&folder, &["switch", "-q", "-c", "elsewhere", "main"]);
        fs::write(folder.join("new.txt"), "n\n").unwrap();
        let refused = target.remove(Removal { discard_commits: true, ..CAREFUL }).unwrap_err();
        assert!(matches!(refused.downcast_ref(), Some(GitError::WorktreeHasChanges)), "{refused:#}");
        assert!(folder.join("new.txt").exists());
        assert!(target.remove(Removal { discard_uncommitted: true, ..CAREFUL }).is_err(), "the thread's own branch counts");
        assert_eq!(git(&repo, &["branch", "--list", "djinio/x"]), "djinio/x");

        // Keeping the branch loses no commit: no consent needed for those.
        let keep = Removal { delete_branch: false, discard_uncommitted: true, discard_commits: false };
        target.remove(keep).unwrap().unwrap();
        assert!(gone(&folder));
        assert_eq!(git(&repo, &["branch", "--list", "djinio/x"]), "djinio/x");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_worktree_can_be_removed_after_its_project_was_renamed() {
        let (root, target) = sandbox("renamed");
        let folder = target.worktree.path.clone();
        fs::rename(target.project.as_ref().unwrap(), root.join("renamed")).unwrap();

        let refused = target.remove(CAREFUL).unwrap_err();
        assert!(matches!(refused.downcast_ref(), Some(GitError::WorktreeUnreadable)), "{refused:#}");
        assert!(folder.join("a.txt").exists());
        let told = target.remove(Removal { discard_uncommitted: true, ..CAREFUL }).unwrap().unwrap_err();
        assert!(told.to_string().contains("the branch djinio/x is still in it"), "{told}");
        assert!(gone(&folder));
        assert!(djinio_git::branch_exists(&root.join("renamed"), "djinio/x").unwrap());
        // Without the branch, there is nothing to tell. A folder already gone is no obstacle.
        target.remove(Removal { delete_branch: false, ..CAREFUL }).unwrap().unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_git_no_longer_knows_is_not_worked_in() {
        let (root, target) = sandbox("incomplete");
        assert!(target.folder().is_ok());
        fs::remove_file(target.worktree.path.join(".git")).unwrap();
        let refused = target.folder().unwrap_err().to_string();
        assert!(refused.contains("gone or incomplete"), "{refused}");
        // What an earlier worktree left behind does not take the place of the next one.
        let folder = root.join("worktrees");
        assert_eq!(free_folder(&folder, "thread"), folder.join("thread-2"));
        assert_eq!(free_folder(&folder, "other"), folder.join("other"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn worktrees_whose_folder_vanished_are_forgotten() {
        let dir = std::env::temp_dir().join(format!("djinio-wt-vanished-{}", djinio_core::new_id()));
        fs::create_dir_all(dir.join("kept")).unwrap();
        let mut store = Store::open(dir.join("state.json")).unwrap();
        let project = store.add_project(dir.clone()).unwrap();
        let worktree = |path: PathBuf| Worktree {
            path,
            branch: "djinio/x-abc123".into(),
            base_branch: "main".into(),
            base_commit: "0123".into(),
            subdir: String::new(),
            created_at: 0,
        };
        let vanished = store.create_thread(Some(project.id.clone()), None).unwrap();
        let kept = store.create_thread(Some(project.id.clone()), None).unwrap();
        let plain = store.create_thread(None, None).unwrap();
        store.thread_mut(&vanished.id).unwrap().worktree = Some(worktree(dir.join("missing")));
        store.thread_mut(&kept.id).unwrap().worktree = Some(worktree(dir.join("kept")));
        let before = store.thread(&vanished.id).unwrap().updated_at;

        assert_eq!(forget_vanished(&mut store).unwrap(), vec![(dir.clone(), dir.join("missing"))]);
        let reopened = Store::open(dir.join("state.json")).unwrap();
        assert_eq!(reopened.thread(&vanished.id).unwrap().worktree, None, "saved");
        assert_eq!(reopened.thread(&vanished.id).unwrap().updated_at, before, "the thread keeps its place");
        assert!(reopened.thread(&kept.id).unwrap().worktree.is_some());
        assert!(reopened.thread(&plain.id).unwrap().worktree.is_none());
        assert_eq!(forget_vanished(&mut store).unwrap(), Vec::<Vanished>::new());
        let _ = fs::remove_dir_all(&dir);
    }
}
