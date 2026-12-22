//! The model hub: live search of open-weight models on Hugging Face, their
//! quantized variants, what they need, and whether they run on this machine.

mod auth;
mod detail;
mod fit;
mod gguf;
mod kind;
mod logo;
mod naming;
mod picture;
mod search;

use djinio_i18n::tr;

pub use auth::{HfUser, authorize, is_hugging_face, token_for, whoami};
pub use detail::{ModelDetail, RemoteFile, Variant, file_url, file_url_at, model_detail};
pub use fit::{Fit, FitInput, Verdict, estimate, estimated_q4_size};
pub use gguf::{GgufMeta, parse_metadata};
pub use kind::ModelKind;
pub use logo::{Logo, fetch_logo, is_maker, logo_url};
pub use naming::{params_from_name, quant_label};
pub use picture::{Eyes, Family, Part, PartRole, estimate_picture, is_encoder};
pub use search::{ModelSummary, Next, SearchQuery, SearchResults, SortBy, search};

pub const HF_BASE: &str = "https://huggingface.co";

/// Errors from the hub. Messages are shown to the user, in the language of the
/// moment they are displayed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    Http(#[from] reqwest::Error),
    Status { status: u16, message: String },
    Gguf(String),
    /// The repository needs the user's consent on huggingface.co and a token.
    Gated { repo: String, with_token: bool },
    InvalidToken,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = match self {
            Self::Http(error) => tr!(
                "Cannot reach Hugging Face: {error}",
                "Hugging Face injoignable : {error}",
                "No se puede conectar con Hugging Face: {error}",
            ),
            Self::Status { status, message } => tr!(
                "Hugging Face returned {status}: {message}",
                "Hugging Face a répondu {status} : {message}",
                "Hugging Face respondió {status}: {message}",
            ),
            Self::Gguf(reason) => tr!(
                "unreadable GGUF file: {reason}",
                "fichier GGUF illisible : {reason}",
                "archivo GGUF ilegible: {reason}",
            ),
            Self::Gated { with_token: true, .. } => tr!(
                "Your Hugging Face token has no access to this model: accept its terms on its huggingface.co page, then try again.",
                "Votre jeton Hugging Face n'a pas accès à ce modèle : acceptez ses conditions sur sa page huggingface.co, puis réessayez.",
                "Tu token de Hugging Face no tiene acceso a este modelo: acepta sus condiciones en su página de huggingface.co y vuelve a intentarlo.",
            ),
            Self::Gated { with_token: false, .. } => tr!(
                "This model is gated: accept its terms on huggingface.co, then add your Hugging Face token in Settings.",
                "Ce modèle est en accès restreint : acceptez ses conditions sur huggingface.co, puis ajoutez votre jeton Hugging Face dans les Paramètres.",
                "Este modelo es de acceso restringido: acepta sus condiciones en huggingface.co y luego añade tu token de Hugging Face en Ajustes.",
            ),
            Self::InvalidToken => tr!(
                "Hugging Face token refused: check it (the \"read\" permission is enough).",
                "Jeton Hugging Face refusé : vérifiez-le (le droit « read » suffit).",
                "Token de Hugging Face rechazado: revísalo (basta con el permiso «read»).",
            ),
        };
        f.write_str(&text)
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
    use djinio_i18n::{Lang, with_lang};

    use super::*;

    const GATED: &str = "Access to model org/m is restricted. You must have access to it and be authenticated to access it. Please log in.";

    #[test]
    fn gated_repos_are_recognized() {
        let e = classify(401, Some("GatedRepo"), GATED.into(), Some("org/m"), false);
        assert!(matches!(&e, Error::Gated { repo, with_token: false } if repo == "org/m"), "{e:?}");
        assert!(e.to_string().contains("add your Hugging Face token in Settings"), "{e}");
        let fr = with_lang(Lang::Fr, || e.to_string());
        assert!(fr.contains("ajoutez votre jeton Hugging Face dans les Paramètres"), "{fr}");
        let es = with_lang(Lang::Es, || e.to_string());
        assert!(es.contains("añade tu token de Hugging Face en Ajustes"), "{es}");

        let e = classify(403, Some("GatedRepo"), "not in the authorized list".into(), Some("org/m"), true);
        assert!(matches!(e, Error::Gated { with_token: true, .. }), "{e:?}");
        assert!(e.to_string().contains("accept its terms"), "{e}");

        // Without the header, the message is enough.
        let e = classify(403, None, "Access to model org/m is restricted and you are not in the authorized list.".into(), Some("org/m"), true);
        assert!(matches!(e, Error::Gated { with_token: true, .. }), "{e:?}");
    }

    #[test]
    fn refused_tokens_and_other_errors() {
        let e = classify(401, None, "Invalid username or password.".into(), None, true);
        assert!(matches!(e, Error::InvalidToken), "{e:?}");
        assert!(e.to_string().starts_with("Hugging Face token refused"), "{e}");
        let fr = with_lang(Lang::Fr, || e.to_string());
        assert!(fr.starts_with("Jeton Hugging Face refusé : vérifiez-le"), "{fr}");

        // Anonymous: a missing or private repository answers 401 too; keep the status.
        let e = classify(401, None, "Invalid username or password.".into(), Some("org/missing"), false);
        assert!(matches!(e, Error::Status { status: 401, .. }), "{e:?}");

        let e = classify(404, Some("RepoNotFound"), "Repository not found".into(), Some("org/missing"), true);
        assert!(matches!(e, Error::Status { status: 404, .. }), "{e:?}");

        let e = classify(500, None, "boom".into(), Some("org/m"), true);
        assert!(matches!(e, Error::Status { status: 500, .. }), "{e:?}");
    }
}
