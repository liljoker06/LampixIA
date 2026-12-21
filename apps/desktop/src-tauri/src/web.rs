//! Where the model's web searches go: the app's own metasearch engine (the
//! default: no account, no key, no quota) or the user's SearXNG instance.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, anyhow};
use djinio_i18n::tr;
use djinio_web::SearchSource;
use serde::{Deserialize, Serialize};
use tauri::State;
use url::Url;

use crate::{error::CmdResult, state::AppState};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WebSource {
    /// The built-in metasearch engine.
    #[default]
    BuiltIn,
    /// The user's own SearXNG instance.
    Searxng,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebSettings {
    #[serde(default)]
    pub source: WebSource,
    /// Kept even while the built-in engine is chosen, so switching back is one click.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub searxng_url: Option<String>,
}

impl WebSettings {
    /// Where to search. A SearXNG choice without a valid address falls back to the
    /// built-in engine rather than failing every search.
    pub fn search_source(&self) -> SearchSource {
        match (self.source, self.searxng_url.as_deref().and_then(|url| parse_url(url).ok())) {
            (WebSource::Searxng, Some(url)) => SearchSource::Searxng(url),
            _ => SearchSource::BuiltIn,
        }
    }
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("web.json")
}

/// The saved settings, or the defaults when there are none (or they cannot be read).
pub fn load(data_dir: &Path) -> WebSettings {
    fs::read_to_string(file(data_dir))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn parse_url(text: &str) -> anyhow::Result<Url> {
    let url = Url::parse(text.trim()).map_err(|error| {
        anyhow!(tr!(
            "This is not a valid address: {error}",
            "Cette adresse n'est pas valide : {error}",
            "Esta dirección no es válida: {error}",
        ))
    })?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(anyhow!(tr!(
            "The SearXNG address must start with http:// or https://.",
            "L'adresse de SearXNG doit commencer par http:// ou https://.",
            "La dirección de SearXNG debe empezar por http:// o https://.",
        )));
    }
    Ok(url)
}

#[tauri::command]
pub fn web_settings(state: State<'_, AppState>) -> WebSettings {
    load(&state.data_dir)
}

#[tauri::command]
pub fn web_set_settings(state: State<'_, AppState>, settings: WebSettings) -> CmdResult<()> {
    let mut settings = settings;
    settings.searxng_url = settings.searxng_url.map(|url| url.trim().to_owned()).filter(|url| !url.is_empty());
    if settings.source == WebSource::Searxng {
        let url = settings.searxng_url.as_deref().ok_or_else(|| {
            anyhow!(tr!(
                "Enter the address of your SearXNG instance.",
                "Indiquez l'adresse de votre instance SearXNG.",
                "Indica la dirección de tu instancia de SearXNG.",
            ))
        })?;
        parse_url(url)?;
    }
    let text = serde_json::to_string_pretty(&settings)?;
    fs::create_dir_all(&state.data_dir).and_then(|()| fs::write(file(&state.data_dir), text)).context(tr!(
        "Couldn't save the web search settings",
        "Impossible d'enregistrer les réglages de la recherche web",
        "No se pudieron guardar los ajustes de búsqueda web",
    ))?;
    Ok(())
}

/// For the "Test" button: runs a tiny search on the given instance.
#[tauri::command]
pub async fn web_test_searxng(state: State<'_, AppState>, url: String) -> CmdResult<()> {
    let url = parse_url(&url)?;
    state.web.check_searxng(&url).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_to_the_built_in_engine() {
        let dir = std::env::temp_dir().join(format!("djinio-web-settings-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(load(&dir), WebSettings::default());
        assert!(matches!(WebSettings::default().search_source(), SearchSource::BuiltIn));
    }

    #[test]
    fn searxng_needs_a_valid_address() {
        let searxng = |url: &str| WebSettings { source: WebSource::Searxng, searxng_url: Some(url.into()) };
        assert!(matches!(searxng("http://localhost:8888").search_source(), SearchSource::Searxng(_)));
        assert!(matches!(searxng("not a url").search_source(), SearchSource::BuiltIn));
        assert!(matches!(searxng("ftp://example.org").search_source(), SearchSource::BuiltIn));
        let chosen_off = WebSettings { source: WebSource::BuiltIn, searxng_url: Some("http://localhost:8888".into()) };
        assert!(matches!(chosen_off.search_source(), SearchSource::BuiltIn));
    }

    #[test]
    fn settings_round_trip_in_camel_case() {
        let settings = WebSettings { source: WebSource::Searxng, searxng_url: Some("http://localhost:8888".into()) };
        let json = serde_json::to_value(&settings).unwrap();
        assert_eq!(json, serde_json::json!({ "source": "searxng", "searxngUrl": "http://localhost:8888" }));
        assert_eq!(serde_json::from_value::<WebSettings>(json).unwrap(), settings);
    }
}
