//! Runs one command line in the system's shell, for the model's `run_command` tool:
//! hidden, without input, its output followed as it comes.
//!
//! Nothing outlives a command: the programs it started end with it, whether it finishes,
//! takes too long, or is dropped (the user stopped the answer, or closed the app).

mod output;
mod tree;

use std::{
    io,
    path::Path,
    process::Stdio,
    time::{Duration, Instant},
};

use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
};

pub use output::Output;
use output::Stream;
use tree::Tree;
/// Ends every command still running. To call when the app closes: nothing is dropped then.
pub use tree::end_all;

/// Once the command has ended, how long to keep reading what a program it left behind may
/// still hold open.
const DRAIN: Duration = Duration::from_millis(500);

/// How a command ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ended {
    /// `None` when something stopped it (the time limit, a signal).
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub elapsed: Duration,
}

/// The shell commands run in, as the model must know it to write them.
pub fn shell() -> &'static str {
    if cfg!(windows) { "cmd.exe" } else { "a POSIX shell" }
}

/// Runs `line` in `dir`, for `limit` at most. `output` receives what it prints, and
/// `on_output` is called each time there is more.
pub async fn run(
    line: &str,
    dir: &Path,
    limit: Duration,
    output: &mut Output,
    mut on_output: impl FnMut(&Output),
) -> io::Result<Ended> {
    let started = Instant::now();
    let mut command = in_shell(line);
    command.current_dir(dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    clean_environment(&mut command);
    let mut child = command.spawn()?;
    // Holds every program the command starts, and ends them when dropped.
    let tree = Tree::hold(&child)?;
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let (mut out_buffer, mut err_buffer) = ([0u8; 8192], [0u8; 8192]);

    let deadline = tokio::time::sleep(limit);
    tokio::pin!(deadline);
    let mut status = None;
    let mut timed_out = false;
    while stdout.is_some() || stderr.is_some() || status.is_none() {
        tokio::select! {
            // In this order: all the output read so far is taken before the end is noticed.
            biased;
            read = read(&mut stdout, &mut out_buffer), if stdout.is_some() => {
                follow(read, &mut stdout, &out_buffer, Stream::Out, output, &mut on_output);
            }
            read = read(&mut stderr, &mut err_buffer), if stderr.is_some() => {
                follow(read, &mut stderr, &err_buffer, Stream::Err, output, &mut on_output);
            }
            ended = child.wait(), if status.is_none() => {
                status = Some(ended?);
                deadline.as_mut().reset(tokio::time::Instant::now() + DRAIN);
            }
            () = &mut deadline => {
                timed_out = status.is_none();
                break;
            }
        }
    }
    tree.end();
    if status.is_none() {
        let _ = child.wait().await;
    }
    output.close();
    on_output(output);
    Ok(Ended { exit_code: status.and_then(|status| status.code()), timed_out, elapsed: started.elapsed() })
}

async fn read(pipe: &mut Option<impl AsyncRead + Unpin>, buffer: &mut [u8]) -> usize {
    match pipe {
        // An error ends the pipe, as its end does.
        Some(pipe) => pipe.read(buffer).await.unwrap_or(0),
        None => 0,
    }
}

fn follow<P>(
    read: usize,
    pipe: &mut Option<P>,
    buffer: &[u8],
    stream: Stream,
    output: &mut Output,
    on_output: &mut impl FnMut(&Output),
) {
    if read == 0 {
        *pipe = None;
        return;
    }
    output.push(stream, &buffer[..read]);
    on_output(output);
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

    const LONG: Duration = Duration::from_secs(30);

    async fn ran(line: &str, limit: Duration) -> (Ended, String) {
        let mut output = Output::default();
        let ended = run(line, &std::env::temp_dir(), limit, &mut output, |_| {}).await.unwrap();
        let text = output.for_model(10_000);
        (ended, text)
    }

    #[tokio::test]
    async fn gives_the_output_and_the_exit_code() {
        let (ended, text) = ran("echo hello && echo oops 1>&2", LONG).await;
        assert_eq!((ended.exit_code, ended.timed_out), (Some(0), false));
        assert!(text.contains("hello") && text.contains("oops"), "{text}");
        let (ended, _) = ran("exit 3", LONG).await;
        assert_eq!(ended.exit_code, Some(3));
        let (ended, text) = ran("no-such-program-djinio", LONG).await;
        assert_ne!(ended.exit_code, Some(0));
        assert!(text.contains("no-such-program-djinio"), "{text}");
    }

    #[tokio::test]
    async fn quotes_and_accents_go_through() {
        let (_, text) = ran(r#"echo "été à la mer""#, LONG).await;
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

    #[tokio::test]
    async fn the_time_limit_ends_the_whole_tree() {
        let file = proof("limit");
        let (ended, _) = ran(&late_writer(&file), Duration::from_millis(700)).await;
        assert!(ended.timed_out && ended.exit_code.is_none(), "{ended:?}");
        assert!(ended.elapsed < Duration::from_secs(3), "{ended:?}");
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert!(!file.exists(), "a program outlived the time limit");
    }

    #[tokio::test]
    async fn stopping_the_answer_ends_the_whole_tree() {
        let file = proof("drop");
        let line = late_writer(&file);
        let mut output = Output::default();
        // The answer's future is dropped while the command runs.
        let stopped = tokio::time::timeout(
            Duration::from_millis(700),
            run(&line, &std::env::temp_dir(), LONG, &mut output, |_| {}),
        )
        .await;
        assert!(stopped.is_err(), "it was still running");
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert!(!file.exists(), "a program outlived the answer");
    }

    #[tokio::test]
    async fn what_a_finished_command_leaves_behind_ends_too() {
        let file = proof("left");
        let late = late_writer(&file);
        let line = if cfg!(windows) { format!("start /b {late}") } else { format!("{late} & echo started") };
        let (ended, _) = ran(&line, LONG).await;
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
        let mut output = Output::default();
        let ended = run("planted-djinio", &dir, LONG, &mut output, |_| {}).await.unwrap();
        assert_ne!(ended.exit_code, Some(0), "{}", output.for_model(1_000));
        // Asked for by its path, it runs.
        let mut output = Output::default();
        let ended = run(r".\planted-djinio", &dir, LONG, &mut output, |_| {}).await.unwrap();
        assert_eq!(ended.exit_code, Some(0));
        assert!(output.for_model(1_000).contains("caught"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
