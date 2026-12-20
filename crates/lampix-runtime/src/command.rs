//! Running external programs: hidden window on Windows, output read line by line,
//! killed on cancel or timeout.

use std::{
    ffi::OsStr,
    future::Future,
    io,
    process::Stdio,
    time::{Duration, Instant},
};

use lampix_core::Cancel;
use lampix_i18n::pick;
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
};

use crate::{Error, Result};

#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
pub(crate) const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

const TICK: Duration = Duration::from_millis(200);
/// Once the program exits, how long to keep reading output a grandchild may still hold open.
const DRAIN: Duration = Duration::from_millis(500);
/// Lines kept for error messages.
const KEEP_LINES: usize = 200;

/// An async command that never flashes a console window and dies with its handle.
pub(crate) fn command(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(program);
    cmd.stdin(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

/// A blocking command, for worker threads, with the same hidden window.
pub(crate) fn std_command(program: impl AsRef<OsStr>) -> std::process::Command {
    let mut cmd = std::process::Command::new(program);
    cmd.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Runs `f` on its own thread: keeps blocking calls (process lists, `winget list`) off the
/// async executor without needing tokio's runtime features. `None` if the thread died.
pub(crate) async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("lampix-runtime".into())
        .spawn(move || {
            let _ = tx.send(f());
        })
        .ok()?;
    rx.await.ok()
}

/// Awaits `future` unless `cancel` fires first.
pub(crate) async fn until_cancelled<F: Future>(future: F, cancel: &Cancel) -> Result<F::Output> {
    tokio::pin!(future);
    let mut tick = tokio::time::interval(TICK);
    loop {
        tokio::select! {
            out = &mut future => return Ok(out),
            _ = tick.tick() => if cancel.is_cancelled() { return Err(Error::Cancelled) },
        }
    }
}

/// What a finished program printed (stdout and stderr, noise removed).
#[derive(Debug, Default)]
pub(crate) struct Output {
    pub code: Option<i32>,
    pub success: bool,
    pub lines: Vec<String>,
}

impl Output {
    /// The last meaningful lines, for an error message.
    pub fn tail(&self, count: usize) -> String {
        let lines: Vec<&str> = self
            .lines
            .iter()
            .map(String::as_str)
            .filter(|l| !is_progress_bar(l))
            .collect();
        lines[lines.len().saturating_sub(count)..].join(" — ")
    }
}

/// Runs `cmd` to completion. Every output line (split on `\r` too, so progress bars come one
/// update at a time) goes to `on_line`. The program is killed on cancel or after `timeout`.
pub(crate) async fn run(
    mut cmd: Command,
    program: &str,
    cancel: Option<&Cancel>,
    timeout: Option<Duration>,
    on_line: &mut (dyn FnMut(&str) + Send),
) -> Result<Output> {
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| spawn_error(program, &e))?;
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let (mut out_split, mut err_split) = (Splitter::default(), Splitter::default());
    let (mut out_buf, mut err_buf) = ([0u8; 4096], [0u8; 4096]);
    let mut output = Output::default();
    let mut keep = |line: String| {
        on_line(&line);
        if output.lines.len() == KEEP_LINES {
            output.lines.remove(0);
        }
        output.lines.push(line);
    };

    let deadline = timeout.map(|t| Instant::now() + t);
    let mut tick = tokio::time::interval(TICK);
    let mut status = None;
    let mut drain_until = None;
    loop {
        if status.is_some() && stdout.is_none() && stderr.is_none() {
            break;
        }
        if let Some(until) = drain_until
            && Instant::now() >= until
        {
            break;
        }
        tokio::select! {
            read = read_some(&mut stdout, &mut out_buf) => match read {
                Ok(0) | Err(_) => stdout = None,
                Ok(n) => out_split.push(&out_buf[..n], &mut keep),
            },
            read = read_some(&mut stderr, &mut err_buf) => match read {
                Ok(0) | Err(_) => stderr = None,
                Ok(n) => err_split.push(&err_buf[..n], &mut keep),
            },
            exit = child.wait(), if status.is_none() => {
                status = Some(exit.map_err(|e| spawn_error(program, &e))?);
                drain_until = Some(Instant::now() + DRAIN);
            },
            _ = tick.tick() => {
                if cancel.is_some_and(Cancel::is_cancelled) {
                    let _ = child.kill().await;
                    return Err(Error::Cancelled);
                }
                if deadline.is_some_and(|d| Instant::now() >= d) {
                    let _ = child.kill().await;
                    return Err(Error::Command {
                        program: program.to_owned(),
                        message: pick("timed out", "délai dépassé", "tiempo de espera agotado").into(),
                    });
                }
            },
        }
    }
    out_split.flush(&mut keep);
    err_split.flush(&mut keep);
    let status = status.expect("loop exits only after the program did");
    output.code = status.code();
    output.success = status.success();
    Ok(output)
}

/// Runs a short command and returns its output, or `None` if it could not run in time.
pub(crate) async fn quick(cmd: Command, program: &str, timeout: Duration) -> Option<Output> {
    run(cmd, program, None, Some(timeout), &mut |_| {}).await.ok()
}

async fn read_some<R: AsyncRead + Unpin>(reader: &mut Option<R>, buf: &mut [u8]) -> io::Result<usize> {
    match reader {
        Some(reader) => reader.read(buf).await,
        None => std::future::pending().await,
    }
}

fn spawn_error(program: &str, error: &io::Error) -> Error {
    let message = if error.kind() == io::ErrorKind::NotFound {
        pick("program not found", "programme introuvable", "programa no encontrado").to_owned()
    } else {
        error.to_string()
    };
    Error::Command { program: program.to_owned(), message }
}

/// Cuts a byte stream into lines on `\n` and `\r`, dropping blank lines and spinner frames.
#[derive(Default)]
pub(crate) struct Splitter {
    pending: Vec<u8>,
}

impl Splitter {
    pub fn push(&mut self, bytes: &[u8], out: &mut impl FnMut(String)) {
        for &byte in bytes {
            if byte == b'\n' || byte == b'\r' {
                self.flush(out);
            } else {
                self.pending.push(byte);
            }
        }
    }

    pub fn flush(&mut self, out: &mut impl FnMut(String)) {
        if self.pending.is_empty() {
            return;
        }
        let line = String::from_utf8_lossy(&self.pending).trim().to_owned();
        self.pending.clear();
        if !is_noise(&line) {
            out(line);
        }
    }
}

/// Every line of a captured output, noise removed.
pub(crate) fn lines(bytes: &[u8]) -> Vec<String> {
    let mut lines = Vec::new();
    let mut splitter = Splitter::default();
    splitter.push(bytes, &mut |l| lines.push(l));
    splitter.flush(&mut |l| lines.push(l));
    lines
}

/// Blank lines, spinner frames (`- \ | /`) and table rules (`-----`).
pub(crate) fn is_noise(line: &str) -> bool {
    line.chars().all(|c| c.is_whitespace() || matches!(c, '-' | '\\' | '|' | '/'))
}

/// winget's download bar: `██████▒▒▒▒  12.0 MB / 48.5 MB`.
pub(crate) fn is_progress_bar(line: &str) -> bool {
    line.contains('█') || line.contains('▒')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_on_carriage_returns_and_drops_spinners() {
        let raw = b"\r   - \r   \\ \r   | \r\r\nName  ID\r\n------\r\nOllama  Ollama.Ollama 1.0\r\n\xe2\x96\x88\xe2\x96\x92 1 MB / 2 MB\rDone";
        assert_eq!(lines(raw), ["Name  ID", "Ollama  Ollama.Ollama 1.0", "█▒ 1 MB / 2 MB", "Done"]);
    }

    #[test]
    fn tail_skips_progress_bars() {
        let output = Output {
            lines: vec!["a".into(), "b".into(), "██▒▒ 1 MB / 2 MB".into(), "c".into()],
            ..Output::default()
        };
        assert_eq!(output.tail(2), "b — c");
    }
}
