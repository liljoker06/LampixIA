//! External model runtimes ("moteurs") LampixIA installs, updates, starts and stops for the user:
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

pub use engines::Engines;
pub use lampix_core::{Cancel, Progress, RuntimeId, RuntimeStatus};

/// Progress callback shared by every long operation.
pub type ProgressFn<'a> = &'a (dyn Fn(Progress) + Send + Sync);

/// Errors shown to the user as-is, hence in French, with their cause.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("serveur injoignable : {}", error_chain(.0))]
    Http(#[from] reqwest::Error),
    #[error("le serveur a répondu {status} : {message}")]
    Status { status: u16, message: String },
    #[error("réponse illisible : {0}")]
    Invalid(String),
    #[error("{0}")]
    Server(String),
    #[error("{program} a échoué : {message}")]
    Command { program: String, message: String },
    #[error("{0}")]
    Unsupported(String),
    #[error("erreur de fichier : {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Other(String),
    #[error("opération annulée")]
    Cancelled,
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// `reqwest` hides the useful part ("connection refused"…) in the source chain.
fn error_chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(" : ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}
