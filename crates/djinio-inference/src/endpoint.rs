use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{Result, chat::check_status};

/// Local runtimes Djinio knows how to find.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RuntimeKind {
    Ollama,
    LmStudio,
    LlamaCpp,
    /// Makes pictures, over an API of its own: nothing here talks to it.
    StableDiffusionCpp,
    Vllm,
    Custom,
}

/// A server exposing the OpenAI-compatible API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Endpoint {
    pub id: String,
    pub kind: RuntimeKind,
    pub name: String,
    /// Base URL of the API, `/v1` included.
    pub base_url: String,
}

impl Endpoint {
    pub fn new(
        id: impl Into<String>,
        kind: RuntimeKind,
        name: impl Into<String>,
        base_url: impl Into<String>,
    ) -> Self {
        Self { id: id.into(), kind, name: name.into(), base_url: base_url.into() }
    }

    pub(crate) fn url(&self, path: &str) -> String {
        format!("{}/{}", self.base_url.trim_end_matches('/'), path.trim_start_matches('/'))
    }
}

/// Default addresses of the common local runtimes.
pub fn default_endpoints() -> Vec<Endpoint> {
    vec![
        Endpoint::new("ollama", RuntimeKind::Ollama, "Ollama", "http://127.0.0.1:11434/v1"),
        Endpoint::new("lm-studio", RuntimeKind::LmStudio, "LM Studio", "http://127.0.0.1:1234/v1"),
        Endpoint::new("llama-cpp", RuntimeKind::LlamaCpp, "llama.cpp", "http://127.0.0.1:8080/v1"),
        Endpoint::new("vllm", RuntimeKind::Vllm, "vLLM", "http://127.0.0.1:8000/v1"),
    ]
}

/// What a probe found on an endpoint.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EndpointStatus {
    pub endpoint: Endpoint,
    pub online: bool,
    pub models: Vec<String>,
    pub error: Option<String>,
}

const PROBE_TIMEOUT: Duration = Duration::from_millis(1500);

/// Lists the models an endpoint serves (`GET /models`).
pub async fn list_models(client: &reqwest::Client, endpoint: &Endpoint) -> Result<Vec<String>> {
    #[derive(Deserialize)]
    struct ModelList {
        data: Vec<ModelEntry>,
    }
    #[derive(Deserialize)]
    struct ModelEntry {
        id: String,
    }

    let response = client.get(endpoint.url("models")).timeout(PROBE_TIMEOUT).send().await?;
    let list: ModelList = check_status(response).await?.json().await?;
    let mut ids: Vec<String> = list.data.into_iter().map(|m| m.id).collect();
    ids.sort();
    ids.dedup();
    Ok(ids)
}

/// Checks whether an endpoint answers, and with which models.
pub async fn probe(client: &reqwest::Client, endpoint: &Endpoint) -> EndpointStatus {
    match list_models(client, endpoint).await {
        Ok(models) => EndpointStatus { endpoint: endpoint.clone(), online: true, models, error: None },
        Err(error) => EndpointStatus {
            endpoint: endpoint.clone(),
            online: false,
            models: Vec::new(),
            error: Some(error.to_string()),
        },
    }
}

/// Probes every endpoint concurrently.
pub async fn discover(client: &reqwest::Client, endpoints: &[Endpoint]) -> Vec<EndpointStatus> {
    futures_util::future::join_all(endpoints.iter().map(|e| probe(client, e))).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_joins_without_double_slashes() {
        let e = Endpoint::new("x", RuntimeKind::Custom, "X", "http://h:1/v1/");
        assert_eq!(e.url("/models"), "http://h:1/v1/models");
        assert_eq!(e.url("chat/completions"), "http://h:1/v1/chat/completions");
    }

    #[test]
    fn default_endpoint_ids_are_unique() {
        let mut ids: Vec<_> = default_endpoints().into_iter().map(|e| e.id).collect();
        let total = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), total);
    }
}
