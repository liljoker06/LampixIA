//! Running processes, found by exact executable name (case-insensitive). Blocking calls:
//! run them through `command::blocking`.

use std::ffi::OsStr;

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

fn snapshot(with_cmd: bool) -> System {
    let mut system = System::new();
    let kind = if with_cmd {
        ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always)
    } else {
        ProcessRefreshKind::nothing()
    };
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
    system
}

fn matches(name: &OsStr, names: &[&str]) -> bool {
    let name = name.to_string_lossy();
    names.iter().any(|n| name.eq_ignore_ascii_case(n))
}

/// A process with one of `names` runs, and has `arg` on its command line when given.
pub(crate) fn running(names: &[&str], arg: Option<&str>) -> bool {
    let system = snapshot(arg.is_some());
    system.processes().values().any(|p| {
        matches(p.name(), names) && arg.is_none_or(|arg| p.cmd().iter().any(|a| a == arg))
    })
}

/// Kills every process with one of `names`, in the order of `names` (a tray app before the
/// server it would restart). Returns how many were killed.
pub(crate) fn kill(names: &[&str]) -> usize {
    let system = snapshot(false);
    let mut killed = 0;
    for name in names {
        for process in system.processes().values().filter(|p| matches(p.name(), &[name])) {
            if process.kill() {
                killed += 1;
            }
        }
    }
    killed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_exact_names_only() {
        assert!(matches(OsStr::new("Ollama.exe"), &["ollama.exe"]));
        assert!(matches(OsStr::new("ollama app.exe"), &["ollama.exe", "ollama app.exe"]));
        assert!(!matches(OsStr::new("ollama-helper.exe"), &["ollama.exe"]));
    }

    #[test]
    fn finds_nothing_for_an_unknown_name() {
        assert!(!running(&["lampix-no-such-process.exe"], None));
    }
}
