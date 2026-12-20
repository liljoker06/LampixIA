//! External model runtimes LampixIA installs, updates, starts and stops for the user:
//! Ollama, LM Studio and vLLM. The built-in llama.cpp runtime lives in `lampix-llama`.
//!
//! Installs go through the system package manager (winget on Windows, Homebrew on macOS), and
//! vLLM gets its own Python environment inside LampixIA's folder on Linux. Nothing here asks for
//! elevated rights, and no console window ever flashes on Windows.

mod brew;
mod command;
mod engines;
mod lmstudio;
pub mod ollama;
mod package;
mod paths;
mod process;
mod version;
mod vllm;
mod winget;

use std::fmt;

use lampix_i18n::{pick, tr};

pub use engines::Engines;
pub use lampix_core::{Cancel, Progress, RuntimeId, RuntimeStatus};

/// Progress callback shared by every long operation.
pub type ProgressFn<'a> = &'a (dyn Fn(Progress) + Send + Sync);

/// Errors shown to the user as-is, with their cause. The message is written when the error
/// is displayed, in the language of that moment.
///
/// `Http` and `Io` already spell out their cause in the message, so they expose no
/// `source()`: printed with `{:#}` (anyhow, the app's command errors), the cause would
/// otherwise appear twice.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    Http(reqwest::Error),
    Status { status: u16, message: String },
    Invalid(String),
    /// A message from the server, or about it, already written for the user.
    Server(String),
    Command { program: String, message: String },
    /// Already written for the user.
    Unsupported(String),
    Io(std::io::Error),
    /// Already written for the user.
    Other(String),
    Cancelled,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Http(error) => {
                let chain = error_chain(error);
                tr!("server unreachable: {chain}", "serveur injoignable : {chain}", "servidor inaccesible: {chain}")
            }
            Self::Status { status, message } => tr!(
                "the server answered {status}: {message}",
                "le serveur a répondu {status} : {message}",
                "el servidor respondió {status}: {message}",
            ),
            Self::Invalid(detail) => {
                tr!("unreadable answer: {detail}", "réponse illisible : {detail}", "respuesta ilegible: {detail}")
            }
            Self::Server(message) | Self::Unsupported(message) | Self::Other(message) => {
                return f.write_str(message);
            }
            Self::Command { program, message } => {
                tr!("{program} failed: {message}", "{program} a échoué : {message}", "{program} falló: {message}")
            }
            Self::Io(error) => tr!("file error: {error}", "erreur de fichier : {error}", "error de archivo: {error}"),
            Self::Cancelled => {
                return f.write_str(pick("operation cancelled", "opération annulée", "operación cancelada"));
            }
        };
        f.write_str(&text)
    }
}

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        Self::Http(error)
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// `reqwest` hides the useful part ("connection refused"…) in the source chain.
fn error_chain(error: &dyn std::error::Error) -> String {
    let separator = pick(": ", " : ", ": ");
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(separator);
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

#[cfg(test)]
mod tests {
    use lampix_i18n::{Lang, with_lang};

    use super::*;

    #[test]
    fn errors_follow_the_language() {
        let error = Error::Command { program: "winget".into(), message: "timed out".into() };
        assert_eq!(error.to_string(), "winget failed: timed out");
        assert_eq!(with_lang(Lang::Fr, || error.to_string()), "winget a échoué : timed out");
        assert_eq!(with_lang(Lang::Es, || Error::Cancelled.to_string()), "operación cancelada");
        assert_eq!(Error::Other("as written".into()).to_string(), "as written");
    }

    #[test]
    fn causes_are_in_the_message_not_in_the_source_chain() {
        let error = Error::from(std::io::Error::other("disk full"));
        assert_eq!(error.to_string(), "file error: disk full");
        // A source would make `{:#}` print "disk full" a second time.
        assert!(std::error::Error::source(&error).is_none());
    }
}
