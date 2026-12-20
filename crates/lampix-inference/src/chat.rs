use futures_util::StreamExt;
use lampix_i18n::{pick, tr};
use serde::{Deserialize, Serialize};

use crate::{
    Endpoint, Error, Result,
    sse::SseParser,
    tools::{ToolCall, ToolCallAccumulator, ToolCallDelta, ToolSpec},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
    System,
    User,
    Assistant,
    /// The result of a tool call, answering the call named by `tool_call_id`.
    Tool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
    /// Calls made by the model (assistant messages only).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    /// The call a `tool` message answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

impl ChatMessage {
    fn new(role: ChatRole, content: impl Into<String>) -> Self {
        Self { role, content: content.into(), tool_calls: Vec::new(), tool_call_id: None }
    }

    pub fn system(content: impl Into<String>) -> Self {
        Self::new(ChatRole::System, content)
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self::new(ChatRole::User, content)
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self::new(ChatRole::Assistant, content)
    }

    /// An assistant turn that called tools: the text it wrote before the calls
    /// (often empty) and the calls, as [`chat_stream_tools`] returned them.
    pub fn assistant_calls(content: impl Into<String>, calls: Vec<ToolCall>) -> Self {
        Self { tool_calls: calls, ..Self::assistant(content) }
    }

    /// The result of the call `call_id`, as text for the model.
    pub fn tool(call_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self { tool_call_id: Some(call_id.into()), ..Self::new(ChatRole::Tool, content) }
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

/// How a streamed answer ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatOutcome {
    /// As reported by the server: `"stop"`, `"length"`, `"tool_calls"`…
    pub finish_reason: Option<String>,
    /// The tools the model called, in order; whatever `finish_reason` says
    /// (some servers report `"stop"` after calls, or nothing at all).
    pub tool_calls: Vec<ToolCall>,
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
    on_event: impl FnMut(ChatEvent),
) -> Result<Option<String>> {
    let outcome = chat_stream_tools(client, endpoint, model, messages, &[], on_event).await?;
    Ok(outcome.finish_reason)
}

/// Streams a chat completion that may call `tools`. Text and reasoning go to
/// `on_event` as they arrive; the calls the model made come back in the outcome,
/// once the stream has ended. With no tools, the request carries no `tools` key.
///
/// A server or model that refuses tools gives [`Error::ToolsUnsupported`]: the
/// caller can ask again without them.
///
/// Dropping the future closes the connection, which stops the generation on
/// servers that watch for it (Ollama, llama.cpp, vLLM).
pub async fn chat_stream_tools(
    client: &reqwest::Client,
    endpoint: &Endpoint,
    model: &str,
    messages: &[ChatMessage],
    tools: &[ToolSpec],
    mut on_event: impl FnMut(ChatEvent),
) -> Result<ChatOutcome> {
    let tools_sent = !tools.is_empty();
    let body = request_body(model, messages, tools);
    let response = client.post(endpoint.url("chat/completions")).json(&body).send().await?;
    let response = check_status(response).await.map_err(|e| refusal(e, tools_sent))?;

    let mut stream = StreamState::default();
    if let Err(error) = read_stream(response, &mut on_event, &mut stream).await {
        // An error before anything came out is the server refusing the request;
        // later, it is a failure during the answer.
        return Err(if stream.started() { error } else { refusal(error, tools_sent) });
    }
    Ok(ChatOutcome { finish_reason: stream.finish_reason, tool_calls: stream.tool_calls.finish() })
}

fn request_body(model: &str, messages: &[ChatMessage], tools: &[ToolSpec]) -> serde_json::Value {
    let mut body = serde_json::json!({ "model": model, "messages": messages, "stream": true });
    if !tools.is_empty() {
        body["tools"] = serde_json::json!(tools);
    }
    body
}

async fn read_stream(
    response: reqwest::Response,
    on_event: &mut impl FnMut(ChatEvent),
    stream: &mut StreamState,
) -> Result<()> {
    let mut bytes = response.bytes_stream();
    let mut parser = SseParser::default();
    while let Some(chunk) = bytes.next().await {
        for payload in parser.push(&chunk?) {
            if handle_payload(&payload, on_event, stream)? == Flow::Done {
                return Ok(());
            }
        }
    }
    if let Some(payload) = parser.finish() {
        handle_payload(&payload, on_event, stream)?;
    }
    Ok(())
}

/// What a stream has delivered so far, besides the events.
#[derive(Default)]
struct StreamState {
    finish_reason: Option<String>,
    tool_calls: ToolCallAccumulator,
    /// Whether text or reasoning came out.
    emitted: bool,
}

impl StreamState {
    fn started(&self) -> bool {
        self.emitted || !self.tool_calls.is_empty()
    }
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
    tool_calls: Option<Vec<ToolCallDelta>>,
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
    stream: &mut StreamState,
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
            stream.emitted = true;
            on_event(ChatEvent::Reasoning(text));
        }
        if let Some(text) = delta.content.filter(|t| !t.is_empty()) {
            stream.emitted = true;
            on_event(ChatEvent::Content(text));
        }
        for call in delta.tool_calls.into_iter().flatten() {
            stream.tool_calls.push(call);
        }
        if choice.finish_reason.is_some() {
            stream.finish_reason = choice.finish_reason;
        }
    }
    Ok(Flow::Continue)
}

/// Statuses servers use to refuse a request they cannot serve: 400 (Ollama,
/// llama.cpp, vLLM), 422 (validation), 404/500/501 (some others).
const REFUSAL_STATUSES: [u16; 5] = [400, 404, 422, 500, 501];

/// Tells a refusal of the tools apart from other errors, so the caller can ask
/// again without them: only when tools were sent and the server's message is
/// about them ("… does not support tools", "tools param requires --jinja flag",
/// "\"auto\" tool choice requires --enable-auto-tool-choice"…). A message about
/// tool call ids is about the conversation sent, not about tools support.
fn refusal(error: Error, tools_sent: bool) -> Error {
    if !tools_sent {
        return error;
    }
    match error {
        Error::Status { status, message } if REFUSAL_STATUSES.contains(&status) && about_tools(&message) => {
            Error::ToolsUnsupported(message)
        }
        Error::Server(message) if about_tools(&message) => Error::ToolsUnsupported(message),
        other => other,
    }
}

fn about_tools(message: &str) -> bool {
    let message = message.to_lowercase().replace(['_', '-'], " ");
    let mentions = ["tool", "function call"].iter().any(|word| message.contains(word));
    mentions && !message.contains("tool call id")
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
    use serde_json::json;

    use super::*;

    fn run_stream(payloads: &[&str]) -> (Vec<ChatEvent>, StreamState, Result<Flow>) {
        let mut events = Vec::new();
        let mut stream = StreamState::default();
        let mut last = Ok(Flow::Continue);
        for p in payloads {
            last = handle_payload(p, &mut |e| events.push(e), &mut stream);
            if !matches!(last, Ok(Flow::Continue)) {
                break;
            }
        }
        (events, stream, last)
    }

    fn run(payloads: &[&str]) -> (Vec<ChatEvent>, Option<String>, Result<Flow>) {
        let (events, stream, last) = run_stream(payloads);
        (events, stream.finish_reason, last)
    }

    fn call(id: &str, name: &str, arguments: &str) -> ToolCall {
        ToolCall { id: id.into(), name: name.into(), arguments: arguments.into() }
    }

    #[test]
    fn assembles_tool_calls_streamed_in_fragments() {
        // llama.cpp: id and name first, then the arguments piece by piece.
        let (events, stream, last) = run_stream(&[
            r#"{"choices":[{"finish_reason":null,"index":0,"delta":{"role":"assistant","content":null}}]}"#,
            r#"{"choices":[{"finish_reason":null,"index":0,"delta":{"tool_calls":[{"index":0,"id":"Xk2pQ9aZb","type":"function","function":{"name":"web_search","arguments":"{\""}}]}}]}"#,
            r#"{"choices":[{"finish_reason":null,"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"query\":\"rust"}}]}}]}"#,
            r#"{"choices":[{"finish_reason":null,"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":" 1.88\"}"}}]}}]}"#,
            r#"{"choices":[{"finish_reason":null,"index":0,"delta":{"tool_calls":[{"index":1,"id":"Pq8","type":"function","function":{"name":"fetch_url","arguments":""}}]}}]}"#,
            r#"{"choices":[{"finish_reason":null,"index":0,"delta":{"tool_calls":[{"index":1,"function":{"arguments":"{\"url\":\"https://example.org\"}"}}]}}]}"#,
            r#"{"choices":[{"finish_reason":"tool_calls","index":0,"delta":{}}]}"#,
            "[DONE]",
        ]);
        assert!(events.is_empty());
        assert!(matches!(last, Ok(Flow::Done)));
        assert_eq!(stream.finish_reason.as_deref(), Some("tool_calls"));
        assert_eq!(
            stream.tool_calls.finish(),
            vec![
                call("Xk2pQ9aZb", "web_search", r#"{"query":"rust 1.88"}"#),
                call("Pq8", "fetch_url", r#"{"url":"https://example.org"}"#),
            ]
        );
    }

    #[test]
    fn reads_whole_tool_calls_sent_in_one_chunk() {
        // Ollama: each call whole, then "stop".
        let (events, stream, _) = run_stream(&[
            r#"{"id":"chatcmpl-1","object":"chat.completion.chunk","choices":[{"index":0,"delta":{"role":"assistant","content":"","tool_calls":[{"id":"call_a1","index":0,"type":"function","function":{"name":"web_search","arguments":"{\"query\":\"rust\"}"}}]},"finish_reason":null}]}"#,
            r#"{"id":"chatcmpl-1","object":"chat.completion.chunk","choices":[{"index":0,"delta":{"role":"assistant","content":"","tool_calls":[{"id":"call_b2","index":0,"type":"function","function":{"name":"fetch_url","arguments":"{\"url\":\"https://example.org\"}"}}]},"finish_reason":null}]}"#,
            r#"{"id":"chatcmpl-1","object":"chat.completion.chunk","choices":[{"index":0,"delta":{"role":"assistant","content":""},"finish_reason":"stop"}]}"#,
        ]);
        assert!(events.is_empty());
        assert_eq!(stream.finish_reason.as_deref(), Some("stop"));
        assert_eq!(
            stream.tool_calls.finish(),
            vec![
                call("call_a1", "web_search", r#"{"query":"rust"}"#),
                call("call_b2", "fetch_url", r#"{"url":"https://example.org"}"#),
            ]
        );
    }

    #[test]
    fn reads_calls_without_index_or_id() {
        let (_, stream, _) = run_stream(&[
            r#"{"choices":[{"delta":{"tool_calls":[{"function":{"name":"web_search","arguments":"{\"query\":"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"function":{"arguments":"\"a\"}"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"function":{"name":"web_search","arguments":"{\"query\":\"b\"}"}}]}}]}"#,
        ]);
        assert_eq!(stream.finish_reason, None);
        assert_eq!(
            stream.tool_calls.finish(),
            vec![call("call00000", "web_search", r#"{"query":"a"}"#), call("call00001", "web_search", r#"{"query":"b"}"#)]
        );
    }

    #[test]
    fn keeps_the_text_written_around_tool_calls() {
        let (events, stream, _) = run_stream(&[
            r#"{"choices":[{"delta":{"reasoning_content":"need fresh data"}}]}"#,
            r#"{"choices":[{"delta":{"content":"Let me check.","tool_calls":null}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"a","function":{"name":"web_search","arguments":"{}"}}]}}]}"#,
            r#"{"choices":[{"delta":{"content":" One moment."},"finish_reason":"tool_calls"}]}"#,
        ]);
        assert_eq!(
            events,
            vec![
                ChatEvent::Reasoning("need fresh data".into()),
                ChatEvent::Content("Let me check.".into()),
                ChatEvent::Content(" One moment.".into()),
            ]
        );
        assert_eq!(stream.tool_calls.finish(), vec![call("a", "web_search", "{}")]);
    }

    #[test]
    fn knows_whether_the_answer_started() {
        let (_, stream, last) = run_stream(&[r#"{"choices":[{"delta":{"role":"assistant","content":""}}]}"#]);
        assert!(!stream.started());
        assert!(last.is_ok());
        let (_, stream, _) = run_stream(&[r#"{"choices":[{"delta":{"content":"Hi"}}]}"#]);
        assert!(stream.started());
        let (_, stream, _) =
            run_stream(&[r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"name":"x"}}]}}]}"#]);
        assert!(stream.started());
    }

    #[test]
    fn request_has_no_tools_key_without_tools() {
        let body = request_body("m", &[ChatMessage::system("sys"), ChatMessage::user("hi")], &[]);
        assert_eq!(
            body,
            json!({
                "model": "m",
                "messages": [{"role": "system", "content": "sys"}, {"role": "user", "content": "hi"}],
                "stream": true,
            })
        );
    }

    #[test]
    fn request_carries_tools_and_tool_turns() {
        let tool = ToolSpec::new("web_search", "Search the web", json!({"type": "object", "properties": {}}));
        let messages = [
            ChatMessage::user("news?"),
            ChatMessage::assistant_calls("", vec![call("a", "web_search", r#"{"query":"news"}"#)]),
            ChatMessage::tool("a", "1. Something happened"),
        ];
        let body = request_body("m", &messages, &[tool]);
        assert_eq!(
            body,
            json!({
                "model": "m",
                "messages": [
                    {"role": "user", "content": "news?"},
                    {
                        "role": "assistant",
                        "content": "",
                        "tool_calls": [{"id": "a", "type": "function", "function": {"name": "web_search", "arguments": "{\"query\":\"news\"}"}}],
                    },
                    {"role": "tool", "content": "1. Something happened", "tool_call_id": "a"},
                ],
                "stream": true,
                "tools": [{"type": "function", "function": {"name": "web_search", "description": "Search the web", "parameters": {"type": "object", "properties": {}}}}],
            })
        );
    }

    #[test]
    fn messages_read_back_from_json() {
        let message: ChatMessage = serde_json::from_value(json!({"role": "user", "content": "hi"})).unwrap();
        assert_eq!(message, ChatMessage::user("hi"));
        let message: ChatMessage =
            serde_json::from_value(json!({"role": "tool", "content": "ok", "tool_call_id": "a"})).unwrap();
        assert_eq!(message, ChatMessage::tool("a", "ok"));
    }

    #[test]
    fn tells_a_refusal_of_tools_apart() {
        let status = |status, message: &str| Error::Status { status, message: message.into() };
        let refused = |error| matches!(error, Error::ToolsUnsupported(_));

        // Ollama, llama.cpp without --jinja, vLLM without a tool parser.
        let ollama = "registry.ollama.ai/library/gemma3:4b does not support tools";
        assert!(matches!(refusal(status(400, ollama), true), Error::ToolsUnsupported(m) if m == ollama));
        assert!(refused(refusal(status(500, "tools param requires --jinja flag"), true)));
        let vllm = "\"auto\" tool choice requires --enable-auto-tool-choice and --tool-call-parser to be set";
        assert!(refused(refusal(status(400, vllm), true)));
        assert!(refused(refusal(status(422, "Function calling is not enabled for this model"), true)));
        assert!(refused(refusal(Error::Server("this model doesn't support tool use".into()), true)));

        // No tools sent, another status, a message about something else or about
        // the ids of the calls in the conversation: not a refusal of tools.
        assert!(!refused(refusal(status(400, ollama), false)));
        assert!(!refused(refusal(status(401, "invalid key for tools"), true)));
        assert!(!refused(refusal(status(404, "model 'x' not found"), true)));
        assert!(!refused(refusal(status(400, "Tool call IDs should be alphanumeric strings with length 9!"), true)));
        assert!(!refused(refusal(status(400, "missing tool_call_id"), true)));
        assert!(!refused(refusal(Error::Invalid("tool".into()), true)));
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
