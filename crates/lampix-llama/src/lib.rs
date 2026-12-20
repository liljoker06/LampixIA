//! The built-in runtime: LampixIA downloads the official llama.cpp build that suits
//! the machine (CUDA, Vulkan, Metal or plain CPU), keeps a library of local GGUF
//! models, and runs `llama-server` on one of them. Nothing is installed system-wide:
//! everything lives in the app's data folder.
//!
//! The GPU is never forced: `Device::Cpu` runs with no GPU at all, and hides the
//! GPUs from the backend even when the installed build could use them.

mod archive;
mod builds;
mod download;
mod library;
mod llamacpp;
mod server;
#[cfg(test)]
mod testutil;

pub use builds::{BuildVariant, Builds};
pub use library::{Library, LocalModel};
pub use llamacpp::{InstalledBuild, LlamaCpp};
pub use server::{LlamaServer, ServerOptions};

/// Errors shown to the user as-is, hence in French, with their cause.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("réseau injoignable : {}", error_chain(.0))]
    Http(#[from] reqwest::Error),
    #[error("{url} a répondu {status}")]
    Status { url: String, status: u16 },
    #[error("{context} : {source}")]
    Io { context: String, source: std::io::Error },
    #[error("archive illisible : {0}")]
    Archive(String),
    #[error("{file} est corrompu (empreinte SHA-256 différente de celle publiée)")]
    Checksum { file: String },
    #[error("{file} a une taille inattendue : {actual} octets au lieu de {expected}")]
    Size { file: String, expected: u64, actual: u64 },
    #[error("aucune version de llama.cpp publiée pour cette machine ({0})")]
    NoBuild(String),
    #[error("variante de llama.cpp inconnue : {0}")]
    UnknownVariant(String),
    #[error("llama.cpp n'est pas installé")]
    NotInstalled,
    #[error("le serveur llama.cpp s'est arrêté au démarrage ({status}) :\n{log}")]
    ServerExited { status: String, log: String },
    #[error("le serveur llama.cpp ne répond toujours pas après {seconds} s :\n{log}")]
    ServerTimeout { seconds: u64, log: String },
    #[error("{0}")]
    Invalid(String),
    #[error("opération annulée")]
    Cancelled,
    /// Hugging Face refused a file: gated repository, refused token…
    #[error(transparent)]
    Hub(#[from] lampix_hub::Error),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// "connexion refusée: …: …": reqwest hides the useful part in the source chain.
fn error_chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut current = error.source();
    while let Some(cause) = current {
        let line = cause.to_string();
        if !text.contains(&line) {
            text.push_str(": ");
            text.push_str(&line);
        }
        current = cause.source();
    }
    text
}

/// Wraps an I/O error with what was being done, e.g. "écriture de lampix.json".
pub(crate) fn io_err(context: impl Into<String>) -> impl FnOnce(std::io::Error) -> Error {
    let context = context.into();
    move |source| Error::Io { context, source }
}

/// Runs blocking work (archive extraction, folder removal) on its own thread so
/// the async runtime keeps serving the UI. Works on any runtime flavor.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    rx.await.map_err(|_| Error::Invalid("une tâche de fond s'est interrompue".into()))?
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// GitHub and Hugging Face want a client name on every request.
pub(crate) const USER_AGENT: &str = concat!("LampixIA/", env!("CARGO_PKG_VERSION"));

#[cfg(test)]
mod tests {
    use std::path::Path;

    use lampix_core::{Cancel, Progress};
    use lampix_hardware::Device;

    use super::*;
    use crate::testutil::{sample_summary, sample_variant, machine};

    fn assert_send<T: Send>(_: T) {}

    /// The desktop spawns these on the Tauri runtime, which needs `Send` futures.
    #[test]
    fn long_operations_are_send() {
        let client = reqwest::Client::new();
        let llama = LlamaCpp::new(client.clone(), Path::new("unused"));
        let hw = machine(None);
        let cancel = Cancel::default();
        let progress = |_: Progress| {};
        assert_send(llama.variants(&hw));
        assert_send(llama.install(None, &hw, &progress, &cancel));
        assert_send(llama.update(&hw, &progress, &cancel));
        assert_send(llama.uninstall());

        let library = Library::new(Path::new("unused"));
        let summary = sample_summary();
        let variant = sample_variant();
        assert_send(library.install(&client, &summary, &variant, None, Some("hf_token"), &progress, &cancel));

        let build = InstalledBuild {
            tag: "b1".into(),
            variant: "cpu".into(),
            backend: "cpu".into(),
            dir: "unused".into(),
            server: "unused".into(),
        };
        let options = ServerOptions {
            model_path: "model.gguf".into(),
            alias: "m".into(),
            context: 2048,
            device: Device::Cpu,
            gpu_layers: None,
            threads: None,
        };
        assert_send(LlamaServer::start(&build, options, Path::new("unused.log")));
    }

    #[test]
    fn error_chain_keeps_the_causes() {
        #[derive(Debug, thiserror::Error)]
        #[error("outer")]
        struct Outer(#[source] std::io::Error);
        let error = Outer(std::io::Error::other("inner cause"));
        assert_eq!(error_chain(&error), "outer: inner cause");
    }

    #[test]
    fn hex_is_lowercase() {
        assert_eq!(hex(&[0x00, 0xab, 0x10]), "00ab10");
    }
}
