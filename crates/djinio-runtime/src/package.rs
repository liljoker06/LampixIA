//! The system package manager behind installs: winget on Windows, Homebrew on macOS.
//! Linux has no single one Djinio can drive without root, so it gets install hints.

use std::path::PathBuf;

use djinio_core::{Cancel, RuntimeId};
use djinio_i18n::tr;

use crate::{ProgressFn, Result, brew, winget};

/// An installed package as the manager sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub version: String,
    /// Newer version the manager can install.
    pub available: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verb {
    Install,
    Upgrade,
    Uninstall,
}

impl Verb {
    /// The progress step: "Installing Ollama via winget…".
    pub fn message(self, name: &str, manager: &str) -> String {
        let of_name = of(name);
        match self {
            Self::Install => tr!(
                "Installing {name} via {manager}…",
                "Installation {of_name} via {manager}…",
                "Instalando {name} con {manager}…",
            ),
            Self::Upgrade => tr!(
                "Updating {name} via {manager}…",
                "Mise à jour {of_name} via {manager}…",
                "Actualizando {name} con {manager}…",
            ),
            Self::Uninstall => tr!(
                "Uninstalling {name} via {manager}…",
                "Désinstallation {of_name} via {manager}…",
                "Desinstalando {name} con {manager}…",
            ),
        }
    }
}

/// French elision, for the `fr` messages: "d'Ollama", "de LM Studio".
pub(crate) fn of(name: &str) -> String {
    if name.starts_with(['A', 'E', 'I', 'O', 'U', 'a', 'e', 'i', 'o', 'u']) {
        format!("d'{name}")
    } else {
        format!("de {name}")
    }
}

/// How each runtime is known to the managers.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Spec {
    pub winget: &'static str,
    pub brew: brew::Formula,
}

pub(crate) fn spec(id: RuntimeId) -> Option<Spec> {
    match id {
        RuntimeId::Ollama => Some(Spec {
            winget: "Ollama.Ollama",
            brew: brew::Formula { name: "ollama", cask: false },
        }),
        RuntimeId::LmStudio => Some(Spec {
            winget: "ElementLabs.LMStudio",
            brew: brew::Formula { name: "lm-studio", cask: true },
        }),
        // Elsewhere, Djinio installs it itself.
        RuntimeId::WhisperCpp if cfg!(target_os = "macos") => Some(Spec {
            winget: "",
            brew: brew::Formula { name: "whisper-cpp", cask: false },
        }),
        RuntimeId::LlamaCpp | RuntimeId::StableDiffusionCpp | RuntimeId::WhisperCpp | RuntimeId::Vllm => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Manager {
    Winget(PathBuf),
    Brew(PathBuf),
}

impl Manager {
    /// The manager of this OS, if installed. Cheap: file checks only.
    pub fn detect() -> Option<Self> {
        match std::env::consts::OS {
            "windows" => winget::exe().map(Self::Winget),
            "macos" => brew::exe().map(Self::Brew),
            _ => None,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Winget(_) => "winget",
            Self::Brew(_) => "Homebrew",
        }
    }

    /// Blocking. `None` if the manager did not run, `Some(None)` if the package is not installed.
    pub fn lookup_blocking(&self, spec: Spec) -> Option<Option<Entry>> {
        match self {
            Self::Winget(exe) => winget::lookup_blocking(exe, spec.winget),
            Self::Brew(exe) => brew::lookup_blocking(exe, spec.brew),
        }
    }

    pub async fn apply(
        &self,
        spec: Spec,
        verb: Verb,
        name: &str,
        progress: ProgressFn<'_>,
        cancel: &Cancel,
    ) -> Result<()> {
        match self {
            Self::Winget(exe) => winget::apply(exe, verb, spec.winget, name, progress, cancel).await,
            Self::Brew(exe) => brew::apply(exe, verb, spec.brew, name, progress, cancel).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use djinio_i18n::{Lang, with_lang};

    use super::*;

    #[test]
    fn steps_name_the_runtime_and_the_manager() {
        assert_eq!(Verb::Install.message("Ollama", "winget"), "Installing Ollama via winget…");
        assert_eq!(
            with_lang(Lang::Es, || Verb::Upgrade.message("LM Studio", "Homebrew")),
            "Actualizando LM Studio con Homebrew…"
        );
    }

    #[test]
    fn french_elides_before_vowels() {
        with_lang(Lang::Fr, || {
            assert_eq!(Verb::Install.message("Ollama", "winget"), "Installation d'Ollama via winget…");
            assert_eq!(Verb::Uninstall.message("LM Studio", "Homebrew"), "Désinstallation de LM Studio via Homebrew…");
        });
    }
}
