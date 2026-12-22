//! The logos of the model hub, kept on the disk: each is asked for again after a day, so it
//! follows the one its maker shows.

use std::{
    fs,
    path::{Path, PathBuf},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use djinio_core::now_ms;
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::{error::CmdResult, state::AppState};

/// Before the maker's logo is looked at again.
const FRESH_MS: u64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct Kept {
    checked_at: u64,
    /// Where it came from: another address means another picture. `None`: the maker has no logo.
    url: Option<String>,
    /// The picture itself, as a `data:` URL.
    image: Option<String>,
}

impl Kept {
    /// A clock set back must not keep a logo for ever.
    fn is_fresh(&self, now: u64) -> bool {
        self.checked_at <= now && now - self.checked_at < FRESH_MS
    }
}

/// The prefix keeps clear of the names Windows reserves, such as "con".
fn file_of(data_dir: &Path, maker: &str) -> PathBuf {
    data_dir.join("logos").join(format!("logo-{}.json", maker.to_ascii_lowercase()))
}

fn read(path: &Path) -> Option<Kept> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// Only a copy: one that can't be written is asked for again.
fn keep(path: &Path, kept: &Kept) {
    let written = path.parent().map(fs::create_dir_all).transpose().and_then(|_| fs::write(path, serde_json::to_vec(kept)?));
    if let Err(error) = written {
        eprintln!("djinio: logo not kept: {error}");
    }
}

/// The logo of a model's maker (an organization on Hugging Face) as a `data:` URL, if it has one.
/// Asked by the hub alone, which the user opened.
#[tauri::command]
pub async fn maker_logo(state: State<'_, AppState>, maker: String) -> CmdResult<Option<String>> {
    if !djinio_hub::is_maker(&maker) {
        return Ok(None);
    }
    let path = file_of(&state.data_dir, &maker);
    let kept = read(&path);
    if let Some(kept) = kept.as_ref().filter(|kept| kept.is_fresh(now_ms())) {
        return Ok(kept.image.clone());
    }
    match latest(&state.http, &maker, kept.as_ref()).await {
        Ok(latest) => {
            keep(&path, &latest);
            Ok(latest.image)
        }
        // Offline: the last one known is better than none.
        Err(_) => Ok(kept.and_then(|kept| kept.image)),
    }
}

async fn latest(client: &reqwest::Client, maker: &str, kept: Option<&Kept>) -> djinio_hub::Result<Kept> {
    let url = djinio_hub::logo_url(client, maker).await?;
    let image = match (&url, kept) {
        (None, _) => None,
        (Some(_), Some(kept)) if kept.url == url => kept.image.clone(),
        (Some(url), _) => djinio_hub::fetch_logo(client, url)
            .await?
            .map(|logo| format!("data:{};base64,{}", logo.kind, STANDARD.encode(logo.bytes))),
    };
    Ok(Kept { checked_at: now_ms(), url, image })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_logo_is_kept_and_looked_at_again_after_a_day() {
        let dir = std::env::temp_dir().join(format!("djinio-logos-{}", djinio_core::new_id()));
        let path = file_of(&dir, "Qwen");
        assert!(read(&path).is_none());
        let kept = Kept { checked_at: 1_000, url: Some("https://x".into()), image: Some("data:".into()) };
        keep(&path, &kept);
        assert_eq!(read(&path), Some(kept.clone()));
        assert!(kept.is_fresh(1_000 + FRESH_MS - 1));
        assert!(!kept.is_fresh(1_000 + FRESH_MS));
        assert!(!kept.is_fresh(999), "the clock was set back");
        fs::remove_dir_all(dir).unwrap();
    }
}
