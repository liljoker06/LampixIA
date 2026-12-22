use reqwest::header::{HeaderMap, LINK};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    Family, HF_BASE, ModelKind, Result, authorize, check_with, detail::is_drafter_file, naming::params_from_name,
    token_for,
};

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

    /// Puts the models of several lists in this order.
    fn apply(self, models: &mut [ApiModel]) {
        models.sort_by(|a, b| match self {
            Self::Trending => b.trending.total_cmp(&a.trending),
            Self::Downloads => b.downloads.cmp(&a.downloads),
            Self::Recent => b.last_modified.cmp(&a.last_modified),
            Self::Likes => b.likes.cmp(&a.likes),
        });
    }
}

#[derive(Debug, Clone, Default)]
pub struct SearchQuery {
    pub text: String,
    pub sort: SortBy,
    /// Only these models are answered.
    pub kind: ModelKind,
    /// Where an earlier answer stopped (`SearchResults::next`); `None` for the first page.
    pub after: Option<Next>,
}

/// Where the lists asked of Hugging Face go on, in the order they are asked; `None` for one that
/// is over.
pub type Next = Vec<Option<String>>;

#[derive(Debug, Clone, Default)]
pub struct SearchResults {
    pub models: Vec<ModelSummary>,
    /// How many others matched that Djinio can't run: another kind, an image model of an unknown
    /// family.
    pub hidden: usize,
    /// Image models made for adults, left out unless the user searches for something.
    pub adult: usize,
    /// What to ask for the next page; `None` when there is nothing more.
    pub next: Option<Next>,
}

/// A model as listed by the hub (GGUF repositories only: what local runtimes load).
/// Also read back from the curated catalog (`djinio-knowledge`), which writes it the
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
    #[serde(default)]
    pub kind: ModelKind,
    pub base_model: Option<String>,
    /// Access must be requested on Hugging Face before downloading.
    #[serde(default)]
    pub gated: bool,
    /// Its page says it isn't for all audiences.
    #[serde(default)]
    pub adult: bool,
}

const EXPAND: [&str; 11] = [
    "gguf", "downloads", "likes", "lastModified", "createdAt", "cardData", "pipeline_tag", "gated", "siblings", "tags",
    "trendingScore",
];

/// Models asked of each list at a time. Those of another kind are then left out: Hugging Face
/// can't do it.
const PAGE: &str = "60";

/// Searches GGUF models of one kind, a page at a time. `token` (optional) is sent to huggingface.co only; it
/// adds the user's private repositories to the results.
pub async fn search(client: &reqwest::Client, query: &SearchQuery, token: Option<&str>) -> Result<SearchResults> {
    let (found, next) = if query.kind == ModelKind::Image {
        // Models that also edit pictures are filed under the second task.
        let (making, editing) = tokio::join!(
            list(client, query, 0, Some("text-to-image"), token),
            list(client, query, 1, Some("image-to-image"), token)
        );
        let ((mut found, making), (others, editing)) = (making?, editing?);
        found.extend(others);
        query.sort.apply(&mut found);
        (found, vec![making, editing])
    } else {
        let (found, next) = list(client, query, 0, None, token).await?;
        (found, vec![next])
    };
    let browsing = query.text.trim().is_empty();
    let found = only(query.kind, found.into_iter().map(ApiModel::into_summary).collect(), browsing);
    Ok(SearchResults { next: next.iter().any(Option::is_some).then_some(next), ..found })
}

/// A page of one list, and where the next one starts. `place`: the list's own in `Next`.
async fn list(
    client: &reqwest::Client,
    query: &SearchQuery,
    place: usize,
    task: Option<&str>,
    token: Option<&str>,
) -> Result<(Vec<ApiModel>, Option<String>)> {
    let cursor = match &query.after {
        None => None,
        Some(after) => match after.get(place).and_then(Option::as_deref) {
            None => return Ok((Vec::new(), None)), // this list is over, another goes on
            cursor => cursor,
        },
    };
    let mut params: Vec<(&str, &str)> = vec![
        ("filter", "gguf"),
        ("sort", query.sort.api_field()),
        ("direction", "-1"),
        ("limit", PAGE),
    ];
    params.extend(task.map(|task| ("pipeline_tag", task)));
    params.extend(cursor.map(|cursor| ("cursor", cursor)));
    let text = query.text.trim();
    if !text.is_empty() {
        params.push(("search", text));
    }
    params.extend(EXPAND.iter().map(|e| ("expand[]", *e)));

    let url = format!("{HF_BASE}/api/models");
    let response = authorize(client.get(&url), &url, token).query(&params).send().await?;
    let with_token = token_for(&url, token).is_some();
    let response = check_with(response, None, with_token).await?;
    let next = next_cursor(response.headers());
    Ok((response.json().await?, next))
}

/// The cursor of the next page, from the `Link: <…&cursor=…>; rel="next"` header. Only the cursor:
/// the address itself is always ours.
fn next_cursor(headers: &HeaderMap) -> Option<String> {
    let link = headers.get(LINK)?.to_str().ok()?;
    let next = link.split(',').find(|link| link.contains("rel=\"next\""))?;
    let url = next.split_once('<')?.1.split_once('>')?.0;
    let url = reqwest::Url::parse(url).ok()?;
    url.query_pairs().find(|(key, _)| key == "cursor").map(|(_, cursor)| cursor.into_owned())
}

/// The models to show: of the kind asked, and that Djinio can run. `browsing`: the user asked
/// for nothing in particular.
fn only(kind: ModelKind, mut models: Vec<ModelSummary>, browsing: bool) -> SearchResults {
    let found = models.len();
    models.retain(|model| model.kind == kind && (kind != ModelKind::Image || Family::of_model(model).is_some()));
    let hidden = found - models.len();
    let runnable = models.len();
    models.retain(|model| !(browsing && kind == ModelKind::Image && model.adult));
    let adult = runnable - models.len();
    SearchResults { models, hidden, adult, next: None }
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
    #[serde(default)]
    tags: Vec<String>,
    #[serde(rename = "trendingScore", default)]
    trending: f64,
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
        let architecture = gguf.and_then(|g| g.get("architecture")).and_then(Value::as_str).map(str::to_owned);
        ModelSummary {
            kind: ModelKind::of(self.pipeline_tag.as_deref(), architecture.as_deref()),
            id: self.id,
            author,
            name,
            downloads: self.downloads,
            likes: self.likes,
            last_modified: self.last_modified,
            created_at: self.created_at,
            params: named.or(from_gguf),
            active_params,
            architecture,
            context_length: gguf.and_then(|g| g.get("context_length")).and_then(Value::as_u64),
            license: first_string(card.and_then(|c| c.get("license"))),
            task: self.pipeline_tag,
            base_model: first_string(card.and_then(|c| c.get("base_model"))),
            gated: matches!(self.gated, Value::String(_) | Value::Bool(true)),
            adult: self.tags.iter().any(|tag| tag == "not-for-all-audiences"),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn summary() -> ModelSummary {
        serde_json::from_str::<ApiModel>(r#"{"id": "org/model"}"#).unwrap().into_summary()
    }

    #[test]
    fn only_the_models_of_the_kind_asked_are_answered() {
        let models: Vec<ApiModel> = serde_json::from_str(
            r#"[{"id": "org/Chat", "pipeline_tag": "text-generation"},
                {"id": "org/Qwen-Image-2.1", "pipeline_tag": "text-to-image", "gguf": {"architecture": "qwen_image21"}},
                {"id": "org/Voice", "pipeline_tag": "text-to-speech"},
                {"id": "org/Untold"}, {"id": "org/Third", "pipeline_tag": "image-text-to-text"}]"#,
        )
        .unwrap();
        let all: Vec<ModelSummary> = models.into_iter().map(ApiModel::into_summary).collect();
        let ids = |found: &SearchResults| found.models.iter().map(|m| m.id.clone()).collect::<Vec<_>>();
        let text = only(ModelKind::Text, all.clone(), true);
        assert_eq!((ids(&text).join(" "), text.hidden), ("org/Chat org/Untold org/Third".to_owned(), 2));
        let image = only(ModelKind::Image, all, true);
        assert_eq!((ids(&image), image.hidden), (vec!["org/Qwen-Image-2.1".to_owned()], 4));
    }

    #[test]
    fn the_next_page_is_read_from_the_link_header() {
        let cursor = |link: &str| {
            let mut headers = HeaderMap::new();
            headers.insert(LINK, link.parse().unwrap());
            next_cursor(&headers)
        };
        let next = r#"<https://huggingface.co/api/models?limit=60&cursor=eyJ%3D%3D>; rel="next""#;
        assert_eq!(cursor(next).as_deref(), Some("eyJ=="));
        assert_eq!(cursor(r#"<https://huggingface.co/api/models?cursor=a>; rel="prev""#), None);
        assert_eq!(cursor(r#"<https://huggingface.co/api/models?limit=60>; rel="next""#), None);
        assert_eq!(next_cursor(&HeaderMap::new()), None);
    }

    #[test]
    fn image_models_are_ones_djinio_runs_and_merge_in_order() {
        let mut found: Vec<ApiModel> = serde_json::from_str(
            r#"[{"id": "org/Z-Image-Turbo-GGUF", "pipeline_tag": "text-to-image", "trendingScore": 3},
                {"id": "org/Of-Tomorrow", "pipeline_tag": "text-to-image", "trendingScore": 9},
                {"id": "org/Z-Image-Late-GGUF", "pipeline_tag": "text-to-image", "tags": ["not-for-all-audiences"]},
                {"id": "org/FLUX.2-klein-4B-GGUF", "pipeline_tag": "image-to-image", "trendingScore": 5}]"#,
        )
        .unwrap();
        SortBy::Trending.apply(&mut found);
        let all: Vec<ModelSummary> = found.into_iter().map(ApiModel::into_summary).collect();
        let names = |found: &SearchResults| found.models.iter().map(|m| m.name.clone()).collect::<Vec<_>>();
        let browsed = only(ModelKind::Image, all.clone(), true);
        assert_eq!(names(&browsed), ["FLUX.2-klein-4B-GGUF", "Z-Image-Turbo-GGUF"]);
        assert_eq!((browsed.hidden, browsed.adult), (1, 1));
        let searched = only(ModelKind::Image, all, false);
        assert_eq!((searched.models.len(), searched.hidden, searched.adult), (3, 1, 0));
    }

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
