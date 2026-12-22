use std::sync::Arc;

use futures_util::StreamExt;
use djinio_i18n::{pick, tr};
use serde::{Deserialize, Serialize};

use crate::{
    Endpoint, Error, Result, RuntimeKind,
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
    /// Pictures to look at (user messages only).
    #[serde(skip)]
    pub pictures: Vec<ChatPicture>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatPicture {
    /// A `data:` URL, the one form every local server takes.
    pub url: Arc<str>,
    /// About how many tokens it takes in the model's context.
    pub tokens: u32,
}

impl ChatMessage {
    fn new(role: ChatRole, content: impl Into<String>) -> Self {
        Self { role, content: content.into(), tool_calls: Vec::new(), tool_call_id: None, pictures: Vec::new() }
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
    /// What the request and the answer took, when the server counts it.
    pub usage: Option<Usage>,
}

/// Tokens counted by the server for one request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub struct Usage {
    #[serde(default)]
    pub prompt_tokens: u32,
    #[serde(default)]
    pub completion_tokens: u32,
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

/// How hard a "thinking" model thinks, for the servers and models that know levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Effort {
    Low,
    Medium,
    High,
}

/// How much a "thinking" model reasons before it answers. Servers take this in
/// different request fields; models that don't think ignore it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Thinking {
    /// The model's and the server's own default.
    #[default]
    Default,
    /// No thinking: the answer starts at once. Much quicker, but worse at problems
    /// that need several steps (arithmetic, tricky logic).
    Off,
    /// Thinking with this effort, within about `budget` tokens. Only llama.cpp bounds it
    /// per request; models that don't know levels of effort just think.
    On { effort: Effort, budget: u32 },
}

/// What goes with the messages of one request.
#[derive(Debug, Clone, Copy, Default)]
pub struct ChatOptions<'a> {
    pub tools: &'a [ToolSpec],
    pub thinking: Thinking,
    /// The longest answer allowed, in tokens; the server's own limit when `None`.
    pub max_tokens: Option<u32>,
}

/// Streams a chat completion that may call `tools`. Text and reasoning go to
/// `on_event` as they arrive; the calls the model made come back in the outcome,
/// once the stream has ended. With no tools, the request carries no `tools` key.
///
/// A server or model that refuses tools gives [`Error::ToolsUnsupported`], and one that
/// can't see [`Error::PicturesUnsupported`]: the caller can ask again without them.
///
/// Dropping the future closes the connection, which stops the generation on
/// servers that watch for it (Ollama, llama.cpp, vLLM).
pub async fn chat_stream_tools(
    client: &reqwest::Client,
    endpoint: &Endpoint,
    model: &str,
    messages: &[ChatMessage],
    tools: &[ToolSpec],
    on_event: impl FnMut(ChatEvent),
) -> Result<ChatOutcome> {
    let options = ChatOptions { tools, ..ChatOptions::default() };
    chat_stream_with(client, endpoint, model, messages, &options, on_event).await
}

/// [`chat_stream_tools`] with every option, such as how much the model thinks.
///
/// A server that rejects the thinking fields (an older version, a strict schema)
/// is asked again without them: the answer matters more than the setting.
pub async fn chat_stream_with(
    client: &reqwest::Client,
    endpoint: &Endpoint,
    model: &str,
    messages: &[ChatMessage],
    options: &ChatOptions<'_>,
    mut on_event: impl FnMut(ChatEvent),
) -> Result<ChatOutcome> {
    let tools_sent = !options.tools.is_empty();
    let pictures_sent = messages.iter().any(|message| !message.pictures.is_empty());
    let thinking = thinking_fields(endpoint.kind, options.thinking);
    let first = send(client, endpoint, model, messages, options, &thinking, &mut on_event).await;
    let result = match first {
        Err(Sent::Refused(error)) if !thinking.is_empty() && about_thinking(&error) => {
            send(client, endpoint, model, messages, options, &serde_json::Map::new(), &mut on_event).await
        }
        other => other,
    };
    result.map_err(|sent| match sent {
        Sent::Refused(error) => refusal(error, tools_sent, pictures_sent),
        Sent::Failed(error) => error,
    })
}

/// How a request failed: refused before anything came out (asking again
/// differently may work), or failed during the answer.
enum Sent {
    Refused(Error),
    Failed(Error),
}

async fn send(
    client: &reqwest::Client,
    endpoint: &Endpoint,
    model: &str,
    messages: &[ChatMessage],
    options: &ChatOptions<'_>,
    thinking: &serde_json::Map<String, serde_json::Value>,
    on_event: &mut impl FnMut(ChatEvent),
) -> std::result::Result<ChatOutcome, Sent> {
    let mut body = request_body(model, messages, options.tools);
    if let Some(max) = options.max_tokens {
        body["max_tokens"] = max.into();
    }
    if let Some(fields) = body.as_object_mut() {
        fields.extend(thinking.clone());
    }
    let response = client
        .post(endpoint.url("chat/completions"))
        .json(&body)
        .send()
        .await
        .map_err(|error| Sent::Failed(error.into()))?;
    let response = check_status(response).await.map_err(Sent::Refused)?;

    let mut stream = StreamState::default();
    if let Err(error) = read_stream(response, on_event, &mut stream).await {
        // An error before anything came out is the server refusing the request;
        // later, it is a failure during the answer.
        return Err(if stream.started() { Sent::Failed(error) } else { Sent::Refused(error) });
    }
    Ok(ChatOutcome { finish_reason: stream.finish_reason, tool_calls: stream.tool_calls.finish(), usage: stream.usage })
}

fn request_body(model: &str, messages: &[ChatMessage], tools: &[ToolSpec]) -> serde_json::Value {
    // The usage comes in a last chunk: it tells how full the model's context is.
    let mut body = serde_json::json!({
        "model": model,
        "messages": messages.iter().map(as_sent).collect::<Vec<_>>(),
        "stream": true,
        "stream_options": { "include_usage": true },
    });
    if !tools.is_empty() {
        body["tools"] = serde_json::json!(tools);
    }
    body
}

/// A message with pictures is a list of parts. The pictures come first: that is how models
/// learned to read them.
fn as_sent(message: &ChatMessage) -> serde_json::Value {
    use serde_json::json;
    let mut sent = json!(message);
    if !message.pictures.is_empty() {
        let pictures = message.pictures.iter().map(|p| json!({ "type": "image_url", "image_url": { "url": &*p.url } }));
        let text = (!message.content.is_empty()).then(|| json!({ "type": "text", "text": message.content }));
        sent["content"] = pictures.chain(text).collect();
    }
    sent
}

/// The request fields that set how much the model thinks, in each server's dialect
/// (checked against llama.cpp b13558 with Qwen3.5: off answers in 0.5 s instead of 7).
/// - llama.cpp: `chat_template_kwargs.enable_thinking` for templates that have the
///   switch (Qwen, GLM…), and `thinking_budget_tokens`, which bounds any model;
/// - vLLM: `chat_template_kwargs.enable_thinking`;
/// - Ollama's OpenAI API: `reasoning_effort: "none"`;
/// - others get the template switch, which they ignore if they don't know it.
///
/// The level of effort goes in `reasoning_effort` (in the template's arguments for llama.cpp).
/// A server that refuses it for a model without levels is asked again without it.
fn thinking_fields(kind: RuntimeKind, thinking: Thinking) -> serde_json::Map<String, serde_json::Value> {
    use serde_json::json;
    let fields = match (thinking, kind) {
        (Thinking::Default, _) => json!({}),
        (Thinking::Off, RuntimeKind::LlamaCpp) => {
            json!({ "chat_template_kwargs": { "enable_thinking": false }, "thinking_budget_tokens": 0 })
        }
        (Thinking::Off, RuntimeKind::Ollama) => json!({ "reasoning_effort": "none" }),
        (Thinking::Off, _) => json!({ "chat_template_kwargs": { "enable_thinking": false } }),
        // The template of gpt-oss reads the effort; the others ignore it.
        (Thinking::On { effort, budget }, RuntimeKind::LlamaCpp) => {
            json!({ "chat_template_kwargs": { "reasoning_effort": effort }, "thinking_budget_tokens": budget })
        }
        (Thinking::On { effort, .. }, _) => json!({ "reasoning_effort": effort }),
    };
    match fields {
        serde_json::Value::Object(map) => map,
        _ => serde_json::Map::new(),
    }
}

/// The server rejected a thinking field (and not the request as a whole).
fn about_thinking(error: &Error) -> bool {
    let message = match error {
        Error::Status { status, message } if REFUSAL_STATUSES.contains(status) => message,
        Error::Server(message) => message,
        _ => return false,
    };
    let message = message.to_lowercase();
    ["reasoning", "thinking", "chat_template_kwargs", "think"].iter().any(|word| message.contains(word))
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
    usage: Option<Usage>,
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
    usage: Option<Usage>,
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
    if chunk.usage.is_some() {
        stream.usage = chunk.usage;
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

/// Tells a refusal of the tools or of the pictures apart from other errors, so the caller can
/// ask again without them: only when some were sent and the server's message is
/// about them ("… does not support tools", "tools param requires --jinja flag",
/// "\"auto\" tool choice requires --enable-auto-tool-choice"…). A message about
/// tool call ids is about the conversation sent, not about tools support.
fn refusal(error: Error, tools_sent: bool, pictures_sent: bool) -> Error {
    // "Too long" can mention the tools' tokens: taking the tools away is not the answer.
    if error.is_too_long() {
        return error;
    }
    match error {
        Error::Status { status, message } if !REFUSAL_STATUSES.contains(&status) => Error::Status { status, message },
        Error::Status { message, .. } | Error::Server(message) if pictures_sent && cannot_see(&message) => {
            Error::PicturesUnsupported(message)
        }
        Error::Status { message, .. } | Error::Server(message) if tools_sent && about_tools(&message) => {
            Error::ToolsUnsupported(message)
        }
        other => other,
    }
}

/// "image input is not supported - hint: … you may need to provide the mmproj" (llama.cpp),
/// "Model does not support images" (LM Studio), "… is not a multimodal model" (vLLM), "this
/// model is missing data required for image input" (Ollama). Not a picture it failed to read.
fn cannot_see(message: &str) -> bool {
    let message = message.to_lowercase();
    let mentions = ["image", "vision", "multimodal", "mmproj"].iter().any(|word| message.contains(word));
    let refuses = ["not support", "unsupported", "not a multimodal", "mmproj", "missing data required", "at most 0 "];
    mentions && refuses.iter().any(|words| message.contains(words))
}

fn about_tools(message: &str) -> bool {
    let message = message.to_lowercase().replace(['_', '-'], " ");
    let mentions = ["tool", "function call"].iter().any(|word| message.contains(word));
    // A call the server failed to read is one bad call, from a model that does use tools.
    mentions && !message.contains("tool call id") && !message.contains("parsing tool") && !message.contains("parse tool")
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
                "stream_options": {"include_usage": true},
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
                "stream_options": {"include_usage": true},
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
    fn thinking_is_set_in_each_server_s_dialect() {
        let fields = |kind, thinking| serde_json::Value::Object(thinking_fields(kind, thinking));
        assert_eq!(fields(RuntimeKind::LlamaCpp, Thinking::Default), json!({}));
        assert_eq!(
            fields(RuntimeKind::LlamaCpp, Thinking::Off),
            json!({ "chat_template_kwargs": { "enable_thinking": false }, "thinking_budget_tokens": 0 })
        );
        let low = Thinking::On { effort: Effort::Low, budget: 512 };
        assert_eq!(
            fields(RuntimeKind::LlamaCpp, low),
            json!({ "chat_template_kwargs": { "reasoning_effort": "low" }, "thinking_budget_tokens": 512 })
        );
        assert_eq!(fields(RuntimeKind::Ollama, Thinking::Off), json!({ "reasoning_effort": "none" }));
        assert_eq!(
            fields(RuntimeKind::Vllm, Thinking::Off),
            json!({ "chat_template_kwargs": { "enable_thinking": false } })
        );
        assert_eq!(fields(RuntimeKind::Vllm, low), json!({ "reasoning_effort": "low" }));
        let high = Thinking::On { effort: Effort::High, budget: 512 };
        assert_eq!(fields(RuntimeKind::Ollama, high), json!({ "reasoning_effort": "high" }));
    }

    #[test]
    fn tells_a_refusal_of_the_thinking_fields_apart() {
        let status = |status, message: &str| Error::Status { status, message: message.into() };
        assert!(about_thinking(&status(400, "Unrecognized field: chat_template_kwargs")));
        assert!(about_thinking(&status(422, "reasoning_effort must be one of low, medium, high")));
        assert!(about_thinking(&Error::Server("model does not support thinking".into())));
        assert!(!about_thinking(&status(400, "context length exceeded")));
        assert!(!about_thinking(&status(401, "invalid reasoning token")));
    }

    #[test]
    fn tells_a_refusal_of_tools_apart() {
        let status = |status, message: &str| Error::Status { status, message: message.into() };
        let refusal = |error, tools_sent| super::refusal(error, tools_sent, false);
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
        // One call the server could not read, or a conversation that is too long.
        assert!(!refused(refusal(status(500, "error parsing tool call: raw='{\"path\": \"a'"), true)));
        assert!(!refused(refusal(status(400, "exceeds the context size: 900 tokens of tools"), true)));
        assert!(!refused(refusal(Error::Invalid("tool".into()), true)));
    }

    #[test]
    fn tells_a_refusal_of_the_pictures_apart() {
        let status = |status, message: &str| Error::Status { status, message: message.into() };
        let blind = |error| matches!(refusal(error, true, true), Error::PicturesUnsupported(_));

        assert!(blind(status(500, "image input is not supported - hint: if this is unexpected, you may need to provide the mmproj")));
        assert!(blind(status(400, "Model does not support images. Please use a model that does.")));
        assert!(blind(status(400, "At most 0 image(s) may be provided in one prompt.")));
        assert!(blind(status(400, "Qwen/Qwen3-8B is not a multimodal model")));
        assert!(blind(Error::Server("this model is missing data required for image input".into())));

        // A picture it could not read, too many of them, tools, and no pictures at all.
        assert!(!blind(status(400, "failed to decode image bytes")));
        assert!(!blind(status(400, "At most 4 image(s) may be provided in one prompt.")));
        assert!(!blind(status(401, "image input is not supported")));
        assert!(!blind(status(400, "the request exceeds the context size: image input is not supported")));
        assert!(matches!(refusal(status(400, "m does not support tools"), true, true), Error::ToolsUnsupported(_)));
        let without = refusal(status(500, "image input is not supported"), true, false);
        assert!(matches!(without, Error::Status { status: 500, .. }));
    }

    #[test]
    fn pictures_go_before_the_words() {
        let picture = ChatPicture { url: "data:image/png;base64,AAAA".into(), tokens: 64 };
        let look = |text: &str| ChatMessage { pictures: vec![picture.clone()], ..ChatMessage::user(text) };
        let body = request_body("m", &[ChatMessage::user("hi"), look("What is it?"), look("")], &[]);
        let sent = json!({ "type": "image_url", "image_url": { "url": "data:image/png;base64,AAAA" } });
        assert_eq!(body["messages"][0], json!({ "role": "user", "content": "hi" }), "plain text stays plain");
        assert_eq!(
            body["messages"][1],
            json!({ "role": "user", "content": [sent, { "type": "text", "text": "What is it?" }] })
        );
        assert_eq!(body["messages"][2], json!({ "role": "user", "content": [sent] }));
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
    fn keeps_the_tokens_the_server_counted() {
        let (_, stream, last) = run_stream(&[
            r#"{"choices":[{"delta":{"content":"Hi"}}],"usage":null}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#,
            r#"{"choices":[],"usage":{"prompt_tokens":1200,"completion_tokens":34,"total_tokens":1234}}"#,
            "[DONE]",
        ]);
        assert!(matches!(last, Ok(Flow::Done)));
        assert_eq!(stream.usage, Some(Usage { prompt_tokens: 1200, completion_tokens: 34 }));
        assert_eq!(run_stream(&["[DONE]"]).1.usage, None);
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
        assert_eq!(djinio_i18n::with_lang(djinio_i18n::Lang::Es, || error_message("")), "(respuesta vacía)");
        assert_eq!(error_message("plain text"), "plain text");
        assert_eq!(error_message(&"a".repeat(400)).chars().count(), 301);
    }
}
