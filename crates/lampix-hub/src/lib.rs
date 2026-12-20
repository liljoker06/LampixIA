//! The model hub: live search of open-weight models on Hugging Face, their
//! quantized variants, what they need, and whether they run on this machine.

mod detail;
mod fit;
mod gguf;
mod naming;
mod search;

pub use detail::{ModelDetail, RemoteFile, Variant, file_url, model_detail};
pub use fit::{Fit, FitInput, Verdict, estimate, estimated_q4_size};
pub use gguf::{GgufMeta, parse_metadata};
pub use naming::{params_from_name, quant_label};
pub use search::{ModelSummary, SearchQuery, SortBy, search};

pub const HF_BASE: &str = "https://huggingface.co";

/// Errors from the hub. Messages are shown to the user, hence in French.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Hugging Face injoignable : {0}")]
    Http(#[from] reqwest::Error),
    #[error("Hugging Face a répondu {status} : {message}")]
    Status { status: u16, message: String },
    #[error("fichier GGUF illisible : {0}")]
    Gguf(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

async fn check(response: reqwest::Response) -> Result<reqwest::Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = response.text().await.unwrap_or_default();
    let message = serde_json::from_str::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_owned))
        .unwrap_or_else(|| body.chars().take(200).collect());
    Err(Error::Status { status: status.as_u16(), message })
}
