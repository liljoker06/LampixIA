//! LM Studio: a desktop app with an OpenAI-compatible server, driven by its `lms` command.

use std::path::PathBuf;

use crate::paths;

pub(crate) const URL: &str = "http://127.0.0.1:1234";

/// LM Studio's app processes, stopped before an uninstall or update.
pub(crate) const PROCESSES: &[&str] = if cfg!(windows) { &["LM Studio.exe"] } else { &["LM Studio"] };

/// The installed app, if any.
pub(crate) fn app_path() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if cfg!(windows) {
        if let Some(local) = paths::local_app_data() {
            candidates.push(local.join(r"Programs\LM Studio\LM Studio.exe"));
            candidates.push(local.join(r"Programs\lm-studio\LM Studio.exe"));
        }
        if let Some(program_files) = paths::program_files() {
            candidates.push(program_files.join(r"LM Studio\LM Studio.exe"));
        }
    } else if cfg!(target_os = "macos") {
        candidates.push(PathBuf::from("/Applications/LM Studio.app/Contents/MacOS/LM Studio"));
    }
    paths::first_file(candidates)
}

/// The `lms` command. LM Studio sets it up the first time the app runs.
pub(crate) fn lms_path() -> Option<PathBuf> {
    let name = paths::exe_name("lms");
    let candidates = paths::home()
        .map(|home| vec![home.join(".lmstudio").join("bin").join(&name), home.join(".cache/lm-studio/bin").join(&name)])
        .unwrap_or_default();
    paths::first_file(candidates).or_else(|| paths::find_in_path(&name))
}
