//! Long operations (installs, downloads) report progress and can be cancelled.
//! Shared by the runtime crates so the app shows every task the same way.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use serde::{Deserialize, Serialize};

/// Where a task stands. `total` is `None` when the size is unknown (spinner).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// What is happening now, in the current language: "Downloading llama.cpp…".
    pub message: String,
    pub done: u64,
    pub total: Option<u64>,
}

impl Progress {
    /// A step without measurable progress.
    pub fn step(message: impl Into<String>) -> Self {
        Self { message: message.into(), done: 0, total: None }
    }

    /// Bytes transferred so far.
    pub fn bytes(message: impl Into<String>, done: u64, total: Option<u64>) -> Self {
        Self { message: message.into(), done, total }
    }
}

/// Cancellation flag checked by long loops (each downloaded chunk, each step).
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Model runtimes Djinio manages. Same ids as `djinio_inference::RuntimeKind`, for those a
/// message can be sent to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RuntimeId {
    /// Built-in: downloaded and run by Djinio itself.
    LlamaCpp,
    /// Built-in too: for the models that make pictures.
    StableDiffusionCpp,
    /// Built-in, for voice dictation; from Homebrew on macOS.
    WhisperCpp,
    Ollama,
    LmStudio,
    Vllm,
}

/// What the Runtimes page shows for one runtime. Texts are in the current language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeStatus {
    pub id: RuntimeId,
    pub name: String,
    /// One sentence.
    pub summary: String,
    pub website: String,
    /// Runs on this OS at all (vLLM does not run natively on Windows).
    pub supported: bool,
    pub unsupported_reason: Option<String>,
    pub installed: bool,
    pub version: Option<String>,
    /// Newer version available through the package manager.
    pub update_available: Option<String>,
    pub running: bool,
    /// Installed inside Djinio's own folder (no system install).
    pub managed: bool,
    /// Djinio can install it here (winget, Homebrew, direct download…).
    pub can_install: bool,
    /// What the user must do by hand when `can_install` is false.
    pub install_hint: Option<String>,
    /// Start/stop from the app is possible.
    pub can_start: bool,
    /// Extra line, e.g. "CUDA 13.5 · b13549" for llama.cpp.
    pub detail: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_is_shared_between_clones() {
        let cancel = Cancel::default();
        let other = cancel.clone();
        assert!(!other.is_cancelled());
        cancel.cancel();
        assert!(other.is_cancelled());
    }

    #[test]
    fn runtime_ids_match_inference_kinds() {
        let ids = [
            RuntimeId::LlamaCpp,
            RuntimeId::StableDiffusionCpp,
            RuntimeId::WhisperCpp,
            RuntimeId::Ollama,
            RuntimeId::LmStudio,
            RuntimeId::Vllm,
        ];
        let json: Vec<String> = ids.iter().map(|i| serde_json::to_string(i).unwrap()).collect();
        assert_eq!(json, [
            r#""llama-cpp""#, r#""stable-diffusion-cpp""#, r#""whisper-cpp""#, r#""ollama""#, r#""lm-studio""#,
            r#""vllm""#
        ]);
    }
}
