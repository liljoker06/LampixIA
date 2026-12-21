//! The built-in engines: Djinio downloads the official build that suits the machine
//! (CUDA, Vulkan, Metal or plain CPU), keeps a library of local models, and runs one of
//! them: `llama-server` for those that write text, `sd-server` for those that make
//! pictures. `whisper-server` writes down what is dictated, next to them. Nothing is installed
//! system-wide: everything lives in the app's data folder.
//!
//! The GPU is never forced: `Device::Cpu` runs with no GPU at all, and hides the
//! GPUs from the backend even when the installed build could use them.

mod archive;
mod builds;
mod download;
mod installer;
mod library;
mod llamacpp;
mod pictures;
mod pinned;
mod sdcpp;
mod server;
mod storage;
mod voice;
mod whisper;
#[cfg(test)]
mod testutil;

use std::{
    fmt,
    path::{Path, PathBuf},
};

use djinio_i18n::{pick, tr};

pub use builds::{BuildVariant, Builds};
pub use installer::InstalledBuild;
pub use library::{Library, LocalModel, Projector, find_eyes, find_part};
pub use llamacpp::LlamaCpp;
pub use pictures::{Canvas, Painter, PictureServer, PictureSetup, Sketch, Stage};
pub use pinned::PinnedEngine;
pub use server::{Eyes, LlamaServer, ServerOptions};
pub use storage::{OnMoved, RESERVE, Unfinished, same_path};
pub use voice::{Scribe, VoiceServer, VoiceSetup, Written};
pub use whisper::{VOICE_MODELS, VoiceModel};

/// Errors shown to the user as-is, with their cause, in the language of the
/// moment they are displayed.
#[derive(Debug)]
pub enum Error {
    Http(reqwest::Error),
    Status { url: String, status: u16 },
    /// `context` says what was being done, in the language of the moment it failed.
    Io { context: String, source: std::io::Error },
    Archive(String),
    Checksum { file: String },
    Size { file: String, expected: u64, actual: u64 },
    /// `engine`: "llama.cpp", "stable-diffusion.cpp" or "whisper.cpp", here and below.
    NoBuild(&'static str),
    UnknownVariant { engine: &'static str, variant: String },
    NotInstalled(&'static str),
    ServerExited { engine: &'static str, status: String, log: String },
    /// llama.cpp doesn't know this kind of model.
    UnknownArchitecture(String),
    ServerTimeout { engine: &'static str, seconds: u64, log: String },
    /// The image engine refused or failed to make a picture.
    Picture(String),
    /// The voice engine could not say what was dictated.
    Dictation(String),
    Invalid(String),
    Cancelled,
    /// Hugging Face refused a file: gated repository, refused token… Shown as is.
    Hub(djinio_hub::Error),
    /// Checked before downloading: the drive holding `folder` lacks room for what is
    /// left to download, plus a margin for the system.
    NoSpace { folder: PathBuf, drive: PathBuf, needed: u64, available: u64 },
    /// The drive filled up while writing: what was written so far is kept.
    DiskFull { folder: PathBuf },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Http(error) => {
                let chain = error_chain(error);
                tr!("network unreachable: {chain}", "réseau injoignable : {chain}", "red inaccesible: {chain}")
            }
            Self::Status { url, status } => {
                tr!("{url} returned {status}", "{url} a répondu {status}", "{url} respondió {status}")
            }
            Self::Io { context, source } => format!("{context}{}{source}", separator()),
            Self::Archive(reason) => tr!(
                "unreadable archive: {reason}",
                "archive illisible : {reason}",
                "archivo comprimido ilegible: {reason}",
            ),
            Self::Checksum { file } => tr!(
                "{file} is corrupted (its SHA-256 checksum differs from the published one)",
                "{file} est corrompu (empreinte SHA-256 différente de celle publiée)",
                "{file} está dañado (su suma SHA-256 no coincide con la publicada)",
            ),
            Self::Size { file, expected, actual } => tr!(
                "{file} has an unexpected size: {actual} bytes instead of {expected}",
                "{file} a une taille inattendue : {actual} octets au lieu de {expected}",
                "{file} tiene un tamaño inesperado: {actual} bytes en lugar de {expected}",
            ),
            Self::NoBuild(engine) => {
                let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
                tr!(
                    "no {engine} build is published for this machine ({os} {arch})",
                    "aucune version de {engine} publiée pour cette machine ({os} {arch})",
                    "no hay ninguna versión de {engine} publicada para este equipo ({os} {arch})",
                )
            }
            Self::UnknownVariant { engine, variant } => tr!(
                "unknown {engine} variant: {variant}",
                "variante de {engine} inconnue : {variant}",
                "variante de {engine} desconocida: {variant}",
            ),
            Self::NotInstalled(engine) => {
                tr!("{engine} is not installed", "{engine} n'est pas installé", "{engine} no está instalado")
            }
            Self::ServerExited { engine, status, log } => tr!(
                "the {engine} server stopped while starting ({status}):\n{log}",
                "le serveur {engine} s'est arrêté au démarrage ({status}) :\n{log}",
                "el servidor de {engine} se detuvo al iniciarse ({status}):\n{log}",
            ),
            Self::UnknownArchitecture(name) => tr!(
                "llama.cpp can't run this model: it doesn't know its type, “{name}”. Either it isn't a model that writes \
                 text, or it is newer than your llama.cpp: update it in Runtimes, or choose another model.",
                "llama.cpp ne peut pas lancer ce modèle : il ne connaît pas son type, « {name} ». Soit ce n'est pas un \
                 modèle qui écrit du texte, soit il est plus récent que votre llama.cpp : mettez-le à jour dans Moteurs, \
                 ou choisissez un autre modèle.",
                "llama.cpp no puede ejecutar este modelo: no conoce su tipo, «{name}». O no es un modelo que escribe \
                 texto, o es más reciente que tu llama.cpp: actualízalo en Motores o elige otro modelo.",
            ),
            Self::ServerTimeout { engine, seconds, log } => tr!(
                "the {engine} server still does not answer after {seconds} s:\n{log}",
                "le serveur {engine} ne répond toujours pas après {seconds} s :\n{log}",
                "el servidor de {engine} sigue sin responder después de {seconds} s:\n{log}",
            ),
            Self::Picture(reason) => tr!(
                "the picture could not be made: {reason}",
                "l'image n'a pas pu être créée : {reason}",
                "no se pudo crear la imagen: {reason}",
            ),
            Self::Dictation(reason) => tr!(
                "what was said could not be written down: {reason}",
                "ce qui a été dit n'a pas pu être écrit : {reason}",
                "no se pudo escribir lo que se dijo: {reason}",
            ),
            Self::Invalid(message) => message.clone(),
            Self::Cancelled => tr!("operation cancelled", "opération annulée", "operación cancelada"),
            Self::Hub(error) => error.to_string(),
            Self::NoSpace { folder, drive, needed, available } => {
                let (drive, folder) = (drive.display(), folder.display());
                let (needed, available, reserve) = (size_text(*needed), size_text(*available), size_text(RESERVE));
                tr!(
                    "not enough space on {drive}: this needs {needed}, plus {reserve} kept free for the system, \
                     and {available} are free. Free some space, or choose another drive for the models in \
                     Settings → Storage (now {folder}).",
                    "pas assez de place sur {drive} : il faut {needed}, plus {reserve} laissés libres pour le système, \
                     et il reste {available}. Libérez de la place, ou choisissez un autre disque pour les modèles dans \
                     Paramètres → Stockage (actuellement {folder}).",
                    "no hay espacio suficiente en {drive}: hacen falta {needed}, más {reserve} libres para el sistema, \
                     y quedan {available}. Libera espacio o elige otro disco para los modelos en \
                     Ajustes → Almacenamiento (ahora {folder}).",
                )
            }
            Self::DiskFull { folder } => {
                let folder = folder.display();
                tr!(
                    "the drive of {folder} is full. What was downloaded is kept: free some space, \
                     then download again to resume where it stopped.",
                    "le disque de {folder} est plein. Ce qui est déjà téléchargé est gardé : libérez de la place, \
                     puis relancez le téléchargement pour reprendre là où il s'est arrêté.",
                    "el disco de {folder} está lleno. Lo ya descargado se conserva: libera espacio \
                     y vuelve a descargar para continuar donde se detuvo.",
                )
            }
        };
        f.write_str(&text)
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Http(error) => Some(error),
            Self::Io { source, .. } => Some(source),
            // Transparent: the hub error is the message, its causes follow.
            Self::Hub(error) => error.source(),
            _ => None,
        }
    }
}

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        Self::Http(error)
    }
}

impl From<djinio_hub::Error> for Error {
    fn from(error: djinio_hub::Error) -> Self {
        Self::Hub(error)
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// A size as people read it on their computer: "18.2 GB", "18,2 Go" in French, in
/// binary units like the file explorers and the app's screens.
pub(crate) fn size_text(bytes: u64) -> String {
    const UNITS: [[&str; 3]; 4] = [["KB", "Ko", "KB"], ["MB", "Mo", "MB"], ["GB", "Go", "GB"], ["TB", "To", "TB"]];
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let [en, fr, es] = UNITS[unit];
    let digits = if value >= 100.0 { 0 } else { 1 };
    let number = format!("{value:.digits$}");
    let number = pick(number.clone(), number.replace('.', ","), number.replace('.', ","));
    format!("{number} {}", pick(en, fr, es))
}

/// Between a message and its cause: ": ", or " : " in French.
fn separator() -> &'static str {
    pick(": ", " : ", ": ")
}

/// "connection refused: …: …": reqwest hides the useful part in the source chain.
fn error_chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut current = error.source();
    while let Some(cause) = current {
        let line = cause.to_string();
        if !text.contains(&line) {
            text.push_str(separator());
            text.push_str(&line);
        }
        current = cause.source();
    }
    text
}

/// Wraps an I/O error with what was being done, e.g. "writing djinio.json".
pub(crate) fn io_err(context: impl Into<String>) -> impl FnOnce(std::io::Error) -> Error {
    let context = context.into();
    move |source| Error::Io { context, source }
}

/// The context of an I/O error while creating the folder `path`.
pub(crate) fn creating(path: &Path) -> String {
    let path = path.display();
    tr!("creating {path}", "création de {path}", "al crear {path}")
}

/// The context of an I/O error while reading the folder `path`.
pub(crate) fn reading(path: &Path) -> String {
    let path = path.display();
    tr!("reading {path}", "lecture de {path}", "al leer {path}")
}

/// The context of an I/O error while writing the file `name`.
pub(crate) fn writing(name: &str) -> String {
    tr!("writing {name}", "écriture de {name}", "al escribir {name}")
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
    rx.await.map_err(|_| {
        Error::Invalid(tr!(
            "a background task stopped unexpectedly",
            "une tâche de fond s'est interrompue",
            "una tarea en segundo plano se interrumpió",
        ))
    })?
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// GitHub and Hugging Face want a client name on every request.
pub(crate) const USER_AGENT: &str = concat!("Djinio/", env!("CARGO_PKG_VERSION"));

#[cfg(test)]
mod tests {
    use std::path::Path;

    use djinio_core::{Cancel, Progress};
    use djinio_hardware::Device;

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
            eyes: None,
        };
        assert_send(LlamaServer::start(&build, options, Path::new("unused.log")));
        let setup = VoiceSetup { model: "model.bin".into(), on_gpu: false, threads: 4 };
        assert_send(VoiceServer::start(&build, setup, Path::new("unused.log")));
        assert_send(library.install_voice(&client, &VOICE_MODELS[0], None, &progress, &cancel));
    }

    #[test]
    fn error_chain_keeps_the_causes() {
        #[derive(Debug, thiserror::Error)]
        #[error("outer")]
        struct Outer(#[source] std::io::Error);
        let error = Outer(std::io::Error::other("inner cause"));
        assert_eq!(error_chain(&error), "outer: inner cause");
        assert_eq!(djinio_i18n::with_lang(djinio_i18n::Lang::Fr, || error_chain(&error)), "outer : inner cause");
    }

    #[test]
    fn messages_follow_the_language() {
        use djinio_i18n::{Lang, with_lang};

        let size = Error::Size { file: "m.gguf".into(), expected: 10, actual: 4 };
        assert_eq!(size.to_string(), "m.gguf has an unexpected size: 4 bytes instead of 10");
        assert_eq!(
            with_lang(Lang::Fr, || size.to_string()),
            "m.gguf a une taille inattendue : 4 octets au lieu de 10"
        );
        assert_eq!(
            with_lang(Lang::Es, || size.to_string()),
            "m.gguf tiene un tamaño inesperado: 4 bytes en lugar de 10"
        );
        assert_eq!(with_lang(Lang::Es, || Error::Cancelled.to_string()), "operación cancelada");

        let io = io_err(writing("djinio.json"))(std::io::Error::other("disk full"));
        assert_eq!(io.to_string(), "writing djinio.json: disk full");
        let io = with_lang(Lang::Fr, || io_err(writing("djinio.json"))(std::io::Error::other("disk full")));
        assert_eq!(with_lang(Lang::Fr, || io.to_string()), "écriture de djinio.json : disk full");
    }

    #[test]
    fn hub_errors_are_transparent() {
        let error = Error::from(djinio_hub::Error::InvalidToken);
        assert_eq!(error.to_string(), djinio_hub::Error::InvalidToken.to_string());
        assert!(std::error::Error::source(&error).is_none(), "the hub error is not repeated as a cause");
    }

    #[test]
    fn hex_is_lowercase() {
        assert_eq!(hex(&[0x00, 0xab, 0x10]), "00ab10");
    }
}
