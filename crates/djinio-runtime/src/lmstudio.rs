//! LM Studio: a desktop app with an OpenAI-compatible server, driven by its `lms` command.

use std::path::PathBuf;

use crate::{paths, process::Proc};

pub(crate) const URL: &str = "http://127.0.0.1:1234";

/// LM Studio's processes: the app and its helpers (same name), the Linux AppImage, the
/// headless service, and the `lms` command. Program names as `process::program` gives them.
pub(crate) fn is_program(program: &str) -> bool {
    is_app(program) || program == "lms"
}

/// The app and its service, stopped before an uninstall or an update (`lms` sessions stay).
fn is_app(program: &str) -> bool {
    program.starts_with("lm studio") || program.starts_with("lm-studio") || program.starts_with("lmstudio") || program == "llmster"
}

pub(crate) fn app_processes(processes: &[Proc]) -> Vec<Proc> {
    processes.iter().filter(|p| p.programs().iter().any(|name| is_app(name))).cloned().collect()
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_the_app_its_helpers_and_lms() {
        for program in ["lm studio", "lm studio helper (renderer)", "lm-studio", "llmster", "lms"] {
            assert!(is_program(program), "{program}");
        }
        assert!(!is_program("ollama") && !is_program("lmsensors"));
        let processes = [
            Proc::sample("LM Studio.exe", r#""C:\Users\x\AppData\Local\Programs\LM Studio\LM Studio.exe" --type=renderer"#),
            Proc::sample("lms.exe", "lms server status"),
        ];
        assert_eq!(app_processes(&processes).len(), 1);
    }
}
