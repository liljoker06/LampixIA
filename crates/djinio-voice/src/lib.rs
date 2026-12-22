//! Listening to what the user dictates: the microphone, brought to what speech recognition
//! wants (one channel, 16 kHz), and where to cut it so that the text comes while they speak.
//! Nothing here keeps the sound: it stays in memory until it is written down.

mod listener;
mod mic;
mod resample;

use std::fmt;

use djinio_i18n::tr;

pub use listener::{Job, Listener};
pub use mic::{Microphone, MicrophoneInfo, Sound, microphones};

/// Samples a second, in one channel.
pub const RATE: usize = 16_000;

/// Shown to the user as is, in the language of the moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// No microphone at all, or not the one chosen.
    Missing,
    /// The system keeps it from the app.
    Refused,
    /// Another app holds it.
    Busy,
    Other(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Missing => tr!(
                "No microphone was found: plug one in, or choose another one in Settings → Voice dictation.",
                "Aucun micro n'a été trouvé : branchez-en un, ou choisissez-en un autre dans Paramètres → Dictée vocale.",
                "No se encontró ningún micrófono: conecta uno o elige otro en Ajustes → Dictado por voz.",
            ),
            Self::Refused => refused(),
            Self::Busy => tr!(
                "Another app is using the microphone: close it, then try again.",
                "Une autre application utilise le micro : fermez-la, puis réessayez.",
                "Otra aplicación está usando el micrófono: ciérrala y vuelve a intentarlo.",
            ),
            Self::Other(reason) => tr!(
                "The microphone could not be used: {reason}",
                "Le micro n'a pas pu être utilisé : {reason}",
                "No se pudo usar el micrófono: {reason}",
            ),
        };
        f.write_str(&text)
    }
}

impl std::error::Error for Error {}

/// Where to give the app the right, as each system calls it.
fn refused() -> String {
    match std::env::consts::OS {
        "windows" => tr!(
            "Windows keeps the microphone from Djinio: open Settings → Privacy & security → Microphone, and allow \
             desktop apps to use it.",
            "Windows interdit le micro à Djinio : ouvrez Paramètres → Confidentialité et sécurité → Microphone, et \
             autorisez les applications de bureau à l'utiliser.",
            "Windows no permite a Djinio usar el micrófono: abre Configuración → Privacidad y seguridad → Micrófono y \
             permite que lo usen las aplicaciones de escritorio.",
        ),
        "macos" => tr!(
            "macOS keeps the microphone from Djinio: open System Settings → Privacy & Security → Microphone, and allow it.",
            "macOS interdit le micro à Djinio : ouvrez Réglages Système → Confidentialité et sécurité → Micro, et \
             autorisez-le.",
            "macOS no permite a Djinio usar el micrófono: abre Ajustes del Sistema → Privacidad y seguridad → Micrófono y \
             permítelo.",
        ),
        _ => tr!(
            "The system keeps the microphone from Djinio: allow it in the sound settings.",
            "Le système interdit le micro à Djinio : autorisez-le dans les réglages du son.",
            "El sistema no permite a Djinio usar el micrófono: permítelo en los ajustes de sonido.",
        ),
    }
}
