//! Where programs live: environment folders and a `PATH` lookup.

use std::path::{Path, PathBuf};

fn env_path(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from)
}

pub(crate) fn home() -> Option<PathBuf> {
    env_path(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
}

/// `%LOCALAPPDATA%` on Windows.
pub(crate) fn local_app_data() -> Option<PathBuf> {
    env_path("LOCALAPPDATA")
}

/// `%ProgramFiles%` on Windows.
pub(crate) fn program_files() -> Option<PathBuf> {
    env_path("ProgramFiles")
}

/// A file exists. Uses `symlink_metadata` because winget's app execution alias is a reparse
/// point that plain `metadata` cannot follow.
pub(crate) fn is_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| !m.is_dir())
}

/// First file of `PATH` named `name` (give the `.exe` on Windows).
pub(crate) fn find_in_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|dir| dir.join(name)).find(|p| is_file(p))
}

/// First candidate that exists.
pub(crate) fn first_file(candidates: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    candidates.into_iter().find(|p| is_file(p))
}

/// The executable name on this OS: `ollama` becomes `ollama.exe` on Windows.
pub(crate) fn exe_name(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.to_owned() }
}
