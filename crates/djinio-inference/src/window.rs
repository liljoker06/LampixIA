//! How many tokens a model can hold on the server that runs it: its context window as
//! loaded, which is often much shorter than what the model was trained for.

use std::time::Duration;

use serde_json::Value;

use crate::{Endpoint, RuntimeKind};

/// These servers answer from memory: a slow one must not hold up the message.
pub(crate) const ASK_TIMEOUT: Duration = Duration::from_secs(2);
/// Loading a big model from a slow disk takes minutes.
const LOAD_TIMEOUT: Duration = Duration::from_secs(600);

/// The context window of `model` as the server has it loaded, in tokens. `None` when the
/// server does not say, or has not loaded the model yet.
pub async fn context_window(client: &reqwest::Client, endpoint: &Endpoint, model: &str) -> Option<u32> {
    // LM Studio 0.4 replaced its first API; older versions only know that one.
    let paths: &[&str] = match endpoint.kind {
        RuntimeKind::Ollama => &["/api/ps"],
        RuntimeKind::LmStudio => &["/api/v1/models", "/api/v0/models"],
        RuntimeKind::LlamaCpp => &["/props"],
        RuntimeKind::StableDiffusionCpp => &[],
        RuntimeKind::Vllm | RuntimeKind::Custom => &["/v1/models"],
    };
    for path in paths {
        if let Some(answer) = get(client, &format!("{}{path}", root(endpoint))).await
            && let Some(tokens) = tokens_in(endpoint.kind, &answer, model)
        {
            return u32::try_from(tokens).ok().filter(|&n| n > 0);
        }
    }
    None
}

pub(crate) async fn get(client: &reqwest::Client, url: &str) -> Option<Value> {
    client.get(url).timeout(ASK_TIMEOUT).send().await.ok()?.error_for_status().ok()?.json().await.ok()
}

fn tokens_in(kind: RuntimeKind, answer: &Value, model: &str) -> Option<u64> {
    match kind {
        RuntimeKind::Ollama => find(&answer["models"], &["name", "model"], model)?["context_length"].as_u64(),
        // The model can go by its key, or by the id of the instance loaded.
        RuntimeKind::LmStudio => match find(&answer["data"], &["id"], model) {
            Some(entry) => entry["loaded_context_length"].as_u64(),
            None => answer["models"].as_array()?.iter().find_map(|entry| {
                let instances = &entry["loaded_instances"];
                let loaded = find(instances, &["id"], model)
                    .or_else(|| if entry["key"] == model { instances.get(0) } else { None })?;
                loaded["config"]["context_length"].as_u64()
            }),
        },
        RuntimeKind::LlamaCpp => answer["default_generation_settings"]["n_ctx"].as_u64(),
        RuntimeKind::StableDiffusionCpp => None,
        RuntimeKind::Vllm | RuntimeKind::Custom => find(&answer["data"], &["id"], model)?["max_model_len"].as_u64(),
    }
}

/// Asks Ollama to load the model without generating anything, so that [`context_window`]
/// can tell its size. Costs nothing: the message about to be sent would load it anyway.
/// Other servers have no such request, and do nothing here.
pub async fn preload(client: &reqwest::Client, endpoint: &Endpoint, model: &str) {
    if endpoint.kind != RuntimeKind::Ollama {
        return;
    }
    let request = client
        .post(format!("{}/api/generate", root(endpoint)))
        .json(&serde_json::json!({ "model": model, "stream": false }))
        .timeout(LOAD_TIMEOUT);
    // A failure shows up on the message itself, with the server's own words.
    if let Ok(response) = request.send().await {
        let _ = response.bytes().await;
    }
}

/// The server's address without the `/v1` of its OpenAI-compatible API.
pub(crate) fn root(endpoint: &Endpoint) -> &str {
    let base = endpoint.base_url.trim_end_matches('/');
    base.strip_suffix("/v1").unwrap_or(base)
}

/// The entry of `list` whose name is `model`. Ollama's `:latest` can be left out.
pub(crate) fn find<'a>(list: &'a Value, keys: &[&str], model: &str) -> Option<&'a Value> {
    let same = |name: &str| {
        let bare = |n: &str| n.strip_suffix(":latest").unwrap_or(n).to_owned();
        bare(name) == bare(model)
    };
    list.as_array()?.iter().find(|entry| keys.iter().any(|key| entry[*key].as_str().is_some_and(same)))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_the_size_each_server_gives() {
        let ollama = json!({ "models": [{ "name": "qwen3:8b", "model": "qwen3:8b", "context_length": 8192 }] });
        assert_eq!(tokens_in(RuntimeKind::Ollama, &ollama, "qwen3:8b"), Some(8192));
        assert_eq!(tokens_in(RuntimeKind::Ollama, &json!({ "models": [] }), "qwen3:8b"), None, "not loaded yet");

        let studio = json!({ "models": [
            { "key": "deepseek-r1", "loaded_instances": [], "max_context_length": 131_072 },
            { "key": "google/gemma-4", "loaded_instances": [{ "id": "gemma", "config": { "context_length": 4096 } }] },
        ] });
        assert_eq!(tokens_in(RuntimeKind::LmStudio, &studio, "google/gemma-4"), Some(4096));
        assert_eq!(tokens_in(RuntimeKind::LmStudio, &studio, "gemma"), Some(4096), "by its instance");
        assert_eq!(tokens_in(RuntimeKind::LmStudio, &studio, "deepseek-r1"), None, "not the longest it could be");
        let old = json!({ "data": [{ "id": "phi", "max_context_length": 131_072, "loaded_context_length": 4096 }] });
        assert_eq!(tokens_in(RuntimeKind::LmStudio, &old, "phi"), Some(4096));

        let llama = json!({ "default_generation_settings": { "n_ctx": 16384 } });
        assert_eq!(tokens_in(RuntimeKind::LlamaCpp, &llama, "any"), Some(16_384));
        let vllm = json!({ "data": [{ "id": "qwen", "max_model_len": 32768 }] });
        assert_eq!(tokens_in(RuntimeKind::Vllm, &vllm, "qwen"), Some(32_768));
        assert_eq!(tokens_in(RuntimeKind::Vllm, &json!({ "data": [{ "id": "qwen" }] }), "qwen"), None);
    }

    #[test]
    fn finds_the_model_whatever_its_latest_tag() {
        let list = json!([{ "name": "qwen3:8b", "context_length": 8192 }, { "name": "gemma:latest" }]);
        assert_eq!(find(&list, &["name"], "qwen3:8b").unwrap()["context_length"], 8192);
        assert!(find(&list, &["name"], "gemma").is_some());
        assert!(find(&list, &["name"], "qwen3").is_none(), "another tag is another model");
        assert!(find(&json!(null), &["name"], "qwen3").is_none());
    }

    #[test]
    fn the_native_api_sits_next_to_v1() {
        let endpoint = |url: &str| Endpoint::new("e", RuntimeKind::Ollama, "E", url.to_owned());
        assert_eq!(root(&endpoint("http://127.0.0.1:11434/v1")), "http://127.0.0.1:11434");
        assert_eq!(root(&endpoint("http://127.0.0.1:11434/v1/")), "http://127.0.0.1:11434");
        assert_eq!(root(&endpoint("http://127.0.0.1:8080")), "http://127.0.0.1:8080");
    }
}
