use futures_util::StreamExt;
use lampix_i18n::{pick, tr};
use serde::{Deserialize, Serialize};

use crate::{Endpoint, Error, Result, sse::SseParser};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
    System,
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self { role: ChatRole::System, content: content.into() }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self { role: ChatRole::User, content: content.into() }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self { role: ChatRole::Assistant, content: content.into() }
    }
}

/// A piece of the answer, as it streams in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatEvent {
    /// Text of the answer.
    Content(String),
    /// Reasoning of "thinking" models (`reasoning_content` or `reasoning` field).
    Reasoning(String),
}

/// Streams a chat completion. `on_event` gets the text as it arrives; the return
/// value is the finish reason reported by the server, if any.
///
/// Dropping the future closes the connection, which stops the generation on
/// servers that watch for it (Ollama, llama.cpp, vLLM).
pub async fn chat_stream(
    client: &reqwest::Client,
    endpoint: &Endpoint,
    model: &str,
    messages: &[ChatMessage],
    mut on_event: impl FnMut(ChatEvent),
) -> Result<Option<String>> {
    let body = serde_json::json!({ "model": model, "messages": messages, "stream": true });
    let response = client.post(endpoint.url("chat/completions")).json(&body).send().await?;
    let mut bytes = check_status(response).await?.bytes_stream();

    let mut parser = SseParser::default();
    let mut finish_reason = None;
    while let Some(chunk) = bytes.next().await {
        for payload in parser.push(&chunk?) {
            if handle_payload(&payload, &mut on_event, &mut finish_reason)? == Flow::Done {
                return Ok(finish_reason);
            }
        }
    }
    if let Some(payload) = parser.finish() {
        handle_payload(&payload, &mut on_event, &mut finish_reason)?;
    }
    Ok(finish_reason)
}

#[derive(Debug, PartialEq, Eq)]
enum Flow {
    Continue,
    Done,
}

#[derive(Deserialize)]
struct StreamChunk {
    #[serde(default)]
    choices: Vec<Choice>,
    error: Option<ServerError>,
}

#[derive(Deserialize)]
struct Choice {
    #[serde(default)]
    delta: Delta,
    finish_reason: Option<String>,
}

#[derive(Default, Deserialize)]
struct Delta {
    content: Option<String>,
    reasoning_content: Option<String>,
    reasoning: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ServerError {
    Object { message: String },
    Text(String),
}

impl ServerError {
    fn into_message(self) -> String {
        match self {
            Self::Object { message } | Self::Text(message) => message,
        }
    }
}

fn handle_payload(
    payload: &str,
    on_event: &mut impl FnMut(ChatEvent),
    finish_reason: &mut Option<String>,
) -> Result<Flow> {
    let payload = payload.trim();
    if payload.is_empty() {
        return Ok(Flow::Continue);
    }
    if payload == "[DONE]" {
        return Ok(Flow::Done);
    }
    let chunk: StreamChunk = serde_json::from_str(payload).map_err(|e| {
        let excerpt = truncate(payload, 200);
        Error::Invalid(tr!("{e} in \"{excerpt}\"", "{e} dans « {excerpt} »", "{e} en «{excerpt}»"))
    })?;
    if let Some(error) = chunk.error {
        return Err(Error::Server(error.into_message()));
    }
    for choice in chunk.choices {
        let delta = choice.delta;
        if let Some(text) = delta.reasoning_content.or(delta.reasoning).filter(|t| !t.is_empty()) {
            on_event(ChatEvent::Reasoning(text));
        }
        if let Some(text) = delta.content.filter(|t| !t.is_empty()) {
            on_event(ChatEvent::Content(text));
        }
        if choice.finish_reason.is_some() {
            *finish_reason = choice.finish_reason;
        }
    }
    Ok(Flow::Continue)
}

/// Turns a non-2xx response into an error carrying the server's own message.
pub(crate) async fn check_status(response: reqwest::Response) -> Result<reqwest::Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = response.text().await.unwrap_or_default();
    Err(Error::Status { status: status.as_u16(), message: error_message(&body) })
}

fn error_message(body: &str) -> String {
    #[derive(Deserialize)]
    struct Wrapper {
        error: ServerError,
    }
    if let Ok(wrapper) = serde_json::from_str::<Wrapper>(body) {
        return wrapper.error.into_message();
    }
    match body.trim() {
        "" => pick("(empty response)", "(réponse vide)", "(respuesta vacía)").to_owned(),
        text => truncate(text, 300),
    }
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(max).collect();
    cut.push('…');
    cut
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(payloads: &[&str]) -> (Vec<ChatEvent>, Option<String>, Result<Flow>) {
        let mut events = Vec::new();
        let mut finish = None;
        let mut last = Ok(Flow::Continue);
        for p in payloads {
            last = handle_payload(p, &mut |e| events.push(e), &mut finish);
            if !matches!(last, Ok(Flow::Continue)) {
                break;
            }
        }
        (events, finish, last)
    }

    #[test]
    fn reads_content_reasoning_and_finish_reason() {
        let (events, finish, last) = run(&[
            r#"{"choices":[{"delta":{"role":"assistant","content":""}}]}"#,
            r#"{"choices":[{"delta":{"reasoning_content":"hmm"}}]}"#,
            r#"{"choices":[{"delta":{"reasoning":"ok"}}]}"#,
            r#"{"choices":[{"delta":{"content":"Hel"}}]}"#,
            r#"{"choices":[{"delta":{"content":"lo"},"finish_reason":"stop"}]}"#,
            "[DONE]",
        ]);
        assert_eq!(
            events,
            vec![
                ChatEvent::Reasoning("hmm".into()),
                ChatEvent::Reasoning("ok".into()),
                ChatEvent::Content("Hel".into()),
                ChatEvent::Content("lo".into()),
            ]
        );
        assert_eq!(finish.as_deref(), Some("stop"));
        assert!(matches!(last, Ok(Flow::Done)));
    }

    #[test]
    fn accepts_chunks_without_choices_or_delta() {
        let (events, _, last) = run(&[
            r#"{"choices":[],"usage":{"total_tokens":3}}"#,
            r#"{"choices":[{"finish_reason":"length"}]}"#,
        ]);
        assert!(events.is_empty());
        assert!(matches!(last, Ok(Flow::Continue)));
    }

    #[test]
    fn surfaces_server_errors_in_stream() {
        let (_, _, last) = run(&[r#"{"error":{"message":"model not found"}}"#]);
        assert!(matches!(last, Err(Error::Server(m)) if m == "model not found"));
        let (_, _, last) = run(&[r#"{"error":"boom"}"#]);
        assert!(matches!(last, Err(Error::Server(m)) if m == "boom"));
    }

    #[test]
    fn rejects_invalid_json() {
        let (_, _, last) = run(&["not json"]);
        assert!(matches!(&last, Err(Error::Invalid(m)) if m.ends_with(r#" in "not json""#)), "{last:?}");
    }

    #[test]
    fn error_message_prefers_json_message() {
        assert_eq!(error_message(r#"{"error":{"message":"nope","type":"x"}}"#), "nope");
        assert_eq!(error_message("  "), "(empty response)");
        assert_eq!(lampix_i18n::with_lang(lampix_i18n::Lang::Es, || error_message("")), "(respuesta vacía)");
        assert_eq!(error_message("plain text"), "plain text");
        assert_eq!(error_message(&"a".repeat(400)).chars().count(), 301);
    }
}
