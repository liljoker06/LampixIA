//! Git information for a project folder, read through the `git` command line
//! (the same binary the user already has configured).

use std::{fmt, path::Path, process::Command};

use lampix_i18n::tr;
use serde::Serialize;

/// Errors from git. Messages are shown to the user, in the language of the
/// moment they are displayed.
#[derive(Debug, thiserror::Error)]
pub enum GitError {
    Spawn(#[source] std::io::Error),
    Failed { args: String, stderr: String },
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
        };
        f.write_str(&text)
    }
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
    match git(dir, &["rev-parse", "--is-inside-work-tree"]) {
        Ok(out) if out.trim() == "true" => {}
        Ok(_) | Err(GitError::Failed { .. }) => return Ok(RepoInfo::default()),
        Err(e) => return Err(e),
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

/// Creates a worktree on a new branch: the base for running agents in isolation.
pub fn create_worktree(repo: &Path, branch: &str, target: &Path) -> Result<()> {
    let target = target.to_string_lossy();
    git(repo, &["worktree", "add", "-b", branch, &target]).map(drop)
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

fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(dir).args(["-c", "core.quotepath=off"]).args(args);
    // Read-only queries must not take the index lock the user's own git needs.
    cmd.env("GIT_OPTIONAL_LOCKS", "0");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let output = cmd.output().map_err(GitError::Spawn)?;
    if !output.status.success() {
        return Err(GitError::Failed {
            args: args.join(" "),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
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
    fn creates_a_worktree_on_a_new_branch() {
        let repo = TempRepo::new("wt");
        repo.run(&["init", "-q", "-b", "main"]);
        fs::write(repo.0.join("a.txt"), "1\n").unwrap();
        repo.run(&["add", "."]);
        repo.run(&["commit", "-q", "-m", "init"]);

        let target = repo.0.with_file_name(format!(
            "{}-worktree",
            repo.0.file_name().unwrap().to_string_lossy()
        ));
        create_worktree(&repo.0, "agent/test", &target).unwrap();
        assert_eq!(current_branch(&target).unwrap(), "agent/test");
        let _ = fs::remove_dir_all(&target);
    }
}
