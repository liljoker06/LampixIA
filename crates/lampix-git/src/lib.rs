//! Git information for a project folder, read through the `git` command line
//! (the same binary the user already has configured), and the worktrees threads
//! work in (see [`worktree`]).

mod worktree;

use std::{
    fmt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use lampix_i18n::tr;
use serde::Serialize;

pub use worktree::{
    Diff, FileChange, FileKind, MergeOutcome, NewWorktree, Removed, WorktreeStatus, add_worktree,
    branch_exists, commit_all, delete_branch, forget_worktree, has_uncommitted, is_checkout,
    main_checkout, merge_worktree, remove_worktree, repository_of, unmerged_commits, worktree_diff,
    worktree_status,
};

/// Errors from git. Messages are shown to the user, in the language of the
/// moment they are displayed.
#[derive(Debug, thiserror::Error)]
pub enum GitError {
    Spawn(#[source] std::io::Error),
    Failed { args: String, stderr: String },
    Io { path: PathBuf, source: std::io::Error },
    NotARepo,
    /// `git init` was run, but nothing was committed: there is nothing to branch from.
    NoCommit,
    /// The checkout is on no branch, so there would be nothing to merge back into.
    Detached,
    TargetExists(PathBuf),
    /// A path from the UI that is not a plain relative path inside the worktree.
    BadPath(String),
    EmptyMessage,
    NothingToCommit,
    /// Merging needs the commits only: changes still lying in the worktree would be left out.
    WorktreeUncommitted,
    /// The user's checkout is not on the branch the thread started from.
    WrongBranch { expected: String, actual: String },
    /// The user's checkout has uncommitted changes to tracked files.
    CheckoutDirty { files: Vec<String> },
    /// The user has a merge of their own to finish in their checkout.
    MergeInProgress,
    /// Removing the worktree would lose changes the user has not agreed to discard.
    WorktreeHasChanges,
    /// Removing the worktree would lose commits made in its submodules and pushed nowhere.
    SubmodulesUnpushed { paths: Vec<String> },
    /// Git cannot read the worktree any more, so nobody can tell what removing it loses.
    WorktreeUnreadable,
    /// Deleting the branch would lose commits the user has not agreed to discard.
    BranchNotMerged { branch: String, base: String },
}

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Spawn(error) => tr!(
                "cannot run git (is it installed?): {error}",
                "impossible de lancer git (est-il installé ?) : {error}",
                "no se puede ejecutar git (¿está instalado?): {error}",
            ),
            Self::Failed { args, stderr } => {
                tr!("git {args} failed: {stderr}", "git {args} a échoué : {stderr}", "git {args} falló: {stderr}")
            }
            Self::Io { path, source } => {
                let path = path.display();
                tr!(
                    "cannot access {path}: {source}",
                    "accès impossible à {path} : {source}",
                    "no se puede acceder a {path}: {source}",
                )
            }
            Self::NotARepo => tr!(
                "This folder is not a git repository.",
                "Ce dossier n'est pas un dépôt git.",
                "Esta carpeta no es un repositorio git.",
            ),
            Self::NoCommit => tr!(
                "The repository has no commit yet: make a first commit, then create the worktree.",
                "Le dépôt n'a encore aucun commit : faites un premier commit, puis créez le worktree.",
                "El repositorio aún no tiene ningún commit: haz un primer commit y luego crea el worktree.",
            ),
            Self::Detached => tr!(
                "The project is not on a branch (detached HEAD): check out a branch first, so the work has a branch to be merged into.",
                "Le projet n'est sur aucune branche (HEAD détachée) : placez-vous d'abord sur une branche, pour que le travail ait une branche où être fusionné.",
                "El proyecto no está en ninguna rama (HEAD desacoplado): cambia primero a una rama, para que el trabajo tenga una rama donde fusionarse.",
            ),
            Self::TargetExists(path) => {
                let path = path.display();
                tr!(
                    "The folder {path} already exists and is not empty.",
                    "Le dossier {path} existe déjà et n'est pas vide.",
                    "La carpeta {path} ya existe y no está vacía.",
                )
            }
            Self::BadPath(path) => tr!(
                "“{path}” is not a file of the worktree.",
                "« {path} » n'est pas un fichier du worktree.",
                "«{path}» no es un archivo del worktree.",
            ),
            Self::EmptyMessage => tr!(
                "The commit message is empty.",
                "Le message du commit est vide.",
                "El mensaje del commit está vacío.",
            ),
            Self::NothingToCommit => tr!(
                "There is nothing to commit: the worktree has no changes.",
                "Rien à committer : le worktree n'a aucune modification.",
                "No hay nada que hacer commit: el worktree no tiene cambios.",
            ),
            Self::WorktreeUncommitted => tr!(
                "The worktree has changes that are not committed yet: commit them first, so the merge includes them.",
                "Le worktree a des modifications pas encore committées : committez-les d'abord, pour que la fusion les inclue.",
                "El worktree tiene cambios sin commit: haz commit primero, para que la fusión los incluya.",
            ),
            Self::WrongBranch { expected, actual } => tr!(
                "Your checkout is on “{actual}”, not on “{expected}”: switch it to {expected} to merge here, or merge the branch yourself.",
                "Votre copie de travail est sur « {actual} », pas sur « {expected} » : passez-la sur {expected} pour fusionner ici, ou fusionnez la branche vous-même.",
                "Tu copia de trabajo está en «{actual}», no en «{expected}»: cámbiala a {expected} para fusionar aquí, o fusiona la rama tú mismo.",
            ),
            Self::CheckoutDirty { files } => {
                let files = file_list(files);
                tr!(
                    "Your checkout has changes that are not committed ({files}): commit or stash them first, then merge.",
                    "Votre copie de travail a des modifications non committées ({files}) : committez-les ou mettez-les de côté (stash) d'abord, puis fusionnez.",
                    "Tu copia de trabajo tiene cambios sin commit ({files}): haz commit o guárdalos (stash) primero y luego fusiona.",
                )
            }
            Self::WorktreeHasChanges => tr!(
                "The worktree has changes that are not committed: confirm that they may be discarded to remove it.",
                "Le worktree a des modifications non committées : confirmez qu'elles peuvent être abandonnées pour le supprimer.",
                "El worktree tiene cambios sin commit: confirma que pueden descartarse para eliminarlo.",
            ),
            Self::MergeInProgress => tr!(
                "A merge is already in progress in your checkout: finish it (git commit) or undo it (git merge --abort) first.",
                "Une fusion est déjà en cours dans votre copie de travail : terminez-la (git commit) ou annulez-la (git merge --abort) d'abord.",
                "Ya hay una fusión en curso en tu copia de trabajo: termínala (git commit) o deshazla (git merge --abort) primero.",
            ),
            Self::SubmodulesUnpushed { paths } => {
                let paths = file_list(paths);
                tr!(
                    "The worktree's submodules have commits that exist nowhere else ({paths}): push them first, then remove the worktree.",
                    "Les sous-modules du worktree ont des commits qui n'existent nulle part ailleurs ({paths}) : poussez-les d'abord, puis supprimez le worktree.",
                    "Los submódulos del worktree tienen commits que no existen en ningún otro sitio ({paths}): súbelos primero y luego elimina el worktree.",
                )
            }
            Self::WorktreeUnreadable => tr!(
                "Git can't read this worktree any more, so it can't tell whether something would be lost: confirm that what is left in it may be deleted.",
                "Git ne peut plus lire ce worktree et ne peut donc pas dire si quelque chose serait perdu : confirmez que ce qu'il contient encore peut être supprimé.",
                "Git ya no puede leer este worktree y no puede decir si se perdería algo: confirma que lo que queda en él puede eliminarse.",
            ),
            Self::BranchNotMerged { branch, base } => tr!(
                "The branch {branch} has commits that are not merged into {base}: confirm that they may be lost to delete it.",
                "La branche {branch} a des commits non fusionnés dans {base} : confirmez qu'ils peuvent être perdus pour la supprimer.",
                "La rama {branch} tiene commits sin fusionar en {base}: confirma que pueden perderse para eliminarla.",
            ),
        };
        f.write_str(&text)
    }
}

/// A few file names for a sentence: the rest is counted, not listed.
fn file_list(files: &[String]) -> String {
    const SHOWN: usize = 5;
    let mut list = files.iter().take(SHOWN).map(String::as_str).collect::<Vec<_>>().join(", ");
    if files.len() > SHOWN {
        let more = files.len() - SHOWN;
        list.push_str(&tr!(" and {more} more", " et {more} autres", " y {more} más"));
    }
    list
}

type Result<T, E = GitError> = std::result::Result<T, E>;

/// State of a working tree, for the side panel.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoInfo {
    pub is_repo: bool,
    pub branch: Option<String>,
    /// Lines added / removed compared to HEAD (staged and unstaged).
    pub added: u64,
    pub removed: u64,
    /// Tracked files with changes.
    pub files: u64,
    /// New files git does not track yet (ignored files excluded).
    pub untracked: u64,
}

pub fn repo_info(dir: &Path) -> Result<RepoInfo> {
    if !is_work_tree(dir)? {
        return Ok(RepoInfo::default());
    }
    let (added, removed, files) = diff_stat(dir)?;
    let untracked = git(dir, &["ls-files", "--others", "--exclude-standard"])?
        .lines()
        .filter(|l| !l.is_empty())
        .count() as u64;
    Ok(RepoInfo { is_repo: true, branch: Some(current_branch(dir)?), added, removed, files, untracked })
}

pub fn current_branch(dir: &Path) -> Result<String> {
    // `symbolic-ref` also works on a branch with no commit yet.
    if let Ok(branch) = git(dir, &["symbolic-ref", "--quiet", "--short", "HEAD"]) {
        return Ok(branch.trim().to_owned());
    }
    let sha = git(dir, &["rev-parse", "--short", "HEAD"])?;
    let sha = sha.trim();
    Ok(tr!("detached HEAD ({sha})", "HEAD détachée ({sha})", "HEAD desacoplado ({sha})"))
}

/// Whether `dir` is inside a git working tree. A folder git does not know is a "no",
/// not an error; a git that cannot run is.
fn is_work_tree(dir: &Path) -> Result<bool> {
    match git(dir, &["rev-parse", "--is-inside-work-tree"]) {
        Ok(out) => Ok(out.trim() == "true"),
        Err(GitError::Failed { .. }) => Ok(false),
        Err(e) => Err(e),
    }
}

fn diff_stat(dir: &Path) -> Result<(u64, u64, u64)> {
    let has_head = git(dir, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_ok();
    let numstat = if has_head {
        git(dir, &["diff", "--no-ext-diff", "--numstat", "HEAD"])?
    } else {
        // No commit yet: staged changes plus unstaged ones.
        git(dir, &["diff", "--no-ext-diff", "--numstat", "--cached"])?
            + &git(dir, &["diff", "--no-ext-diff", "--numstat"])?
    };
    Ok(parse_numstat(&numstat))
}

/// Sums `git diff --numstat` output; binary files count as changed with no lines.
fn parse_numstat(output: &str) -> (u64, u64, u64) {
    output.lines().filter(|l| !l.trim().is_empty()).fold((0, 0, 0), |(a, r, f), line| {
        let mut cols = line.split('\t');
        let added = cols.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        let removed = cols.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        (a + added, r + removed, f + 1)
    })
}

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(dir).args(["-c", "core.quotepath=off"]);
    // Worktrees live deep in the app data folder: without this, Git for Windows stops
    // at 260 characters. Other systems have no such limit and ignore the key.
    #[cfg(windows)]
    cmd.args(["-c", "core.longpaths=true"]);
    cmd.args(args);
    // Read-only queries must not take the index lock the user's own git needs.
    cmd.env("GIT_OPTIONAL_LOCKS", "0");
    // There is no console to answer in: nothing may wait for a password or an editor
    // (`:` is git's own "no editor").
    cmd.env("GIT_TERMINAL_PROMPT", "0").env("GIT_EDITOR", ":").stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Runs git, whatever its exit code.
fn run(dir: &Path, args: &[&str]) -> Result<Output> {
    command(dir, args).output().map_err(GitError::Spawn)
}

fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let output = run(dir, args)?;
    if !output.status.success() {
        return Err(failed(args, &output.stderr));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// For the commands whose exit code is the answer: 0 is yes, 1 is no.
fn git_test(dir: &Path, args: &[&str]) -> Result<bool> {
    let output = run(dir, args)?;
    match output.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(failed(args, &output.stderr)),
    }
}

/// The error names the command, not its arguments: those can be a whole commit
/// message or a long path.
fn failed(args: &[&str], stderr: &[u8]) -> GitError {
    let name: Vec<&str> = args.iter().copied().take_while(|a| !a.starts_with('-')).take(2).collect();
    GitError::Failed { args: name.join(" "), stderr: String::from_utf8_lossy(stderr).trim().to_owned() }
}

#[cfg(test)]
mod tests {
    use std::{fs, path::PathBuf};

    use super::*;

    struct TempRepo(PathBuf);

    impl TempRepo {
        fn new(name: &str) -> Self {
            let unique = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!("lampix-git-{name}-{unique}"));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn run(&self, args: &[&str]) {
            let identity = ["-c", "user.name=test", "-c", "user.email=test@example.invalid"];
            let status = Command::new("git")
                .arg("-C")
                .arg(&self.0)
                .args(identity)
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .output()
                .unwrap();
            assert!(status.status.success(), "{:?}", String::from_utf8_lossy(&status.stderr));
        }
    }

    impl Drop for TempRepo {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn parses_numstat_including_binaries() {
        assert_eq!(parse_numstat("3\t1\ta.rs\n-\t-\tlogo.png\n10\t0\tb.rs\n"), (13, 1, 3));
        assert_eq!(parse_numstat(""), (0, 0, 0));
    }

    #[test]
    fn reports_branch_and_changes() {
        let repo = TempRepo::new("changes");
        repo.run(&["init", "-q", "-b", "trunk"]);
        fs::write(repo.0.join("a.txt"), "one\ntwo\n").unwrap();
        repo.run(&["add", "."]);
        repo.run(&["commit", "-q", "-m", "init"]);

        fs::write(repo.0.join("a.txt"), "one\nthree\nfour\n").unwrap();
        fs::write(repo.0.join("new.txt"), "x").unwrap();

        let info = repo_info(&repo.0).unwrap();
        assert!(info.is_repo);
        assert_eq!(info.branch.as_deref(), Some("trunk"));
        assert_eq!((info.added, info.removed, info.files, info.untracked), (2, 1, 1, 1));
    }

    #[test]
    fn names_a_detached_head_and_explains_failures() {
        let repo = TempRepo::new("detached");
        repo.run(&["init", "-q", "-b", "main"]);
        fs::write(repo.0.join("a.txt"), "1\n").unwrap();
        repo.run(&["add", "."]);
        repo.run(&["commit", "-q", "-m", "init"]);
        repo.run(&["checkout", "-q", "--detach"]);

        let branch = current_branch(&repo.0).unwrap();
        assert!(branch.starts_with("detached HEAD ("), "{branch}");
        let fr = lampix_i18n::with_lang(lampix_i18n::Lang::Fr, || current_branch(&repo.0).unwrap());
        assert!(fr.starts_with("HEAD détachée ("), "{fr}");

        let error = git(&repo.0, &["no-such-command"]).unwrap_err();
        assert!(error.to_string().starts_with("git no-such-command failed: "), "{error}");
    }

    #[test]
    fn handles_a_repo_without_commits() {
        let repo = TempRepo::new("empty");
        repo.run(&["init", "-q", "-b", "main"]);
        fs::write(repo.0.join("a.txt"), "1\n2\n").unwrap();
        repo.run(&["add", "."]);

        let info = repo_info(&repo.0).unwrap();
        assert_eq!(info.branch.as_deref(), Some("main"));
        assert_eq!((info.added, info.files), (2, 1));
    }

    #[test]
    fn error_messages_name_the_command_not_its_arguments() {
        let error = failed(&["commit", "--quiet", "-m", "a long message"], b"fatal: no\n");
        assert_eq!(error.to_string(), "git commit failed: fatal: no");
        let error = failed(&["worktree", "add", "-b", "x", "/some/path"], b"");
        assert!(error.to_string().starts_with("git worktree add failed"), "{error}");
        let many: Vec<String> = (1..=7).map(|i| format!("f{i}")).collect();
        assert_eq!(file_list(&many), "f1, f2, f3, f4, f5 and 2 more");
    }
}
