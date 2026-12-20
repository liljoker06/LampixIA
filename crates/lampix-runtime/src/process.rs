//! Running processes: found by program name, told apart by their command line.
//! Blocking calls: run them through `command::blocking`.

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

/// A running process, as much as the runtimes need to recognise it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Proc {
    pub pid: Pid,
    /// The OS's name for it ("ollama.exe"; Linux cuts it to 15 characters).
    pub name: String,
    /// Arguments, program first. Empty when the OS does not let us read them
    /// (another user's process, an elevated one on Windows).
    pub cmd: Vec<String>,
}

impl Proc {
    /// Builds a process from a raw command line, for tests.
    #[cfg(test)]
    pub fn sample(name: &str, command_line: &str) -> Self {
        Self { pid: Pid::from_u32(1), name: name.to_owned(), cmd: split_command_line(command_line) }
    }

    /// The program names this process goes by: its name, and the file name of its first
    /// argument (the full name when Linux cut the other one).
    pub fn programs(&self) -> Vec<String> {
        let mut programs = vec![program(&self.name)];
        if let Some(first) = self.args().first() {
            let from_cmd = program(first);
            if !from_cmd.is_empty() && !programs.contains(&from_cmd) {
                programs.push(from_cmd);
            }
        }
        programs
    }

    pub fn is(&self, name: &str) -> bool {
        self.programs().iter().any(|p| p == name)
    }

    /// The first argument after the program that is not an option: "serve" in `ollama serve`.
    pub fn subcommand(&self) -> Option<String> {
        self.args().iter().skip(1).find(|a| !a.starts_with('-')).cloned()
    }

    /// The program's path as launched, lowercase with `/` separators.
    pub fn launched_from(&self) -> Option<String> {
        self.args().first().map(|a| a.trim_matches('"').replace('\\', "/").to_ascii_lowercase())
    }

    /// Some systems hand back the whole command line as one argument: split it then.
    fn args(&self) -> std::borrow::Cow<'_, [String]> {
        match self.cmd.as_slice() {
            [single] if single.contains(' ') && looks_like_command_line(single) => {
                std::borrow::Cow::Owned(split_command_line(single))
            }
            _ => std::borrow::Cow::Borrowed(&self.cmd),
        }
    }
}

/// `"C:\…\ollama app.exe"` → `ollama app`: lowercase file name without folders, quotes or `.exe`.
pub(crate) fn program(path: &str) -> String {
    let path = path.trim().trim_matches('"');
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path).to_ascii_lowercase();
    match file.strip_suffix(".exe") {
        Some(stem) => stem.to_owned(),
        None => file,
    }
}

/// A single string that is a quoted program followed by arguments, or a path to an
/// executable followed by arguments (not a lone path with spaces in it).
fn looks_like_command_line(text: &str) -> bool {
    let text = text.trim();
    if let Some(rest) = text.strip_prefix('"') {
        return rest.find('"').is_some_and(|end| end + 1 < rest.len());
    }
    let lower = text.to_ascii_lowercase();
    lower.find(".exe ").is_some() || (!lower.contains(".exe") && !lower.contains(['/', '\\']))
}

/// Splits a command line on spaces, keeping double-quoted parts together (Windows style,
/// without its backslash rules: enough for program paths and plain arguments).
pub(crate) fn split_command_line(line: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut has_arg = false;
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                has_arg = true;
            }
            c if c.is_whitespace() && !quoted => {
                if has_arg {
                    args.push(std::mem::take(&mut current));
                    has_arg = false;
                }
            }
            c => {
                current.push(c);
                has_arg = true;
            }
        }
    }
    if has_arg {
        args.push(current);
    }
    args
}

/// Processes whose program name (see [`program`]) passes `wanted`, with their command line.
/// Only those get their command line read, which keeps the scan quick (~20 ms).
pub(crate) fn find(wanted: impl Fn(&str) -> bool) -> Vec<Proc> {
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    let pids: Vec<Pid> = system
        .processes()
        .iter()
        .filter(|(_, p)| wanted(&program(&p.name().to_string_lossy())))
        .map(|(pid, _)| *pid)
        .collect();
    if pids.is_empty() {
        return Vec::new();
    }
    let with_cmd = ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always);
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&pids), true, with_cmd);
    pids.iter()
        .filter_map(|pid| system.process(*pid))
        .map(|p| Proc {
            pid: p.pid(),
            name: p.name().to_string_lossy().into_owned(),
            cmd: p.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect(),
        })
        .collect()
}

/// Kills these processes, in this order. A process that ended, or whose pid now belongs to
/// another program, is skipped. Returns how many were killed.
pub(crate) fn kill(procs: &[Proc]) -> usize {
    if procs.is_empty() {
        return 0;
    }
    let mut system = System::new();
    let pids: Vec<Pid> = procs.iter().map(|p| p.pid).collect();
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&pids), true, ProcessRefreshKind::nothing());
    procs
        .iter()
        .filter(|p| {
            system
                .process(p.pid)
                .is_some_and(|q| program(&q.name().to_string_lossy()) == program(&p.name) && q.kill())
        })
        .count()
}

/// Programs through which a server inside a VM or a container answers on this machine's
/// localhost, invisible to a process scan: WSL2 (`wslrelay`, the `vmmem` VM) and Docker
/// Desktop on Windows; Docker Desktop and Lima/Colima on macOS. On Linux, containers'
/// processes are visible directly.
pub(crate) fn is_forwarder(program: &str) -> bool {
    let forwarders: &[&str] = if cfg!(windows) {
        &["wslrelay", "vmmemwsl", "vmmem", "com.docker.backend"]
    } else if cfg!(target_os = "macos") {
        &["com.docker.backend", "limactl"]
    } else {
        &[]
    };
    forwarders.contains(&program)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_names_ignore_folders_quotes_case_and_exe() {
        assert_eq!(program(r#""C:\Users\x\AppData\Local\Programs\Ollama\ollama app.exe""#), "ollama app");
        assert_eq!(program("Ollama.EXE"), "ollama");
        assert_eq!(program("/usr/local/bin/ollama"), "ollama");
        assert_eq!(program("/Applications/Ollama.app/Contents/MacOS/Ollama"), "ollama");
        assert_eq!(program("LM Studio.exe"), "lm studio");
    }

    #[test]
    fn splits_command_lines_with_quoted_paths() {
        assert_eq!(
            split_command_line(r#""C:\Program Files\Ollama\ollama.exe" serve"#),
            [r"C:\Program Files\Ollama\ollama.exe", "serve"]
        );
        assert_eq!(split_command_line("ollama  run   qwen3:8b "), ["ollama", "run", "qwen3:8b"]);
        assert_eq!(split_command_line(r#"x "" y"#), ["x", "", "y"]);
        assert!(split_command_line("   ").is_empty());
    }

    #[test]
    fn reads_the_subcommand_after_options() {
        assert_eq!(Proc::sample("ollama.exe", r"C:\o\ollama.exe serve").subcommand().as_deref(), Some("serve"));
        assert_eq!(Proc::sample("ollama", "ollama --verbose run qwen3").subcommand().as_deref(), Some("run"));
        assert_eq!(Proc::sample("ollama", "ollama").subcommand(), None);
    }

    #[test]
    fn a_whole_command_line_in_one_argument_is_split() {
        let one = Proc {
            pid: Pid::from_u32(1),
            name: "ollama.exe".into(),
            cmd: vec![r#""C:\Program Files\Ollama\ollama.exe" serve"#.into()],
        };
        assert_eq!(one.subcommand().as_deref(), Some("serve"));
        // A lone path with spaces stays one argument.
        let path = Proc {
            pid: Pid::from_u32(1),
            name: "LM Studio.exe".into(),
            cmd: vec![r"C:\Users\x\AppData\Local\Programs\LM Studio\LM Studio.exe".into()],
        };
        assert_eq!(path.subcommand(), None);
        assert_eq!(path.programs(), ["lm studio"]);
    }

    #[test]
    fn truncated_linux_names_get_the_full_one_from_the_command_line() {
        let runner = Proc::sample("ollama_llama_se", "/usr/lib/ollama/runners/cpu/ollama_llama_server --model x");
        assert!(runner.is("ollama_llama_server"));
    }

    #[test]
    fn finds_nothing_for_an_unknown_program() {
        assert!(find(|p| p == "lampix-no-such-process").is_empty());
    }

    #[test]
    fn kills_nothing_when_given_nothing() {
        assert_eq!(kill(&[]), 0);
    }
}
