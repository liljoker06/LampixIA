//! The model hub: live search of open-weight models on Hugging Face, their
//! quantized variants, what they need, and whether they run on this machine.

mod auth;
mod detail;
mod fit;
mod gguf;
mod naming;
mod search;

pub use auth::{HfUser, authorize, is_hugging_face, token_for, whoami};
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
    /// The repository needs the user's consent on huggingface.co and a token.
    #[error("{}", gated_message(*.with_token))]
    Gated { repo: String, with_token: bool },
    #[error("Jeton Hugging Face refusé : vérifie-le (droit « read » suffisant).")]
    InvalidToken,
}

fn gated_message(with_token: bool) -> &'static str {
    if with_token {
        "Ton jeton Hugging Face n'a pas accès à ce modèle : accepte ses conditions sur sa page huggingface.co, puis réessaie."
    } else {
        "Ce modèle est en accès restreint : accepte ses conditions sur huggingface.co puis ajoute ton jeton Hugging Face dans les Paramètres."
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Passes a successful Hugging Face answer through, and explains a failed one:
/// a gated repository (`Error::Gated`), a refused token (`Error::InvalidToken`),
/// or the status with Hugging Face's own message.
///
/// `repo` is the repository the request was about, `with_token` whether it
/// carried a token. Use it on any response from huggingface.co, file downloads included.
pub async fn check_access(response: reqwest::Response, repo: &str, with_token: bool) -> Result<reqwest::Response> {
    check_with(response, Some(repo), with_token).await
}

pub(crate) async fn check_with(
    response: reqwest::Response,
    repo: Option<&str>,
    with_token: bool,
) -> Result<reqwest::Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let header = |name: &str| response.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let (code, header_message) = (header("x-error-code"), header("x-error-message"));
    let body = response.text().await.unwrap_or_default();
    let message = serde_json::from_str::<serde_json::Value>(&body)
        .ok()
        .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_owned))
        .or(header_message)
        .unwrap_or_else(|| body.chars().take(200).collect());
    Err(classify(status.as_u16(), code.as_deref(), message, repo, with_token))
}

/// Hugging Face marks gated repositories with `X-Error-Code: GatedRepo` (401 without
/// a token, 403 when the token's owner has not accepted the conditions); older
/// answers only say so in the message. A 401 on a request with a token means the
/// token itself is refused.
fn classify(status: u16, code: Option<&str>, message: String, repo: Option<&str>, with_token: bool) -> Error {
    let lower = message.to_lowercase();
    let gated = code == Some("GatedRepo")
        || (matches!(status, 401 | 403)
            && ["restricted", "gated", "authorized list"].iter().any(|w| lower.contains(w)));
    if gated && let Some(repo) = repo {
        return Error::Gated { repo: repo.to_owned(), with_token };
    }
    if with_token && status == 401 {
        return Error::InvalidToken;
    }
    Error::Status { status, message }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GATED: &str = "Access to model org/m is restricted. You must have access to it and be authenticated to access it. Please log in.";

    #[test]
    fn gated_repos_are_recognized() {
        let e = classify(401, Some("GatedRepo"), GATED.into(), Some("org/m"), false);
        assert!(matches!(&e, Error::Gated { repo, with_token: false } if repo == "org/m"), "{e:?}");
        assert!(e.to_string().contains("ajoute ton jeton"), "{e}");

        let e = classify(403, Some("GatedRepo"), "not in the authorized list".into(), Some("org/m"), true);
        assert!(matches!(e, Error::Gated { with_token: true, .. }), "{e:?}");
        assert!(e.to_string().contains("accepte ses conditions"), "{e}");

        // Without the header, the message is enough.
        let e = classify(403, None, "Access to model org/m is restricted and you are not in the authorized list.".into(), Some("org/m"), true);
        assert!(matches!(e, Error::Gated { with_token: true, .. }), "{e:?}");
    }

    #[test]
    fn refused_tokens_and_other_errors() {
        let e = classify(401, None, "Invalid username or password.".into(), None, true);
        assert!(matches!(e, Error::InvalidToken), "{e:?}");
        assert!(e.to_string().starts_with("Jeton Hugging Face refusé"), "{e}");

        // Anonymous: a missing or private repository answers 401 too; keep the status.
        let e = classify(401, None, "Invalid username or password.".into(), Some("org/missing"), false);
        assert!(matches!(e, Error::Status { status: 401, .. }), "{e:?}");

        let e = classify(404, Some("RepoNotFound"), "Repository not found".into(), Some("org/missing"), true);
        assert!(matches!(e, Error::Status { status: 404, .. }), "{e:?}");

        let e = classify(500, None, "boom".into(), Some("org/m"), true);
        assert!(matches!(e, Error::Status { status: 500, .. }), "{e:?}");
    }
}
