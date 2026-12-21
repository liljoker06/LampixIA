//! The Hugging Face access token: sent to `https://huggingface.co`, and only there.
//!
//! The token is optional. It opens gated models (once the user accepted their
//! conditions on huggingface.co) and private ones. File downloads answer with a
//! redirect to a CDN on another host: reqwest drops `Authorization` on any redirect
//! to another host, port or scheme, so the token never reaches the CDN. Keep the
//! client's default redirect policy for that reason.

use reqwest::RequestBuilder;
use serde::{Deserialize, Serialize};

use crate::{Error, HF_BASE, Result, check_with};

const HF_HOST: &str = "huggingface.co";

/// Whether `url` is an `https://huggingface.co/…` URL: exact host (no subdomain,
/// no look-alike, no user info trick), HTTPS, default port.
pub fn is_hugging_face(url: &str) -> bool {
    reqwest::Url::parse(url)
        .is_ok_and(|u| u.scheme() == "https" && u.host_str() == Some(HF_HOST) && u.port().is_none())
}

/// The token to send with a request to `url`: the token for Hugging Face URLs,
/// `None` for anything else or for an empty token.
pub fn token_for<'a>(url: &str, token: Option<&'a str>) -> Option<&'a str> {
    let token = token.map(str::trim).filter(|t| !t.is_empty())?;
    is_hugging_face(url).then_some(token)
}

/// Adds `Authorization: Bearer …` to a request for `url` when it goes to Hugging
/// Face; leaves any other request untouched. The header is marked sensitive, so it
/// never shows in `Debug` output.
pub fn authorize(request: RequestBuilder, url: &str, token: Option<&str>) -> RequestBuilder {
    match token_for(url, token) {
        Some(token) => request.bearer_auth(token),
        None => request,
    }
}

/// The account a token belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HfUser {
    /// User name, e.g. "jdoe".
    pub name: String,
    #[serde(default)]
    pub fullname: Option<String>,
}

/// Checks a token and tells whose it is (`GET /api/whoami-v2`).
/// A refused token gives `Error::InvalidToken`.
pub async fn whoami(client: &reqwest::Client, token: &str) -> Result<HfUser> {
    let url = format!("{HF_BASE}/api/whoami-v2");
    if token_for(&url, Some(token)).is_none() {
        return Err(Error::InvalidToken);
    }
    let response = authorize(client.get(&url), &url, Some(token)).send().await?;
    Ok(check_with(response, None, true).await?.json().await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_hugging_face_gets_the_token() {
        let hf = "https://huggingface.co/org/repo/resolve/main/model.gguf";
        assert_eq!(token_for(hf, Some("hf_abc")), Some("hf_abc"));
        assert_eq!(token_for("https://huggingface.co:443/api/models", Some("hf_abc")), Some("hf_abc"));
        for url in [
            "http://huggingface.co/api/models",               // not HTTPS
            "https://huggingface.co:8443/api/models",         // other port
            "https://cdn-lfs.huggingface.co/repos/x",         // subdomain (CDN)
            "https://cas-bridge.xethub.hf.co/xet-bridge/x",   // CDN on another domain
            "https://huggingface.co.evil.example/api/models", // look-alike
            "https://huggingface.co@evil.example/api/models", // user info trick
            "https://api.github.com/repos/ggml-org/llama.cpp/releases",
            "http://127.0.0.1:11434/api/pull",
            "not a url",
        ] {
            assert_eq!(token_for(url, Some("hf_abc")), None, "{url}");
        }
    }

    #[test]
    fn empty_tokens_are_ignored_and_tokens_are_trimmed() {
        let url = "https://huggingface.co/api/models";
        assert_eq!(token_for(url, None), None);
        assert_eq!(token_for(url, Some("")), None);
        assert_eq!(token_for(url, Some("   ")), None);
        assert_eq!(token_for(url, Some(" hf_abc\n")), Some("hf_abc"));
    }

    #[test]
    fn authorize_sets_a_sensitive_bearer_header_for_hugging_face_only() {
        let client = reqwest::Client::new();
        let hf = "https://huggingface.co/api/models";
        let request = authorize(client.get(hf), hf, Some("hf_secret")).build().unwrap();
        let value = request.headers().get(reqwest::header::AUTHORIZATION).unwrap();
        assert_eq!(value.to_str().unwrap(), "Bearer hf_secret");
        assert!(value.is_sensitive());
        assert!(!format!("{request:?}").contains("hf_secret"));

        let other = "https://api.github.com/repos/ggml-org/llama.cpp/releases";
        let request = authorize(client.get(other), other, Some("hf_secret")).build().unwrap();
        assert!(request.headers().get(reqwest::header::AUTHORIZATION).is_none());
    }

    #[test]
    fn whoami_reads_the_user_and_ignores_the_rest() {
        let user: HfUser = serde_json::from_str(
            r#"{"type": "user", "name": "jdoe", "fullname": "J. Doe", "email": "x@example.com", "auth": {}}"#,
        )
        .unwrap();
        assert_eq!(user, HfUser { name: "jdoe".into(), fullname: Some("J. Doe".into()) });
    }
}
