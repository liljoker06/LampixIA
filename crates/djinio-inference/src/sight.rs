//! Whether a model can look at pictures, as the server that runs it tells.

use serde_json::{Value, json};

use crate::{
    Endpoint, RuntimeKind,
    window::{ASK_TIMEOUT, find, get, root},
};

/// `None`: the server doesn't say. Sending it a picture tells.
pub async fn sees_pictures(client: &reqwest::Client, endpoint: &Endpoint, model: &str) -> Option<bool> {
    let url = |path: &str| format!("{}{path}", root(endpoint));
    match endpoint.kind {
        RuntimeKind::LlamaCpp => told_by_llama(&get(client, &url("/props")).await?),
        RuntimeKind::Ollama => {
            let request = client.post(url("/api/show")).json(&json!({ "model": model })).timeout(ASK_TIMEOUT);
            told_by_ollama(&request.send().await.ok()?.error_for_status().ok()?.json().await.ok()?)
        }
        RuntimeKind::LmStudio => {
            // LM Studio 0.4 replaced its first API; older versions only know that one.
            for path in ["/api/v1/models", "/api/v0/models"] {
                if let Some(answer) = get(client, &url(path)).await
                    && let Some(sees) = told_by_lm_studio(&answer, model)
                {
                    return Some(sees);
                }
            }
            None
        }
        RuntimeKind::StableDiffusionCpp => Some(false),
        RuntimeKind::Vllm | RuntimeKind::Custom => None,
    }
}

fn told_by_llama(props: &Value) -> Option<bool> {
    props["modalities"]["vision"].as_bool()
}

fn told_by_ollama(show: &Value) -> Option<bool> {
    Some(show["capabilities"].as_array()?.iter().any(|capability| capability == "vision"))
}

fn told_by_lm_studio(answer: &Value, model: &str) -> Option<bool> {
    if let Some(entry) = find(&answer["data"], &["id"], model) {
        return Some(entry["type"].as_str()? == "vlm");
    }
    // The model can go by its key, or by the id of the instance loaded.
    let entry = answer["models"]
        .as_array()?
        .iter()
        .find(|entry| entry["key"] == model || find(&entry["loaded_instances"], &["id"], model).is_some())?;
    entry["capabilities"]["vision"].as_bool()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_each_server_tells() {
        assert_eq!(told_by_llama(&json!({ "modalities": { "vision": true, "audio": false } })), Some(true));
        assert_eq!(told_by_llama(&json!({ "modalities": { "vision": false } })), Some(false));
        assert_eq!(told_by_llama(&json!({ "n_ctx": 1 })), None, "an older version");

        assert_eq!(told_by_ollama(&json!({ "capabilities": ["completion", "vision"] })), Some(true));
        assert_eq!(told_by_ollama(&json!({ "capabilities": ["completion", "tools"] })), Some(false));
        assert_eq!(told_by_ollama(&json!({ "details": {} })), None);

        let studio = json!({ "models": [
            { "key": "google/gemma-4", "capabilities": { "vision": true },
              "loaded_instances": [{ "id": "gemma" }] },
            { "key": "deepseek-r1", "capabilities": { "vision": false }, "loaded_instances": [] },
        ] });
        assert_eq!(told_by_lm_studio(&studio, "google/gemma-4"), Some(true));
        assert_eq!(told_by_lm_studio(&studio, "gemma"), Some(true), "by its instance");
        assert_eq!(told_by_lm_studio(&studio, "deepseek-r1"), Some(false));
        assert_eq!(told_by_lm_studio(&studio, "other"), None);
        let old = json!({ "data": [{ "id": "qwen-vl", "type": "vlm" }, { "id": "phi", "type": "llm" }] });
        assert_eq!(told_by_lm_studio(&old, "qwen-vl"), Some(true));
        assert_eq!(told_by_lm_studio(&old, "phi"), Some(false));
    }
}
