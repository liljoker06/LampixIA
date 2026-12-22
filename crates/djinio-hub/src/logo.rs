//! The logo of who made a model: the picture its organization chose on Hugging Face.

use reqwest::{Client, StatusCode, header::CONTENT_TYPE};
use serde::Deserialize;

use crate::{Error, HF_BASE, Result, check_with};

/// They weigh a few kilobytes: anything far bigger is no logo.
const MAX_BYTES: usize = 512 * 1024;
const TYPES: &[&str] = &["image/png", "image/jpeg", "image/webp", "image/gif", "image/avif", "image/svg+xml"];

pub struct Logo {
    /// Its media type, one of `TYPES`.
    pub kind: String,
    pub bytes: Vec<u8>,
}

/// A name an organization can have: it becomes a part of an address, and of a file's name.
pub fn is_maker(name: &str) -> bool {
    (1..=96).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && !name.contains("..")
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Where an organization's logo is now: the address changes with the picture. `None` when it has
/// none, or for the account of a person, whose picture is not a logo.
pub async fn logo_url(client: &Client, maker: &str) -> Result<Option<String>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Avatar {
        avatar_url: Option<String>,
    }
    if !is_maker(maker) {
        return Ok(None);
    }
    let response = client.get(format!("{HF_BASE}/api/organizations/{maker}/avatar")).send().await?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let avatar: Avatar = check_with(response, None, false).await?.json().await?;
    Ok(avatar.avatar_url.filter(|url| is_from_hugging_face(url)))
}

/// Downloads a logo. `None` when what comes is no picture, or is too big for one.
pub async fn fetch_logo(client: &Client, url: &str) -> Result<Option<Logo>> {
    if !is_from_hugging_face(url) {
        return Ok(None);
    }
    let mut response = client.get(url).send().await?;
    if !response.status().is_success() {
        return Err(Error::Status { status: response.status().as_u16(), message: "logo".to_owned() });
    }
    let kind = response.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default();
    let kind = kind.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    if !TYPES.contains(&kind.as_str()) {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if bytes.len() + chunk.len() > MAX_BYTES {
            return Ok(None);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(Some(Logo { kind, bytes }))
}

/// Hugging Face's own hosts, pictures included (`cdn-avatars.huggingface.co`).
fn is_from_hugging_face(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|url| {
        url.scheme() == "https"
            && url.port().is_none()
            && url.host_str().is_some_and(|host| host == "huggingface.co" || host.ends_with(".huggingface.co"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_can_be_asked_for() {
        assert!(["Qwen", "deepseek-ai", "01-ai", "black-forest-labs", "a.b_c"].into_iter().all(is_maker));
        assert!(["", "../x", "a/b", "a..b", ".hidden", "a b", "é", "a?b", "a\\b"].into_iter().all(|name| !is_maker(name)));
        assert!(!is_maker(&"a".repeat(97)));
    }

    #[test]
    fn logos_only_come_from_hugging_face() {
        assert!(is_from_hugging_face("https://cdn-avatars.huggingface.co/v1/x.png"));
        for url in
            ["http://cdn-avatars.huggingface.co/x", "https://huggingface.co.evil.com/x", "https://evilhuggingface.co/x", "https://huggingface.co:8/x", "x"]
        {
            assert!(!is_from_hugging_face(url), "{url}");
        }
    }
}
