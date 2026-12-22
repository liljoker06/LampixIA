//! A checkout of its own for each thread (`git worktree`), on a new branch, so the
//! model's edits stay apart from the user's checkout until the user merges them.
//!
//! Changes are measured against the *base*: where the thread's branch and the
//! branch the user started from last met (see [`diff_base`]).

use std::{
    collections::BTreeMap,
    fmt::Write as _,
    fs,
    io::{self, Read},
    path::{Component, Path, PathBuf},
    process::Stdio,
};

use serde::Serialize;

use crate::{GitError, Result, command, current_branch, failed, git, git_test, is_work_tree, run};

/// Files bigger than this are not read to count or show their lines.
const MAX_TEXT: u64 = 16 * 1024 * 1024;

/// What [`add_worktree`] started from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewWorktree {
    /// The branch the user's checkout was on: the one the work is merged back into.
    pub base_branch: String,
    /// The full id of the commit the new branch starts from.
    pub base_commit: String,
    /// Where the given folder sits in the repository: "" at its root, else e.g.
    /// "apps/web" (a project can be a subfolder of a bigger repository).
    pub subdir: String,
}

/// Creates a worktree at `target` on a new `branch`, starting from the commit the
/// checkout at `repo` is on. Refuses a folder that is not a repository, has no
/// commit yet, or is on no branch (there would be nothing to merge back into).
pub fn add_worktree(repo: &Path, branch: &str, target: &Path) -> Result<NewWorktree> {
    if !is_work_tree(repo)? {
        return Err(GitError::NotARepo);
    }
    if !git_test(repo, &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"])? {
        return Err(GitError::NoCommit);
    }
    let base_branch = branch_of(repo)?.ok_or(GitError::Detached)?;
    let base_commit = git(repo, &["rev-parse", "HEAD"])?.trim().to_owned();
    let subdir = git(repo, &["rev-parse", "--show-prefix"])?.trim().trim_end_matches('/').to_owned();
    if fs::read_dir(target).is_ok_and(|mut entries| entries.next().is_some()) {
        return Err(GitError::TargetExists(target.to_owned()));
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|source| GitError::Io { path: parent.to_owned(), source })?;
    }
    // From the commit rather than `HEAD`: the branch starts exactly where recorded,
    // even if the user commits in the meantime.
    git(repo, &["worktree", "add", "-b", branch, &target.to_string_lossy(), &base_commit])?;
    Ok(NewWorktree { base_branch, base_commit, subdir })
}

pub fn branch_exists(repo: &Path, name: &str) -> Result<bool> {
    git_test(repo, &["show-ref", "--verify", "--quiet", &format!("refs/heads/{name}")])
}

/// The branch a checkout is on, `None` on a detached HEAD.
fn branch_of(dir: &Path) -> Result<Option<String>> {
    let output = run(dir, &["symbolic-ref", "--quiet", "--short", "HEAD"])?;
    Ok(output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FileKind {
    Added,
    Modified,
    Deleted,
}

/// A file that differs from the base.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    /// Relative to the worktree's root, with `/` separators.
    pub path: String,
    /// Compared with the base.
    pub kind: FileKind,
    /// Lines added and removed since the base; `None` for a binary (or huge) file.
    pub added: Option<u64>,
    pub removed: Option<u64>,
    /// Changes not committed yet: in the index, in the file only, or a file new to git.
    pub staged: bool,
    pub unstaged: bool,
    pub untracked: bool,
}

impl FileChange {
    fn new(path: &str, kind: FileKind) -> Self {
        Self {
            path: path.to_owned(),
            kind,
            added: Some(0),
            removed: Some(0),
            staged: false,
            unstaged: false,
            untracked: false,
        }
    }

    pub fn uncommitted(&self) -> bool {
        self.staged || self.unstaged || self.untracked
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeStatus {
    /// The branch the worktree is on, normally the thread's own.
    pub branch: String,
    /// Every file that differs from the base, committed or not, sorted by path.
    pub files: Vec<FileChange>,
    pub added: u64,
    pub removed: u64,
    /// Files with changes not committed yet.
    pub uncommitted: u64,
    /// Commits of the worktree's current branch the base branch does not have yet.
    pub ahead: u64,
    /// Commits the base branch got since the two last met (a merge may then conflict).
    pub behind: u64,
    /// Commits of the thread's own branch the base branch does not have: what deleting
    /// that branch loses. Differs from `ahead` when the user switched the worktree to
    /// another branch.
    pub unmerged: u64,
}

/// `branch` is the thread's own, whatever branch the worktree is on now.
pub fn worktree_status(
    worktree: &Path,
    branch: &str,
    base_branch: &str,
    base_commit: &str,
) -> Result<WorktreeStatus> {
    let base = diff_base(worktree, base_branch, base_commit)?;
    let mut files = BTreeMap::new();

    let kinds = git(worktree, &["diff", "--no-ext-diff", "--no-renames", "--name-status", "-z", &base])?;
    let mut fields = kinds.split('\0');
    while let (Some(status), Some(path)) = (fields.next(), fields.next()) {
        let kind = match status.as_bytes().first() {
            Some(b'A') => FileKind::Added,
            Some(b'D') => FileKind::Deleted,
            _ => FileKind::Modified,
        };
        files.insert(path.to_owned(), FileChange::new(path, kind));
    }

    let numstat = git(worktree, &["diff", "--no-ext-diff", "--no-renames", "--numstat", "-z", &base])?;
    for record in numstat.split('\0').filter(|r| !r.is_empty()) {
        let mut cols = record.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) = (cols.next(), cols.next(), cols.next()) else {
            continue;
        };
        let file = files.entry(path.to_owned()).or_insert_with(|| FileChange::new(path, FileKind::Modified));
        // A binary file reads "-": no line counts.
        file.added = added.parse().ok();
        file.removed = removed.parse().ok();
    }

    // What is not committed yet. A file may show here and not above when it was
    // changed, then put back as it was in the base.
    let args =
        ["status", "--porcelain=v1", "-z", "--no-renames", "--untracked-files=all", "--ignore-submodules=none"];
    let status = git(worktree, &args)?;
    for record in status.split('\0') {
        // "XY path": X is the index, Y the file itself, "??" a file git does not track.
        let (Some(path), &[x, y, ..]) = (record.get(3..), record.as_bytes()) else {
            continue;
        };
        if path.is_empty() {
            continue;
        }
        let file = files.entry(path.to_owned()).or_insert_with(|| FileChange::new(path, FileKind::Modified));
        if x == b'?' {
            // `git diff` leaves untracked files out: count their lines as git would.
            let lines = read_text(&worktree.join(path)).map(|text| line_count(&text));
            file.kind = FileKind::Added;
            file.added = lines;
            file.removed = lines.map(|_| 0);
            file.untracked = true;
        } else {
            file.staged = x != b' ';
            file.unstaged = y != b' ';
        }
    }

    let files: Vec<FileChange> = files.into_values().collect();
    let base_ref = format!("refs/heads/{base_branch}");
    let has_base = branch_exists(worktree, base_branch)?;
    let ahead = count(worktree, &format!("{}..HEAD", if has_base { base_ref.as_str() } else { base_commit }))?;
    let behind = if has_base { count(worktree, &format!("HEAD..{base_ref}"))? } else { 0 };
    Ok(WorktreeStatus {
        branch: current_branch(worktree)?,
        added: files.iter().filter_map(|f| f.added).sum(),
        removed: files.iter().filter_map(|f| f.removed).sum(),
        uncommitted: files.iter().filter(|f| f.uncommitted()).count() as u64,
        files,
        ahead,
        behind,
        unmerged: unmerged_commits(worktree, branch, base_branch, base_commit)?,
    })
}

/// What the worktree is compared with: the commit where its branch and the base
/// branch last met. Before any merge, the commit the branch started from; once it is
/// merged, the merged commit, so that only the work that came after shows. The
/// recorded commit serves when the base branch is gone.
fn diff_base(worktree: &Path, base_branch: &str, base_commit: &str) -> Result<String> {
    if branch_exists(worktree, base_branch)?
        && let Ok(base) = git(worktree, &["merge-base", &format!("refs/heads/{base_branch}"), "HEAD"])
    {
        return Ok(base.trim().to_owned());
    }
    Ok(base_commit.to_owned())
}

fn count(dir: &Path, range: &str) -> Result<u64> {
    Ok(git(dir, &["rev-list", "--count", range])?.trim().parse().unwrap_or(0))
}

/// A unified diff, cut when too long.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Diff {
    pub text: String,
    /// The diff went on past the size limit.
    pub truncated: bool,
}

/// The diff of the whole worktree, or of one file, against the base; untracked files
/// show as new files. `path` is relative to the worktree's root.
pub fn worktree_diff(
    worktree: &Path,
    base_branch: &str,
    base_commit: &str,
    path: Option<&str>,
    max_bytes: usize,
) -> Result<Diff> {
    if let Some(path) = path {
        check_relative(path)?;
    }
    let base = diff_base(worktree, base_branch, base_commit)?;
    // Only files git itself lists are read from disk, never a path as given.
    let untracked: Vec<String> = git(worktree, &["ls-files", "--others", "--exclude-standard", "-z"])?
        .split('\0')
        .filter(|p| !p.is_empty() && path.is_none_or(|wanted| wanted == *p))
        .map(str::to_owned)
        .collect();

    let mut text = String::new();
    let mut truncated = false;
    if path.is_none() || untracked.is_empty() {
        let pathspec = path.map(|p| format!(":(literal){p}"));
        let mut args = vec![
            "diff",
            "--no-ext-diff",
            "--no-color",
            "--no-renames",
            // The user's config may change the prefixes: the UI reads `a/` and `b/`.
            "--src-prefix=a/",
            "--dst-prefix=b/",
            &base,
        ];
        if let Some(spec) = &pathspec {
            args.extend(["--", spec]);
        }
        (text, truncated) = git_capped(worktree, &args, max_bytes)?;
    }
    for file in &untracked {
        if truncated {
            break;
        }
        let (part, cut) = new_file_diff(worktree, file, max_bytes.saturating_sub(text.len()));
        text.push_str(&part);
        truncated = cut;
    }
    Ok(Diff { text, truncated })
}

/// Paths from the UI must stay inside the worktree.
fn check_relative(path: &str) -> Result<()> {
    let plain = !path.is_empty() && Path::new(path).components().all(|c| matches!(c, Component::Normal(_)));
    if plain { Ok(()) } else { Err(GitError::BadPath(path.to_owned())) }
}

/// The diff git shows for a new file, which `git diff` leaves out while it is untracked.
fn new_file_diff(root: &Path, path: &str, budget: usize) -> (String, bool) {
    let mut out = format!("diff --git a/{path} b/{path}\nnew file mode 100644\n");
    match read_text(&root.join(path)) {
        None => {
            let _ = writeln!(out, "Binary files /dev/null and b/{path} differ");
        }
        Some(text) if text.is_empty() => {}
        Some(text) => {
            let lines = line_count(&text);
            let _ = writeln!(out, "--- /dev/null\n+++ b/{path}");
            let _ = if lines == 1 { writeln!(out, "@@ -0,0 +1 @@") } else { writeln!(out, "@@ -0,0 +1,{lines} @@") };
            for line in text.split_inclusive('\n') {
                out.push('+');
                out.push_str(line);
                if !line.ends_with('\n') {
                    out.push_str("\n\\ No newline at end of file\n");
                }
                if out.len() > budget {
                    break;
                }
            }
        }
    }
    if out.len() > budget {
        cut_at_line(&mut out, budget);
        return (out, true);
    }
    (out, false)
}

/// A regular file's text; `None` when binary, too big, or not a plain file (a link
/// is not followed: it could point anywhere).
fn read_text(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_TEXT {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    // Git's own test: a NUL byte near the start means binary.
    if bytes.iter().take(8000).any(|&b| b == 0) {
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn line_count(text: &str) -> u64 {
    text.split_inclusive('\n').count() as u64
}

/// Cuts after the last whole line that fits in `max` bytes.
fn cut_at_line(text: &mut String, max: usize) {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let end = text[..end].rfind('\n').map_or(end, |i| i + 1);
    text.truncate(end);
}

/// Runs git and keeps at most `max` bytes of what it prints, stopping it past that.
fn git_capped(dir: &Path, args: &[&str], max: usize) -> Result<(String, bool)> {
    let mut child = command(dir, args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(GitError::Spawn)?;
    // Read apart: git would block on a full stderr pipe while stdout is being read.
    let mut stderr = child.stderr.take().expect("stderr is piped");
    let errors = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = stderr.read_to_end(&mut text);
        text
    });
    let mut out = Vec::new();
    let read = child.stdout.take().expect("stdout is piped").take(max as u64 + 1).read_to_end(&mut out);
    let truncated = out.len() > max;
    if truncated {
        let _ = child.kill();
    }
    let status = child.wait().map_err(GitError::Spawn)?;
    let stderr = errors.join().unwrap_or_default();
    read.map_err(GitError::Spawn)?;
    if !truncated && !status.success() {
        return Err(failed(args, &stderr));
    }
    let mut text = String::from_utf8_lossy(&out).into_owned();
    if truncated {
        cut_at_line(&mut text, max);
    }
    Ok((text, truncated))
}

/// Whether the worktree has changes not committed yet, untracked files and submodules
/// included, whatever the user's config leaves out of `git status`.
pub fn has_uncommitted(worktree: &Path) -> Result<bool> {
    let args = ["status", "--porcelain=v1", "-z", "--untracked-files=normal", "--ignore-submodules=none"];
    Ok(!git(worktree, &args)?.is_empty())
}

/// Stages everything in the worktree (`.gitignore` respected) and commits it.
/// The user's hooks and signing settings apply. Returns the short commit id.
pub fn commit_all(worktree: &Path, message: &str) -> Result<String> {
    let message = message.trim();
    if message.is_empty() {
        return Err(GitError::EmptyMessage);
    }
    git(worktree, &["add", "--all"])?;
    if git_test(worktree, &["diff", "--cached", "--quiet", "--no-ext-diff"])? {
        return Err(GitError::NothingToCommit);
    }
    git(worktree, &["commit", "--quiet", "-m", message])?;
    Ok(git(worktree, &["rev-parse", "--short", "HEAD"])?.trim().to_owned())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum MergeOutcome {
    /// The merge commit's short id.
    Merged { commit: String },
    /// Nothing to merge: the base branch already has every commit of the branch.
    UpToDate,
    /// The merge was undone (`git merge --abort`): these files conflict.
    Conflicts { files: Vec<String> },
}

/// Merges `branch` into `base_branch` in the user's `checkout` (`--no-ff`, so the
/// thread's work stays one visible unit). Only when the checkout is on the base
/// branch with no uncommitted change to tracked files, and the worktree has nothing
/// left to commit. A conflicting merge is aborted, leaving the checkout as it was.
pub fn merge_worktree(
    checkout: &Path,
    worktree: &Path,
    branch: &str,
    base_branch: &str,
    message: &str,
) -> Result<MergeOutcome> {
    if has_uncommitted(worktree)? {
        return Err(GitError::WorktreeUncommitted);
    }
    match branch_of(checkout)? {
        Some(current) if current == base_branch => {}
        Some(other) => return Err(GitError::WrongBranch { expected: base_branch.to_owned(), actual: other }),
        None => {
            let actual = current_branch(checkout)?;
            return Err(GitError::WrongBranch { expected: base_branch.to_owned(), actual });
        }
    }
    // A merge of the user's own may be waiting for its commit with nothing left to
    // change: ours would fail, and undoing it would undo theirs.
    if merge_in_progress(checkout)? {
        return Err(GitError::MergeInProgress);
    }
    // Untracked files are no obstacle: git refuses by itself to overwrite one.
    let dirty = git(checkout, &["status", "--porcelain=v1", "-z", "--no-renames", "--untracked-files=no"])?;
    let dirty: Vec<String> =
        dirty.split('\0').filter_map(|r| r.get(3..)).filter(|p| !p.is_empty()).map(str::to_owned).collect();
    if !dirty.is_empty() {
        return Err(GitError::CheckoutDirty { files: dirty });
    }
    let theirs = format!("refs/heads/{branch}");
    if count(checkout, &format!("HEAD..{theirs}"))? == 0 {
        return Ok(MergeOutcome::UpToDate);
    }

    let args = ["merge", "--no-ff", "--no-edit", "-m", message, &theirs];
    let output = run(checkout, &args)?;
    if output.status.success() {
        let commit = git(checkout, &["rev-parse", "--short", "HEAD"])?.trim().to_owned();
        return Ok(MergeOutcome::Merged { commit });
    }
    let conflicts: Vec<String> = git(checkout, &["diff", "--name-only", "--diff-filter=U", "-z"])
        .unwrap_or_default()
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect();
    if merge_in_progress(checkout).unwrap_or(false) {
        git(checkout, &["merge", "--abort"])?;
    }
    if conflicts.is_empty() {
        Err(failed(&args, &output.stderr))
    } else {
        Ok(MergeOutcome::Conflicts { files: conflicts })
    }
}

fn merge_in_progress(checkout: &Path) -> Result<bool> {
    git_test(checkout, &["rev-parse", "--quiet", "--verify", "MERGE_HEAD"])
}

/// What [`remove_worktree`] could delete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removed {
    Everything,
    /// Git has forgotten the worktree, but some files are still there: a program (an
    /// editor, a terminal) has them open, which Windows does not let anyone delete.
    FilesInUse,
}

/// Removes the worktree's folder and git's record of it. Changes not committed are
/// discarded only when `discard` says the user agreed: without it, a folder with such
/// changes, or whose state git cannot tell, is left untouched. A folder already gone
/// (deleted by hand) only leaves the record, which is dropped.
///
/// `repo` is `None` when the repository cannot be found any more (see
/// [`repository_of`]): the folder is then all there is to remove.
pub fn remove_worktree(repo: Option<&Path>, worktree: &Path, discard: bool) -> Result<Removed> {
    if is_missing(worktree) {
        return repo.map_or(Ok(()), |repo| forget_worktree(repo, worktree)).map(|()| Removed::Everything);
    }
    let record = repo.map(|repo| record_of(repo, worktree)).transpose()?.flatten();
    if !discard {
        // Asked only of a folder that is still a checkout: in any other, git would look
        // for a repository in the folders above, and answer about that one.
        let known = if is_checkout(worktree) { has_uncommitted(worktree) } else { Err(GitError::NotARepo) };
        match known {
            Ok(false) => {
                let submodules = unpushed_submodules(worktree)?;
                if !submodules.is_empty() {
                    return Err(GitError::SubmodulesUnpushed { paths: submodules });
                }
            }
            Ok(true) => return Err(GitError::WorktreeHasChanges),
            Err(error @ GitError::Spawn(_)) => return Err(error),
            Err(_) if !has_files(worktree) => {}
            Err(_) => return Err(GitError::WorktreeUnreadable),
        }
    }
    if let (Some(repo), Some(path)) = (repo, &record) {
        // Always `--force`: what it could lose was checked just above, and git never
        // removes a worktree whose submodules are checked out without it, clean or not.
        match git(repo, &["worktree", "remove", "--force", path]) {
            Ok(_) => return Ok(Removed::Everything),
            // Refused before anything was touched (e.g. a worktree the user locked).
            Err(error) if record_of(repo, worktree)?.is_some() => return Err(error),
            // Git stops at the first file in use, but has forgotten the worktree by then:
            // there is no going back, only the rest of the files to delete.
            Err(_) => {}
        }
    }
    delete_leftovers(worktree);
    Ok(if has_files(worktree) { Removed::FilesInUse } else { Removed::Everything })
}

/// Submodules checked out in the worktree with commits made there that no remote has. Their
/// repositories live in git's record of the worktree, and go with it.
fn unpushed_submodules(worktree: &Path) -> Result<Vec<String>> {
    if is_missing(&worktree.join(".gitmodules")) {
        return Ok(Vec::new());
    }
    // The reflog tells commits made here from a pinned commit that was fetched alone
    // (shallow submodules), which is on no remote branch either.
    let check = "if test -n \"$(git rev-list -n 1 HEAD --branches --not --remotes)\" \
                 && git reflog show --format=%gs HEAD | grep -q '^commit'; then echo \"$displaypath\"; fi";
    let paths = git(worktree, &["submodule", "--quiet", "foreach", "--recursive", check])?;
    Ok(paths.lines().filter(|path| !path.is_empty()).map(str::to_owned).collect())
}

/// Drops git's record of a worktree whose folder is gone, and no other record.
/// (`git worktree prune` would also drop those of the user's own worktrees that are out
/// of reach for now, on a drive not plugged in, with their index and detached commits.)
pub fn forget_worktree(repo: &Path, worktree: &Path) -> Result<()> {
    if !is_missing(worktree) {
        return Ok(());
    }
    match record_of(repo, worktree)? {
        Some(path) => git(repo, &["worktree", "remove", "--force", &path]).map(drop),
        None => Ok(()),
    }
}

/// The path under which `repo` has a record of the worktree, as git writes it.
fn record_of(repo: &Path, worktree: &Path) -> Result<Option<String>> {
    let list = git(repo, &["worktree", "list", "--porcelain"])?;
    let wanted = resolved(worktree);
    let same = |path: &Path| {
        if cfg!(windows) {
            path.to_string_lossy().to_lowercase() == wanted.to_string_lossy().to_lowercase()
        } else {
            path == wanted
        }
    };
    // The first one is the main checkout, never a worktree to remove.
    let mut records = list.lines().filter_map(|line| line.strip_prefix("worktree ")).skip(1);
    Ok(records.find(|path| same(&resolved(Path::new(path)))).map(str::to_owned))
}

/// The path with its links resolved, as far as it exists: git writes the real path of a
/// worktree, and the folder may be gone.
fn resolved(path: &Path) -> PathBuf {
    for parent in path.ancestors() {
        if let (Ok(real), Ok(rest)) = (fs::canonicalize(parent), path.strip_prefix(parent)) {
            // Part by part, so that `/` and `\` read the same on Windows.
            return real.components().chain(rest.components()).collect();
        }
    }
    path.to_owned()
}

/// Only a folder certainly missing, not one that cannot be read right now.
fn is_missing(path: &Path) -> bool {
    matches!(fs::symlink_metadata(path), Err(error) if error.kind() == io::ErrorKind::NotFound)
}

/// Whether the folder still is a checkout of its own: a worktree's root has a `.git` file.
pub fn is_checkout(folder: &Path) -> bool {
    fs::symlink_metadata(folder.join(".git")).is_ok()
}

/// Whether anything but empty folders is left. A folder that cannot be read counts.
fn has_files(folder: &Path) -> bool {
    match fs::read_dir(folder) {
        Ok(entries) => entries.into_iter().any(|entry| {
            entry.is_err()
                || entry.is_ok_and(|e| !e.file_type().is_ok_and(|kind| kind.is_dir()) || has_files(&e.path()))
        }),
        Err(error) => error.kind() != io::ErrorKind::NotFound,
    }
}

/// Deletes what can be, entry by entry: one file in use must not keep the others.
/// Links are deleted, never followed.
fn delete_leftovers(folder: &Path) {
    if fs::remove_dir_all(folder).is_ok() {
        return;
    }
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            delete_leftovers(&path);
        } else if fs::remove_file(&path).is_err() {
            let _ = fs::remove_dir(&path); // a link to a folder, on Windows
        }
    }
    let _ = fs::remove_dir(folder);
}

/// How many commits of `branch` the base branch does not have: what is lost with the
/// branch. A branch already gone has nothing left to lose; when the base is gone, every
/// commit since `base_commit`, where the branch started, counts.
pub fn unmerged_commits(repo: &Path, branch: &str, base: &str, base_commit: &str) -> Result<u64> {
    if !branch_exists(repo, branch)? {
        return Ok(0);
    }
    let base = if branch_exists(repo, base)? { format!("refs/heads/{base}") } else { base_commit.to_owned() };
    count(repo, &format!("{base}..refs/heads/{branch}"))
}

/// Deletes the branch; one with commits not merged into `base` only when `discard`
/// says the user agreed to lose them. A branch already gone is no error.
pub fn delete_branch(repo: &Path, branch: &str, base: &str, base_commit: &str, discard: bool) -> Result<()> {
    if !branch_exists(repo, branch)? {
        return Ok(());
    }
    if !discard && unmerged_commits(repo, branch, base, base_commit)? > 0 {
        return Err(GitError::BranchNotMerged { branch: branch.to_owned(), base: base.to_owned() });
    }
    // Not `-d`: it judges "merged" against whatever branch the user's checkout is on.
    // What counts here is the base branch, checked just above.
    git(repo, &["branch", "-D", branch]).map(drop)
}

/// The repository to clean when the worktree goes: `project`, when it knows the worktree;
/// else the one the worktree itself names (the project was removed from the app); else
/// `project` again, for the branch of a worktree git has already forgotten. `None` when no
/// repository can be found: the project's folder was moved, renamed or deleted.
pub fn repository_of(worktree: &Path, project: Option<&Path>) -> Result<Option<PathBuf>> {
    let mut candidate = None;
    if let Some(project) = project
        && project.is_dir()
        && is_work_tree(project)?
    {
        if record_of(project, worktree)?.is_some() {
            return Ok(Some(project.to_owned()));
        }
        candidate = Some(project.to_owned());
    }
    if is_checkout(worktree) {
        match main_checkout(worktree) {
            Ok(repo) => return Ok(Some(repo)),
            Err(error @ GitError::Spawn(_)) => return Err(error),
            // Its repository is not where it was.
            Err(_) => {}
        }
    }
    Ok(candidate)
}

/// The main checkout of the repository a worktree belongs to (git lists it first).
pub fn main_checkout(worktree: &Path) -> Result<PathBuf> {
    let list = git(worktree, &["worktree", "list", "--porcelain"])?;
    list.lines()
        .find_map(|line| line.strip_prefix("worktree "))
        .map(PathBuf::from)
        .ok_or(GitError::NotARepo)
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    /// A repository with one commit on `main`, and room for worktrees next to it.
    struct Sandbox {
        root: PathBuf,
        repo: PathBuf,
    }

    impl Sandbox {
        fn new(name: &str) -> Self {
            let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
            let root = std::env::temp_dir().join(format!("djinio-wt-{name}-{unique}"));
            let repo = root.join("repo");
            fs::create_dir_all(&repo).unwrap();
            let sandbox = Self { root, repo };
            let hooks = sandbox.root.join("no-hooks").to_string_lossy().into_owned();
            sandbox.git(&sandbox.repo, &["init", "-q", "-b", "main"]);
            // Local settings, so the machine's own (identity, hooks, signing, line
            // endings) cannot change the results.
            for (key, value) in [
                ("user.name", "test"),
                ("user.email", "test@example.invalid"),
                ("commit.gpgsign", "false"),
                ("core.autocrlf", "false"),
                ("core.hooksPath", hooks.as_str()),
            ] {
                sandbox.git(&sandbox.repo, &["config", key, value]);
            }
            sandbox.write("a.txt", "one\ntwo\nthree\n");
            sandbox.git(&sandbox.repo, &["add", "."]);
            sandbox.git(&sandbox.repo, &["commit", "-q", "-m", "init"]);
            sandbox
        }

        fn git(&self, dir: &Path, args: &[&str]) -> String {
            let output = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
            assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
            String::from_utf8_lossy(&output.stdout).into_owned()
        }

        fn write(&self, file: &str, text: &str) {
            fs::write(self.repo.join(file), text).unwrap();
        }

        fn worktree(&self, branch: &str) -> (PathBuf, NewWorktree) {
            let target = self.root.join("worktrees").join(branch.replace('/', "-"));
            let created = add_worktree(&self.repo, branch, &target).unwrap();
            (target, created)
        }
    }

    impl Sandbox {
        /// Whether git knows the worktree, by its folder's name (each test uses its own).
        fn records(&self, worktree: &Path) -> bool {
            let name = worktree.file_name().unwrap().to_string_lossy().into_owned();
            let list = self.git(&self.repo, &["worktree", "list", "--porcelain"]);
            list.lines().any(|line| line.starts_with("worktree ") && line.ends_with(&format!("/{name}")))
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn creates_a_worktree_from_the_current_commit() {
        let sb = Sandbox::new("create");
        let head = sb.git(&sb.repo, &["rev-parse", "HEAD"]).trim().to_owned();
        let (wt, created) = sb.worktree("djinio/fix-abc123");
        assert_eq!(created, NewWorktree { base_branch: "main".into(), base_commit: head, subdir: String::new() });
        assert_eq!(current_branch(&wt).unwrap(), "djinio/fix-abc123");
        assert_eq!(fs::read_to_string(wt.join("a.txt")).unwrap(), "one\ntwo\nthree\n");
        assert!(branch_exists(&sb.repo, "djinio/fix-abc123").unwrap());
        assert!(!branch_exists(&sb.repo, "djinio/nope").unwrap());
        assert_eq!(
            fs::canonicalize(main_checkout(&wt).unwrap()).unwrap(),
            fs::canonicalize(&sb.repo).unwrap()
        );

        let again = add_worktree(&sb.repo, "djinio/other", &wt).unwrap_err();
        assert!(matches!(again, GitError::TargetExists(_)), "{again:?}");

        // A project can be a subfolder of the repository.
        fs::create_dir_all(sb.repo.join("apps").join("web")).unwrap();
        let target = sb.root.join("worktrees").join("sub");
        let sub = add_worktree(&sb.repo.join("apps").join("web"), "djinio/sub", &target).unwrap();
        assert_eq!(sub.subdir, "apps/web");
    }

    #[test]
    fn refuses_folders_it_cannot_branch_from() {
        let sb = Sandbox::new("refuse");
        let plain = sb.root.join("plain");
        fs::create_dir_all(&plain).unwrap();
        let target = sb.root.join("worktrees").join("x");
        assert!(matches!(add_worktree(&plain, "djinio/x", &target), Err(GitError::NotARepo)));

        let empty = sb.root.join("empty");
        fs::create_dir_all(&empty).unwrap();
        sb.git(&empty, &["init", "-q", "-b", "main"]);
        assert!(matches!(add_worktree(&empty, "djinio/x", &target), Err(GitError::NoCommit)));

        sb.git(&sb.repo, &["checkout", "-q", "--detach"]);
        assert!(matches!(add_worktree(&sb.repo, "djinio/x", &target), Err(GitError::Detached)));
        assert!(!target.exists(), "nothing is created when refused");
    }

    #[test]
    fn status_counts_committed_staged_unstaged_and_untracked_changes() {
        let sb = Sandbox::new("status");
        sb.write("gone.txt", "bye\n");
        sb.git(&sb.repo, &["add", "."]);
        sb.git(&sb.repo, &["commit", "-q", "-m", "more"]);
        let (wt, base) = sb.worktree("djinio/status");

        fs::write(wt.join("d.txt"), "d\n").unwrap();
        sb.git(&wt, &["add", "d.txt"]);
        sb.git(&wt, &["commit", "-q", "-m", "committed"]);
        fs::write(wt.join("a.txt"), "one\nTWO\nthree\nfour\n").unwrap();
        fs::write(wt.join("b.txt"), "x\ny\n").unwrap();
        fs::write(wt.join("c.txt"), "c\n").unwrap();
        sb.git(&wt, &["add", "c.txt"]);
        fs::remove_file(wt.join("gone.txt")).unwrap();

        let status = worktree_status(&wt, "djinio/status", &base.base_branch, &base.base_commit).unwrap();
        let summary: Vec<_> = status
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.kind, f.added, f.removed, f.staged, f.unstaged, f.untracked))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("a.txt", FileKind::Modified, Some(2), Some(1), false, true, false),
                ("b.txt", FileKind::Added, Some(2), Some(0), false, false, true),
                ("c.txt", FileKind::Added, Some(1), Some(0), true, false, false),
                ("d.txt", FileKind::Added, Some(1), Some(0), false, false, false),
                ("gone.txt", FileKind::Deleted, Some(0), Some(1), false, true, false),
            ]
        );
        assert_eq!((status.added, status.removed, status.uncommitted), (6, 2, 4));
        assert_eq!((status.ahead, status.behind), (1, 0));
        assert_eq!(status.branch, "djinio/status");

        // The user goes on committing on main: the thread's changes stay the same.
        sb.write("main.txt", "m\n");
        sb.git(&sb.repo, &["add", "."]);
        sb.git(&sb.repo, &["commit", "-q", "-m", "on main"]);
        let later = worktree_status(&wt, "djinio/status", &base.base_branch, &base.base_commit).unwrap();
        assert_eq!((later.ahead, later.behind, later.files.len()), (1, 1, 5));
    }

    #[test]
    fn diff_shows_new_files_and_is_cut_when_too_long() {
        let sb = Sandbox::new("diff");
        let (wt, base) = sb.worktree("djinio/diff");
        fs::write(wt.join("a.txt"), "one\nTWO\nthree\n").unwrap();
        fs::write(wt.join("new.txt"), "hello\nworld").unwrap();
        fs::write(wt.join("blob.bin"), [0u8, 1, 2, 3]).unwrap();
        let diff = |path: Option<&str>, max: usize| worktree_diff(&wt, "main", &base.base_commit, path, max);

        let all = diff(None, 100_000).unwrap();
        assert!(!all.truncated);
        assert!(all.text.contains("diff --git a/a.txt b/a.txt\n"), "{}", all.text);
        assert!(all.text.contains("-two\n+TWO\n"), "{}", all.text);
        assert!(
            all.text.contains(
                "diff --git a/new.txt b/new.txt\nnew file mode 100644\n--- /dev/null\n+++ b/new.txt\n\
                 @@ -0,0 +1,2 @@\n+hello\n+world\n\\ No newline at end of file\n"
            ),
            "{}",
            all.text
        );
        assert!(all.text.contains("Binary files /dev/null and b/blob.bin differ\n"), "{}", all.text);

        let one = diff(Some("new.txt"), 100_000).unwrap();
        assert!(one.text.starts_with("diff --git a/new.txt") && !one.text.contains("a.txt"), "{}", one.text);
        let tracked = diff(Some("a.txt"), 100_000).unwrap();
        assert!(tracked.text.contains("+TWO") && !tracked.text.contains("new.txt"), "{}", tracked.text);

        let cut = diff(None, 60).unwrap();
        assert!(cut.truncated && cut.text.len() <= 60 && cut.text.ends_with('\n'), "{:?}", cut.text);

        for bad in ["../a.txt", "", "./a.txt"] {
            assert!(matches!(diff(Some(bad), 1000), Err(GitError::BadPath(_))), "{bad}");
        }
        let absolute = wt.join("a.txt").to_string_lossy().into_owned();
        assert!(matches!(diff(Some(&absolute), 1000), Err(GitError::BadPath(_))));
    }

    #[test]
    fn commits_everything_in_the_worktree() {
        let sb = Sandbox::new("commit");
        let (wt, base) = sb.worktree("djinio/commit");
        fs::write(wt.join("a.txt"), "changed\n").unwrap();
        fs::write(wt.join("new.txt"), "new\n").unwrap();

        let id = commit_all(&wt, "  Fix the thing \n").unwrap();
        assert!(!id.is_empty());
        assert_eq!(sb.git(&wt, &["log", "-1", "--format=%s"]).trim(), "Fix the thing");
        let status = worktree_status(&wt, "djinio/commit", "main", &base.base_commit).unwrap();
        assert_eq!((status.uncommitted, status.ahead, status.files.len()), (0, 1, 2));
        assert!(!has_uncommitted(&wt).unwrap());

        assert!(matches!(commit_all(&wt, "again"), Err(GitError::NothingToCommit)));
        assert!(matches!(commit_all(&wt, " \n "), Err(GitError::EmptyMessage)));
    }

    #[test]
    fn merges_into_the_base_branch_of_the_users_checkout() {
        let sb = Sandbox::new("merge");
        let (wt, base) = sb.worktree("djinio/merge");
        fs::write(wt.join("a.txt"), "one\ntwo\nthree\nfour\n").unwrap();
        commit_all(&wt, "Add four").unwrap();
        // Untracked files in the user's checkout are no obstacle.
        sb.write("notes.txt", "mine\n");

        let outcome = merge_worktree(&sb.repo, &wt, "djinio/merge", "main", "Merge the thread").unwrap();
        let MergeOutcome::Merged { commit } = outcome else { panic!("{outcome:?}") };
        assert_eq!(sb.git(&sb.repo, &["rev-parse", "--short", "HEAD"]).trim(), commit);
        assert_eq!(fs::read_to_string(sb.repo.join("a.txt")).unwrap(), "one\ntwo\nthree\nfour\n");
        let parents = sb.git(&sb.repo, &["rev-list", "--parents", "-n", "1", "HEAD"]);
        assert_eq!(parents.split_whitespace().count(), 3, "a merge commit, even when it could fast-forward");
        assert_eq!(sb.git(&sb.repo, &["log", "-1", "--format=%s"]).trim(), "Merge the thread");

        // Once merged, only what comes after shows.
        let status = worktree_status(&wt, "djinio/merge", "main", &base.base_commit).unwrap();
        assert_eq!((status.ahead, status.files.len()), (0, 0));
        assert_eq!((status.unmerged, unmerged_commits(&sb.repo, "djinio/merge", "main", &base.base_commit).unwrap()), (0, 0));
        assert_eq!(
            merge_worktree(&sb.repo, &wt, "djinio/merge", "main", "again").unwrap(),
            MergeOutcome::UpToDate
        );
    }

    #[test]
    fn refuses_to_merge_into_a_checkout_that_is_not_ready() {
        let sb = Sandbox::new("refusemerge");
        let (wt, _) = sb.worktree("djinio/refuse");
        fs::write(wt.join("b.txt"), "b\n").unwrap();
        commit_all(&wt, "Add b").unwrap();
        let head = sb.git(&sb.repo, &["rev-parse", "HEAD"]);
        let merge = || merge_worktree(&sb.repo, &wt, "djinio/refuse", "main", "Merge");

        fs::write(wt.join("pending.txt"), "p\n").unwrap();
        assert!(matches!(merge(), Err(GitError::WorktreeUncommitted)));
        fs::remove_file(wt.join("pending.txt")).unwrap();

        sb.write("a.txt", "edited by the user\n");
        let dirty = merge().unwrap_err();
        assert!(matches!(&dirty, GitError::CheckoutDirty { files } if files == &["a.txt"]), "{dirty:?}");
        assert!(dirty.to_string().contains("(a.txt)"), "{dirty}");
        sb.git(&sb.repo, &["checkout", "--", "a.txt"]);

        sb.git(&sb.repo, &["switch", "-q", "-c", "other"]);
        let wrong = merge().unwrap_err();
        assert!(
            matches!(&wrong, GitError::WrongBranch { expected, actual } if expected == "main" && actual == "other"),
            "{wrong:?}"
        );
        sb.git(&sb.repo, &["switch", "-q", "main"]);

        assert_eq!(sb.git(&sb.repo, &["rev-parse", "HEAD"]), head, "nothing was merged");
        assert!(matches!(merge(), Ok(MergeOutcome::Merged { .. })));
    }

    #[test]
    fn aborts_a_conflicting_merge() {
        let sb = Sandbox::new("conflict");
        let (wt, _) = sb.worktree("djinio/conflict");
        fs::write(wt.join("a.txt"), "one\nTHREAD\nthree\n").unwrap();
        commit_all(&wt, "Thread's change").unwrap();
        sb.write("a.txt", "one\nUSER\nthree\n");
        sb.git(&sb.repo, &["commit", "-q", "-am", "User's change"]);
        let head = sb.git(&sb.repo, &["rev-parse", "HEAD"]);

        let outcome = merge_worktree(&sb.repo, &wt, "djinio/conflict", "main", "Merge").unwrap();
        assert_eq!(outcome, MergeOutcome::Conflicts { files: vec!["a.txt".into()] });
        assert_eq!(sb.git(&sb.repo, &["rev-parse", "HEAD"]), head);
        assert_eq!(fs::read_to_string(sb.repo.join("a.txt")).unwrap(), "one\nUSER\nthree\n");
        assert_eq!(sb.git(&sb.repo, &["status", "--porcelain"]), "", "the checkout is left as it was");
        let merging =
            Command::new("git").arg("-C").arg(&sb.repo).args(["rev-parse", "-q", "--verify", "MERGE_HEAD"]).output();
        assert!(!merging.unwrap().status.success(), "no merge left half-done");
    }

    #[test]
    fn does_not_undo_a_merge_the_user_has_in_progress() {
        let sb = Sandbox::new("theirmerge");
        let (wt, _) = sb.worktree("djinio/theirs");
        fs::write(wt.join("b.txt"), "b\n").unwrap();
        commit_all(&wt, "Add b").unwrap();
        // The user merges a branch of their own and keeps their side: the merge waits for
        // its commit, with no change left to show in the checkout.
        sb.git(&sb.repo, &["switch", "-q", "-c", "feature"]);
        sb.write("a.txt", "one\nFEATURE\nthree\n");
        sb.git(&sb.repo, &["commit", "-q", "-am", "Feature"]);
        sb.git(&sb.repo, &["switch", "-q", "main"]);
        sb.git(&sb.repo, &["merge", "-q", "--no-commit", "--no-ff", "-s", "ours", "feature"]);
        assert_eq!(sb.git(&sb.repo, &["status", "--porcelain"]), "");
        let theirs = sb.git(&sb.repo, &["rev-parse", "MERGE_HEAD"]);

        let refused = merge_worktree(&sb.repo, &wt, "djinio/theirs", "main", "Merge").unwrap_err();
        assert!(matches!(refused, GitError::MergeInProgress), "{refused:?}");
        assert_eq!(sb.git(&sb.repo, &["rev-parse", "MERGE_HEAD"]), theirs, "their merge is still there");

        sb.git(&sb.repo, &["commit", "-q", "-m", "Their merge"]);
        let outcome = merge_worktree(&sb.repo, &wt, "djinio/theirs", "main", "Merge");
        assert!(matches!(outcome, Ok(MergeOutcome::Merged { .. })), "{outcome:?}");
    }

    #[test]
    fn removes_worktrees_and_branches_only_with_consent() {
        let sb = Sandbox::new("remove");
        let (wt, base) = sb.worktree("djinio/remove");
        let base = base.base_commit;
        fs::write(wt.join("kept.txt"), "k\n").unwrap();
        commit_all(&wt, "Work").unwrap();
        fs::write(wt.join("draft.txt"), "d\n").unwrap();

        assert!(matches!(remove_worktree(Some(&sb.repo), &wt, false), Err(GitError::WorktreeHasChanges)));
        assert!(wt.join("draft.txt").exists(), "nothing was removed");
        assert_eq!(remove_worktree(Some(&sb.repo), &wt, true).unwrap(), Removed::Everything);
        assert!(!wt.exists());
        assert!(!sb.records(&wt));

        let refused = delete_branch(&sb.repo, "djinio/remove", "main", &base, false).unwrap_err();
        assert!(matches!(refused, GitError::BranchNotMerged { .. }), "{refused:?}");
        assert!(branch_exists(&sb.repo, "djinio/remove").unwrap());
        assert_eq!(unmerged_commits(&sb.repo, "djinio/remove", "main", &base).unwrap(), 1);
        assert_eq!(unmerged_commits(&sb.repo, "djinio/remove", "no-such-base", &base).unwrap(), 1);
        delete_branch(&sb.repo, "djinio/remove", "main", &base, true).unwrap();
        assert!(!branch_exists(&sb.repo, "djinio/remove").unwrap());
        delete_branch(&sb.repo, "djinio/remove", "main", &base, false).unwrap();
        assert_eq!(unmerged_commits(&sb.repo, "djinio/remove", "main", &base).unwrap(), 0, "nothing left to lose");

        // Merged work needs no consent.
        let (clean, _) = sb.worktree("djinio/clean");
        fs::write(clean.join("c.txt"), "c\n").unwrap();
        commit_all(&clean, "Clean work").unwrap();
        merge_worktree(&sb.repo, &clean, "djinio/clean", "main", "Merge").unwrap();
        remove_worktree(Some(&sb.repo), &clean, false).unwrap();
        delete_branch(&sb.repo, "djinio/clean", "main", &base, false).unwrap();
        assert!(!branch_exists(&sb.repo, "djinio/clean").unwrap());
        assert!(sb.repo.join("c.txt").exists(), "the merged work stays");
    }

    #[test]
    fn counts_the_threads_own_commits_when_the_worktree_is_on_another_branch() {
        let sb = Sandbox::new("switched");
        let (wt, base) = sb.worktree("djinio/switched");
        fs::write(wt.join("b.txt"), "b\n").unwrap();
        commit_all(&wt, "Work").unwrap();
        sb.git(&wt, &["switch", "-q", "-c", "elsewhere", "main"]);

        let status = worktree_status(&wt, "djinio/switched", "main", &base.base_commit).unwrap();
        assert_eq!((status.branch.as_str(), status.ahead, status.unmerged), ("elsewhere", 0, 1));
    }

    #[test]
    fn forgets_a_worktree_deleted_by_hand_and_no_other() {
        let sb = Sandbox::new("forget");
        // A worktree of the user's own, on a drive that is not plugged in right now, on a
        // commit no branch has: only its record in the repository keeps that commit.
        let drive = sb.root.join("usb");
        let theirs = drive.join("theirs");
        fs::create_dir_all(&drive).unwrap();
        sb.git(&sb.repo, &["worktree", "add", "-q", "--detach", &theirs.to_string_lossy()]);
        fs::write(theirs.join("a.txt"), "their work\n").unwrap();
        sb.git(&theirs, &["commit", "-q", "-am", "Their work"]);
        let their_head = sb.git(&theirs, &["rev-parse", "HEAD"]);
        fs::rename(&drive, sb.root.join("unplugged")).unwrap();

        let (wt, _) = sb.worktree("djinio/forget");
        fs::remove_dir_all(&wt).unwrap();
        assert!(sb.records(&wt));
        assert_eq!(remove_worktree(Some(&sb.repo), &wt, false).unwrap(), Removed::Everything);
        assert!(!sb.records(&wt));
        // The branch is still there: deleting it is a choice of its own.
        assert!(branch_exists(&sb.repo, "djinio/forget").unwrap());

        // The same place can be used again after that, even with the folder's parent gone.
        let (wt, _) = sb.worktree("djinio/again");
        fs::remove_dir_all(wt.parent().unwrap()).unwrap();
        forget_worktree(&sb.repo, &wt).unwrap();
        assert!(!sb.records(&wt));
        // A folder that is there is never touched.
        let (wt, _) = sb.worktree("djinio/there");
        forget_worktree(&sb.repo, &wt).unwrap();
        assert!(sb.records(&wt) && wt.join("a.txt").exists());

        fs::rename(sb.root.join("unplugged"), &drive).unwrap();
        assert!(sb.records(&theirs), "the user's own worktree is still known");
        assert_eq!(sb.git(&theirs, &["rev-parse", "HEAD"]), their_head);
        assert!(!has_uncommitted(&theirs).unwrap());
    }

    #[test]
    fn removes_a_clean_worktree_whose_submodules_are_checked_out() {
        let sb = Sandbox::new("submodule");
        // Git refuses to clone a submodule from a folder unless told otherwise.
        fn clone<'a>(args: &[&'a str]) -> Vec<&'a str> {
            [&["-c", "protocol.file.allow=always"], args].concat()
        }
        let library = sb.root.join("library");
        sb.git(&sb.root, &["clone", "-q", &sb.repo.to_string_lossy(), &library.to_string_lossy()]);
        sb.git(&sb.repo, &clone(&["submodule", "--quiet", "add", &library.to_string_lossy(), "library"]));
        sb.git(&sb.repo, &["commit", "-q", "-m", "Add a submodule"]);
        let update = clone(&["submodule", "--quiet", "update", "--init"]);
        let identity = ["-c", "user.name=test", "-c", "user.email=test@example.invalid", "-c", "commit.gpgsign=false"];

        let (wt, _) = sb.worktree("djinio/submodule");
        sb.git(&wt, &update);
        let plain = Command::new("git").arg("-C").arg(&sb.repo).args(["worktree", "remove"]).arg(&wt).output().unwrap();
        assert!(!plain.status.success(), "git itself refuses it, clean as it is");
        fs::write(wt.join("library").join("a.txt"), "changed\n").unwrap();
        assert!(matches!(remove_worktree(Some(&sb.repo), &wt, false), Err(GitError::WorktreeHasChanges)));
        sb.git(&wt.join("library"), &["checkout", "--", "a.txt"]);
        assert_eq!(remove_worktree(Some(&sb.repo), &wt, false).unwrap(), Removed::Everything);
        assert!(!wt.exists() && !sb.records(&wt));

        // Commits made in the submodule exist nowhere else, even once the thread's branch
        // points to them.
        let (wt, _) = sb.worktree("djinio/submodule-work");
        sb.git(&wt, &update);
        fs::write(wt.join("library").join("a.txt"), "changed\n").unwrap();
        sb.git(&wt.join("library"), &[&identity[..], &["commit", "-q", "-am", "In the library"]].concat());
        commit_all(&wt, "Use it").unwrap();
        assert!(!has_uncommitted(&wt).unwrap());
        let refused = remove_worktree(Some(&sb.repo), &wt, false).unwrap_err();
        assert!(matches!(&refused, GitError::SubmodulesUnpushed { paths } if paths == &["library"]), "{refused:?}");
        assert!(wt.join("library").join("a.txt").exists(), "nothing was removed");
    }

    #[test]
    fn keeps_a_worktree_the_user_locked() {
        let sb = Sandbox::new("locked");
        let (wt, _) = sb.worktree("djinio/locked");
        sb.git(&sb.repo, &["worktree", "lock", &wt.to_string_lossy()]);
        assert!(matches!(remove_worktree(Some(&sb.repo), &wt, true), Err(GitError::Failed { .. })));
        assert!(wt.join("a.txt").exists() && sb.records(&wt), "nothing was removed");
    }

    /// Windows refuses to delete a file another program has open without allowing it, as
    /// editors and terminals do.
    #[cfg(windows)]
    #[test]
    fn a_file_in_use_does_not_leave_the_worktree_half_removed() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;

        let sb = Sandbox::new("inuse");
        let (wt, base) = sb.worktree("djinio/inuse");
        for file in ["b.txt", "m.txt", "z.txt"] {
            fs::write(wt.join(file), "x\n").unwrap();
        }
        fs::create_dir_all(wt.join("sub")).unwrap();
        fs::write(wt.join("sub").join("s.txt"), "x\n").unwrap();
        commit_all(&wt, "Work").unwrap();
        let open = fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(wt.join("m.txt")).unwrap();

        assert_eq!(remove_worktree(Some(&sb.repo), &wt, false).unwrap(), Removed::FilesInUse);
        assert!(!sb.records(&wt), "git has forgotten it");
        let left: Vec<_> = fs::read_dir(&wt).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["m.txt"], "only the file in use stays");
        delete_branch(&sb.repo, "djinio/inuse", "main", &base.base_commit, true).unwrap();

        // Once closed, what is left goes too: with consent, as git can no longer read it.
        drop(open);
        assert!(matches!(remove_worktree(Some(&sb.repo), &wt, false), Err(GitError::WorktreeUnreadable)));
        assert!(wt.join("m.txt").exists());
        assert_eq!(remove_worktree(Some(&sb.repo), &wt, true).unwrap(), Removed::Everything);
        assert!(!wt.exists());
    }

    #[test]
    fn finds_the_repository_of_a_worktree_unless_it_moved() {
        let sb = Sandbox::new("moved");
        let (wt, _) = sb.worktree("djinio/moved");
        fs::write(wt.join("draft.txt"), "d\n").unwrap();
        let real = |path: Option<PathBuf>| path.map(|p| fs::canonicalize(p).unwrap());
        let repo = Some(fs::canonicalize(&sb.repo).unwrap());
        assert_eq!(repository_of(&wt, Some(&sb.repo)).unwrap(), Some(sb.repo.clone()));
        assert_eq!(real(repository_of(&wt, None).unwrap()), repo, "the project was removed from the app");
        // The project's folder is another repository now: the worktree knows its own.
        let other = sb.root.join("other");
        sb.git(&sb.root, &["init", "-q", &other.to_string_lossy()]);
        assert_eq!(real(repository_of(&wt, Some(&other)).unwrap()), repo);

        fs::rename(&sb.repo, sb.root.join("renamed")).unwrap();
        assert_eq!(repository_of(&wt, Some(&sb.repo)).unwrap(), None);
        // The folder can still be removed, once the user agrees to lose what is in it.
        assert!(matches!(remove_worktree(None, &wt, false), Err(GitError::WorktreeUnreadable)));
        assert!(wt.join("draft.txt").exists());
        assert_eq!(remove_worktree(None, &wt, true).unwrap(), Removed::Everything);
        assert!(!wt.exists());
        assert_eq!(remove_worktree(None, &wt, false).unwrap(), Removed::Everything, "already gone");
        assert!(branch_exists(&sb.root.join("renamed"), "djinio/moved").unwrap(), "the branch is safe where it is");
    }

    #[test]
    fn a_folder_that_lost_its_git_file_is_not_judged_by_a_repository_above_it() {
        let sb = Sandbox::new("above");
        // As when the user keeps their home folder in git.
        sb.git(&sb.root, &["init", "-q"]);
        fs::write(sb.root.join(".gitignore"), "*\n").unwrap();
        let (wt, _) = sb.worktree("djinio/above");
        fs::remove_file(wt.join(".git")).unwrap();
        assert!(!is_checkout(&wt));
        assert_eq!(repository_of(&wt, None).unwrap(), None);
        assert!(!has_uncommitted(&wt).unwrap(), "what the repository above says");
        assert!(matches!(remove_worktree(Some(&sb.repo), &wt, false), Err(GitError::WorktreeUnreadable)));
        assert!(wt.join("a.txt").exists());
    }

    #[test]
    fn errors_speak_the_users_language() {
        let error = GitError::CheckoutDirty { files: vec!["a.txt".into()] };
        let fr = djinio_i18n::with_lang(djinio_i18n::Lang::Fr, || error.to_string());
        assert!(fr.starts_with("Votre copie de travail a des modifications non committées (a.txt)"), "{fr}");
        let es = djinio_i18n::with_lang(djinio_i18n::Lang::Es, || GitError::NoCommit.to_string());
        assert!(es.starts_with("El repositorio aún no tiene ningún commit"), "{es}");
    }
}
