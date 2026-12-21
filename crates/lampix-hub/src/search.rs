use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{HF_BASE, Result, authorize, check_with, detail::is_drafter_file, naming::params_from_name, token_for};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SortBy {
    /// What the community is downloading right now.
    #[default]
    Trending,
    Downloads,
    /// Most recently updated: the newest releases.
    Recent,
    Likes,
}

impl SortBy {
    fn api_field(self) -> &'static str {
        match self {
            Self::Trending => "trendingScore",
            Self::Downloads => "downloads",
            Self::Recent => "lastModified",
            Self::Likes => "likes",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SearchQuery {
    pub text: String,
    pub sort: SortBy,
    pub limit: u32,
}

/// A model as listed by the hub (GGUF repositories only: what local runtimes load).
/// Also read back from the curated catalog (`lampix-knowledge`), which writes it the
/// same way: missing counters read as 0.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSummary {
    pub id: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub downloads: u64,
    #[serde(default)]
    pub likes: u64,
    pub last_modified: Option<String>,
    pub created_at: Option<String>,
    pub params: Option<u64>,
    /// Parameters used per token by mixture-of-experts models (`35B-A3B` → 3B).
    pub active_params: Option<u64>,
    pub architecture: Option<String>,
    pub context_length: Option<u64>,
    pub license: Option<String>,
    /// `text-generation`, `image-text-to-text`…
    pub task: Option<String>,
    pub base_model: Option<String>,
    /// Access must be requested on Hugging Face before downloading.
    #[serde(default)]
    pub gated: bool,
}

const EXPAND: [&str; 9] =
    ["gguf", "downloads", "likes", "lastModified", "createdAt", "cardData", "pipeline_tag", "gated", "siblings"];

/// Searches GGUF models. `token` (optional) is sent to huggingface.co only; it adds
/// the user's private repositories to the results.
pub async fn search(client: &reqwest::Client, query: &SearchQuery, token: Option<&str>) -> Result<Vec<ModelSummary>> {
    let limit = query.limit.clamp(1, 100).to_string();
    let mut params: Vec<(&str, &str)> = vec![
        ("filter", "gguf"),
        ("sort", query.sort.api_field()),
        ("direction", "-1"),
        ("limit", limit.as_str()),
    ];
    let text = query.text.trim();
    if !text.is_empty() {
        params.push(("search", text));
    }
    params.extend(EXPAND.iter().map(|e| ("expand[]", *e)));

    let url = format!("{HF_BASE}/api/models");
    let response = authorize(client.get(&url), &url, token).query(&params).send().await?;
    let with_token = token_for(&url, token).is_some();
    let models: Vec<ApiModel> = check_with(response, None, with_token).await?.json().await?;
    Ok(models.into_iter().map(ApiModel::into_summary).collect())
}

/// The fields we read from `/api/models`. Hugging Face is lenient with types
/// (a license can be a string or a list), so loose values are read with care.
#[derive(Debug, Deserialize)]
pub(crate) struct ApiModel {
    pub id: String,
    #[serde(default)]
    downloads: u64,
    #[serde(default)]
    likes: u64,
    #[serde(rename = "lastModified")]
    last_modified: Option<String>,
    #[serde(rename = "createdAt")]
    created_at: Option<String>,
    gguf: Option<Value>,
    #[serde(rename = "cardData")]
    card_data: Option<Value>,
    pipeline_tag: Option<String>,
    #[serde(default)]
    gated: Value,
    #[serde(default)]
    pub siblings: Vec<ApiSibling>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ApiSibling {
    pub rfilename: String,
    pub size: Option<u64>,
    pub lfs: Option<ApiLfs>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ApiLfs {
    pub sha256: Option<String>,
}

fn first_string(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(s) => Some(s.clone()),
        Value::Array(items) => items.iter().find_map(|v| v.as_str().map(str::to_owned)),
        _ => None,
    }
}

impl ApiModel {
    pub(crate) fn into_summary(self) -> ModelSummary {
        let (author, name) = match self.id.split_once('/') {
            Some((a, n)) => (a.to_owned(), n.to_owned()),
            None => (String::new(), self.id.clone()),
        };
        let gguf = self.gguf.as_ref();
        let card = self.card_data.as_ref();
        let (named, active_params) = params_from_name(&name);
        // The name is the clearest source ("35B"); the GGUF total also counts
        // vision encoders and draft heads, and in a repo that ships a speculative
        // drafter it may be the drafter's own: unknown beats wrong.
        let from_gguf = gguf
            .and_then(|g| g.get("total"))
            .and_then(Value::as_u64)
            .filter(|&t| t > 100_000_000)
            .filter(|_| !self.siblings.iter().any(|s| is_drafter_file(&s.rfilename)));
        ModelSummary {
            id: self.id,
            author,
            name,
            downloads: self.downloads,
            likes: self.likes,
            last_modified: self.last_modified,
            created_at: self.created_at,
            params: named.or(from_gguf),
            active_params,
            architecture: gguf.and_then(|g| g.get("architecture")).and_then(Value::as_str).map(str::to_owned),
            context_length: gguf.and_then(|g| g.get("context_length")).and_then(Value::as_u64),
            license: first_string(card.and_then(|c| c.get("license"))),
            task: self.pipeline_tag,
            base_model: first_string(card.and_then(|c| c.get("base_model"))),
            gated: matches!(self.gated, Value::String(_) | Value::Bool(true)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_the_gguf_total_when_the_repo_ships_a_drafter() {
        let model: ApiModel = serde_json::from_str(
            r#"{"id": "org/Big-Flash-GGUF", "gguf": {"total": 114925568000},
                "siblings": [{"rfilename": "Big-Flash-DSpark.gguf"}, {"rfilename": "Big-Flash-Q3_K.gguf"}]}"#,
        )
        .unwrap();
        assert_eq!(model.into_summary().params, None);
    }

    #[test]
    fn reads_a_search_result() {
        let json = r#"{
            "id": "unsloth/Qwen4-35B-A3B-GGUF", "downloads": 10, "likes": 2,
            "lastModified": "2026-12-09T11:43:14.000Z",
            "gguf": {"total": 56376690560, "architecture": "qwen4exp", "context_length": 1048576},
            "cardData": {"license": "apache-2.0", "base_model": ["Qwen/Qwen4-35B-A3B"]},
            "pipeline_tag": "image-text-to-text", "gated": false
        }"#;
        let model: ApiModel = serde_json::from_str(json).unwrap();
        let s = model.into_summary();
        assert_eq!((s.author.as_str(), s.name.as_str()), ("unsloth", "Qwen4-35B-A3B-GGUF"));
        assert_eq!(s.params, Some(35_000_000_000));
        assert_eq!(s.active_params, Some(3_000_000_000));
        assert_eq!(s.context_length, Some(1_048_576));
        assert_eq!(s.license.as_deref(), Some("apache-2.0"));
        assert_eq!(s.base_model.as_deref(), Some("Qwen/Qwen4-35B-A3B"));
        assert!(!s.gated);
    }

    #[test]
    fn tolerates_missing_and_odd_fields() {
        let model: ApiModel =
            serde_json::from_str(r#"{"id": "solo", "gguf": {"total": 26817024}, "gated": "manual"}"#).unwrap();
        let s = model.into_summary();
        assert_eq!(s.author, "");
        assert_eq!(s.params, None); // 26M from GGUF is not credible for an LLM repo
        assert!(s.gated);
    }
}
