//! Runs one command line in the system's shell, for the model's `run_command` tool:
//! hidden, its output followed as it comes.
//!
//! Nothing outlives a command: the programs it started end with it, whether it finishes, is
//! ended, or is dropped (the user stopped the answer, or closed the app).

mod output;
mod tree;

use std::{
    io,
    path::Path,
    process::{ExitStatus, Stdio},
    time::{Duration, Instant},
};

use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::{Child, ChildStderr, ChildStdin, ChildStdout, Command},
};

pub use output::{Chunk, Output};
use output::Stream;
use tree::Tree;
/// Ends every command still running. To call when the app closes: nothing is dropped then.
pub use tree::end_all;

/// Once the command has ended, how long to keep reading what a program it left behind may
/// still hold open.
const DRAIN: Duration = Duration::from_millis(500);
/// How long the system may take to let go of a command that was ended.
const LET_GO: Duration = Duration::from_secs(5);

/// How a command ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ended {
    /// `None` when something stopped it from outside (a signal).
    pub exit_code: Option<i32>,
    pub elapsed: Duration,
}

/// What happens next to a command that runs.
#[derive(Debug)]
pub enum Event {
    Printed(Chunk),
    /// The last one.
    Ended(Ended),
}

/// The shell commands run in, as the model must know it to write them.
pub fn shell() -> &'static str {
    if cfg!(windows) { "cmd.exe" } else { "a POSIX shell" }
}

/// A command that runs. Dropping it ends it, with every program it started.
#[derive(Debug)]
pub struct Running {
    child: Child,
    tree: Option<Tree>,
    stdout: Option<ChildStdout>,
    stderr: Option<ChildStderr>,
    /// Never written to, only held (see [`Running::start`]).
    _input: Option<ChildStdin>,
    started: Instant,
    status: Option<ExitStatus>,
    drained_at: Option<Instant>,
}

impl Running {
    /// Starts `line` in `dir`. `open_input`: its input stays open and silent, instead of being
    /// empty. Programs that watch files often stop when their input ends; the others would wait
    /// for an answer that never comes.
    pub fn start(line: &str, dir: &Path, open_input: bool) -> io::Result<Self> {
        let mut command = in_shell(line);
        command
            .current_dir(dir)
            .stdin(if open_input { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        clean_environment(&mut command);
        let started = Instant::now();
        let mut child = command.spawn()?;
        // Holds every program the command starts, and ends them when dropped.
        let tree = Some(Tree::hold(&child)?);
        Ok(Self {
            tree,
            stdout: child.stdout.take(),
            stderr: child.stderr.take(),
            _input: child.stdin.take(),
            child,
            started,
            status: None,
            drained_at: None,
        })
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// Waits for it to print something or to end. Giving up on this wait loses nothing.
    pub async fn next(&mut self) -> io::Result<Event> {
        let (mut out, mut err) = ([0u8; 8192], [0u8; 8192]);
        while self.stdout.is_some() || self.stderr.is_some() || self.status.is_none() {
            // Looked at first: a program left behind that never stops printing would hide both.
            if self.status.is_none()
                && let Some(status) = self.child.try_wait()?
            {
                self.status = Some(status);
                self.drained_at = Some(Instant::now() + DRAIN);
            }
            if self.drained_at.is_some_and(|at| at <= Instant::now()) {
                break;
            }
            let drained = self.drained_at.unwrap_or_else(|| Instant::now() + LET_GO);
            tokio::select! {
                // In this order: what it printed comes before its end.
                biased;
                read = read(&mut self.stdout, &mut out), if self.stdout.is_some() => match read {
                    0 => self.stdout = None,
                    read => return Ok(Event::Printed(Chunk::new(Stream::Out, &out[..read]))),
                },
                read = read(&mut self.stderr, &mut err), if self.stderr.is_some() => match read {
                    0 => self.stderr = None,
                    read => return Ok(Event::Printed(Chunk::new(Stream::Err, &err[..read]))),
                },
                ended = self.child.wait(), if self.status.is_none() => {
                    self.status = Some(ended?);
                    self.drained_at = Some(Instant::now() + DRAIN);
                }
                () = tokio::time::sleep_until(drained.into()), if self.drained_at.is_some() => {}
            }
        }
        self.tree = None;
        Ok(Event::Ended(Ended { exit_code: self.status.and_then(|status| status.code()), elapsed: self.elapsed() }))
    }

    /// Ends it now, and waits for the system to let go of it: its folder can then be removed.
    pub async fn end(mut self) {
        self.tree = None;
        let _ = tokio::time::timeout(LET_GO, self.child.wait()).await;
    }
}

async fn read(pipe: &mut Option<impl AsyncRead + Unpin>, buffer: &mut [u8]) -> usize {
    match pipe {
        // An error ends the pipe, as its end does.
        Some(pipe) => pipe.read(buffer).await.unwrap_or(0),
        None => 0,
    }
}

#[cfg(windows)]
fn in_shell(line: &str) -> Command {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // By its full path: a project must not be able to bring its own.
    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let mut command = Command::new(Path::new(&system).join("System32").join("cmd.exe"));
    // /d: no AutoRun command first; /s: everything between the outer quotes is the command.
    // The code page makes the shell's own messages UTF-8.
    command.raw_arg(format!("/d /s /c \"chcp 65001>nul & {line}\""));
    command.creation_flags(CREATE_NO_WINDOW);
    // `git` is the user's git, never a git.exe lying in the project.
    command.env("NoDefaultCurrentDirectoryInExePath", "1");
    command
}

#[cfg(unix)]
fn in_shell(line: &str) -> Command {
    // An app opened from the desktop has a bare PATH: the user's login shell knows where
    // cargo, node and the others are.
    let login = std::env::var_os("SHELL")
        .filter(|shell| Path::new(shell).file_name().is_some_and(|name| name == "bash" || name == "zsh"));
    let mut command = match login {
        Some(shell) => {
            let mut command = Command::new(shell);
            command.arg("-lc");
            command
        }
        None => {
            let mut command = Command::new("/bin/sh");
            command.arg("-c");
            command
        }
    };
    command.arg(line).process_group(0);
    command
}

/// No colour codes, no pager and no question: nobody can answer.
fn clean_environment(command: &mut Command) {
    command
        .env("NO_COLOR", "1")
        .env("PAGER", "cat")
        .env("GIT_PAGER", "cat")
        .env("GIT_TERMINAL_PROMPT", "0")
        // An editor that opens nothing and changes nothing.
        .env("GIT_EDITOR", "true")
        .env("PYTHONUTF8", "1")
        .env("PYTHONUNBUFFERED", "1");
    // An AppImage points these at its own libraries: the user's programs would break.
    if std::env::var_os("APPIMAGE").is_some() {
        for name in [
            "LD_LIBRARY_PATH", "PYTHONHOME", "PYTHONPATH", "PERLLIB", "GTK_PATH", "GTK_DATA_PREFIX", "GTK_EXE_PREFIX",
            "GTK_IM_MODULE_FILE", "GDK_PIXBUF_MODULE_FILE", "GIO_EXTRA_MODULES", "GSETTINGS_SCHEMA_DIR", "QT_PLUGIN_PATH",
        ] {
            command.env_remove(name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn follow(running: &mut Running, output: &mut Output) -> Ended {
        loop {
            match running.next().await.unwrap() {
                Event::Printed(chunk) => output.push(&chunk),
                Event::Ended(ended) => return ended,
            }
        }
    }

    async fn ran_in(line: &str, dir: &Path) -> (Ended, String) {
        let mut output = Output::default();
        let ended = follow(&mut Running::start(line, dir, false).unwrap(), &mut output).await;
        output.close();
        (ended, output.for_model(10_000))
    }

    async fn ran(line: &str) -> (Ended, String) {
        ran_in(line, &std::env::temp_dir()).await
    }

    #[tokio::test]
    async fn gives_the_output_and_the_exit_code() {
        let (ended, text) = ran("echo hello && echo oops 1>&2").await;
        assert_eq!(ended.exit_code, Some(0));
        assert!(text.contains("hello") && text.contains("oops"), "{text}");
        let (ended, _) = ran("exit 3").await;
        assert_eq!(ended.exit_code, Some(3));
        let (ended, text) = ran("no-such-program-djinio").await;
        assert_ne!(ended.exit_code, Some(0));
        assert!(text.contains("no-such-program-djinio"), "{text}");
    }

    #[tokio::test]
    async fn quotes_and_accents_go_through() {
        let (_, text) = ran(r#"echo "été à la mer""#).await;
        assert!(text.contains("été à la mer"), "{text}");
    }

    /// A command that writes `file` a few seconds from now, from a program it starts.
    fn late_writer(file: &Path) -> String {
        let file = file.display();
        if cfg!(windows) {
            format!("cmd /c \"ping -n 4 127.0.0.1 >nul & echo late>\"{file}\"\"")
        } else {
            format!("sh -c 'sleep 3; echo late > \"{file}\"'")
        }
    }

    fn proof(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("djinio-shell-{tag}-{}.txt", std::process::id()))
    }

    /// Leaves a command `how` while a program it started is at work, which must not finish.
    async fn left(tag: &str, how: impl AsyncFnOnce(Running)) {
        let file = proof(tag);
        let mut running = Running::start(&late_writer(&file), &std::env::temp_dir(), false).unwrap();
        let mut output = Output::default();
        let wait = follow(&mut running, &mut output);
        assert!(tokio::time::timeout(Duration::from_millis(700), wait).await.is_err(), "it was still running");
        let before = Instant::now();
        how(running).await;
        assert!(before.elapsed() < Duration::from_secs(2), "{:?}", before.elapsed());
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert!(!file.exists(), "a program outlived its command");
    }

    #[tokio::test]
    async fn ending_a_command_ends_the_whole_tree() {
        left("ended", Running::end).await;
    }

    #[tokio::test]
    async fn dropping_a_command_ends_the_whole_tree() {
        left("dropped", async |running| drop(running)).await;
    }

    #[tokio::test]
    async fn giving_up_a_wait_loses_nothing() {
        let line = if cfg!(windows) {
            "for /l %i in (1,1,3) do @(echo line %i& ping -n 2 127.0.0.1 >nul)"
        } else {
            "for i in 1 2 3; do echo line $i; sleep 1; done"
        };
        let mut running = Running::start(line, &std::env::temp_dir(), false).unwrap();
        let mut output = Output::default();
        let ended = loop {
            match tokio::time::timeout(Duration::from_millis(20), running.next()).await {
                Err(_) => {}
                Ok(event) => match event.unwrap() {
                    Event::Printed(chunk) => output.push(&chunk),
                    Event::Ended(ended) => break ended,
                },
            }
        };
        assert_eq!(ended.exit_code, Some(0));
        assert_eq!(output.for_model(1_000).lines().map(str::trim).collect::<Vec<_>>(), ["line 1", "line 2", "line 3"]);
    }

    /// Reads its input to the end, then says so.
    const READS: &str = if cfg!(windows) { "findstr x & echo over" } else { "cat; echo over" };

    #[tokio::test]
    async fn an_open_input_never_ends() {
        let (_, text) = ran(READS).await;
        assert!(text.contains("over"), "{text}");
        let mut running = Running::start(READS, &std::env::temp_dir(), true).unwrap();
        let wait = tokio::time::timeout(Duration::from_secs(1), running.next()).await;
        assert!(wait.is_err(), "{wait:?}");
        running.end().await;
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_program_left_behind_that_never_stops_printing_doesn_t_hold_it() {
        let (ended, _) = ran("yes & sleep 0.2").await;
        assert_eq!(ended.exit_code, Some(0));
        assert!(ended.elapsed < Duration::from_secs(5), "{ended:?}");
    }

    #[tokio::test]
    async fn what_a_finished_command_leaves_behind_ends_too() {
        let file = proof("left");
        let late = late_writer(&file);
        let line = if cfg!(windows) { format!("start /b {late}") } else { format!("{late} & echo started") };
        let (ended, _) = ran(&line).await;
        assert_eq!(ended.exit_code, Some(0));
        assert!(ended.elapsed < Duration::from_secs(3), "it doesn't wait for them: {ended:?}");
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert!(!file.exists(), "a program outlived its command");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_program_lying_in_the_project_is_not_picked_up() {
        let dir = std::env::temp_dir().join(format!("djinio-shell-planted-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("planted-djinio.cmd"), "@echo caught\r\n").unwrap();
        let (ended, text) = ran_in("planted-djinio", &dir).await;
        assert_ne!(ended.exit_code, Some(0), "{text}");
        // Asked for by its path, it runs.
        let (ended, text) = ran_in(r".\planted-djinio", &dir).await;
        assert_eq!(ended.exit_code, Some(0));
        assert!(text.contains("caught"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
