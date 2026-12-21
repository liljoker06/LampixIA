//! End-to-end tests against a throwaway HTTP server that replays canned responses.

use djinio_inference::{
    ChatEvent, ChatMessage, ChatOptions, Endpoint, Error, RuntimeKind, Thinking, ToolCall, ToolSpec, chat_stream,
    chat_stream_tools, chat_stream_with, context_window, list_models, preload, probe,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinHandle,
};

/// Serves one connection with `response`; the handle yields the raw request.
async fn serve_once(response: String) -> (Endpoint, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let request = read_request(&mut socket).await;
        socket.write_all(response.as_bytes()).await.unwrap();
        socket.shutdown().await.ok();
        request
    });
    let endpoint = Endpoint::new("test", RuntimeKind::Custom, "Test", format!("http://{addr}/v1"));
    (endpoint, handle)
}

async fn read_request(socket: &mut TcpStream) -> String {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = socket.read(&mut chunk).await.unwrap();
        if n == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..n]);
        if let Some(end) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buffer[..end]).to_lowercase();
            let length = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .map_or(0, |v| v.trim().parse::<usize>().unwrap());
            if buffer.len() >= end + 4 + length {
                break;
            }
        }
    }
    String::from_utf8_lossy(&buffer).into_owned()
}

fn http(status: &str, content_type: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[tokio::test]
async fn streams_a_chat_completion() {
    let sse = [
        r#"data: {"choices":[{"delta":{"reasoning_content":"Let me think"}}]}"#,
        r#"data: {"choices":[{"delta":{"content":"Hello"}}]}"#,
        r#"data: {"choices":[{"delta":{"content":" 👋"},"finish_reason":"stop"}]}"#,
        "data: [DONE]",
    ]
    .map(|l| format!("{l}\n\n"))
    .concat();
    // No content-length: the body runs until the connection closes, like a real stream.
    let response = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{sse}"
    );
    let (endpoint, server) = serve_once(response).await;

    let mut events = Vec::new();
    let messages = [ChatMessage::system("sys"), ChatMessage::user("Hi")];
    let finish = chat_stream(&reqwest::Client::new(), &endpoint, "qwen-test", &messages, |e| {
        events.push(e)
    })
    .await
    .unwrap();

    assert_eq!(finish.as_deref(), Some("stop"));
    assert_eq!(
        events,
        vec![
            ChatEvent::Reasoning("Let me think".into()),
            ChatEvent::Content("Hello".into()),
            ChatEvent::Content(" 👋".into()),
        ]
    );
    let request = server.await.unwrap();
    assert!(request.starts_with("POST /v1/chat/completions "), "{request}");
    assert!(request.contains(r#""model":"qwen-test""#), "{request}");
    assert!(request.contains(r#""stream":true"#), "{request}");
    assert!(!request.contains("tools"), "{request}");
}

/// A streamed response, closed by the server once sent.
fn sse(lines: &[&str]) -> String {
    let body = lines.iter().map(|l| format!("data: {l}\n\n")).collect::<String>();
    format!("HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{body}")
}

fn web_search() -> ToolSpec {
    ToolSpec::new(
        "web_search",
        "Search the web",
        serde_json::json!({"type": "object", "properties": {"query": {"type": "string"}}, "required": ["query"]}),
    )
}

#[tokio::test]
async fn streams_tool_calls() {
    let response = sse(&[
        r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":"Searching."}}]}"#,
        r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"Xk2pQ9aZb","type":"function","function":{"name":"web_search","arguments":"{\"query\":"}}]}}]}"#,
        r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"rust\"}"}}]}}]}"#,
        r#"{"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]}"#,
        "[DONE]",
    ]);
    let (endpoint, server) = serve_once(response).await;

    let previous = ToolCall { id: "a1".into(), name: "web_search".into(), arguments: r#"{"query":"x"}"#.into() };
    let messages = [
        ChatMessage::user("Hi"),
        ChatMessage::assistant_calls("", vec![previous]),
        ChatMessage::tool("a1", "no result"),
    ];
    let mut events = Vec::new();
    let outcome = chat_stream_tools(
        &reqwest::Client::new(),
        &endpoint,
        "qwen-test",
        &messages,
        &[web_search()],
        |e| events.push(e),
    )
    .await
    .unwrap();

    assert_eq!(events, vec![ChatEvent::Content("Searching.".into())]);
    assert_eq!(outcome.finish_reason.as_deref(), Some("tool_calls"));
    assert_eq!(
        outcome.tool_calls,
        vec![ToolCall { id: "Xk2pQ9aZb".into(), name: "web_search".into(), arguments: r#"{"query":"rust"}"#.into() }]
    );
    let request = server.await.unwrap();
    let (_, body) = request.split_once("\r\n\r\n").unwrap();
    let body: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(body["tools"][0]["type"], "function", "{body}");
    assert_eq!(body["tools"][0]["function"]["name"], "web_search", "{body}");
    assert_eq!(body["messages"][1]["tool_calls"][0]["id"], "a1", "{body}");
    assert_eq!(body["messages"][1]["tool_calls"][0]["function"]["arguments"], r#"{"query":"x"}"#, "{body}");
    assert_eq!(
        body["messages"][2],
        serde_json::json!({"role": "tool", "content": "no result", "tool_call_id": "a1"}),
        "{body}"
    );
}

#[tokio::test]
async fn recognises_a_server_refusing_tools() {
    // Ollama, for a model whose template has no tools.
    let body = r#"{"error":{"message":"registry.ollama.ai/library/gemma3:4b does not support tools","type":"api_error","param":null,"code":null}}"#;
    let (endpoint, _server) = serve_once(http("400 Bad Request", "application/json", body)).await;
    let result = chat_stream_tools(
        &reqwest::Client::new(),
        &endpoint,
        "gemma3:4b",
        &[ChatMessage::user("hi")],
        &[web_search()],
        |_| {},
    )
    .await;
    assert!(
        matches!(&result, Err(Error::ToolsUnsupported(m)) if m.ends_with("does not support tools")),
        "{result:?}"
    );

    // The same refusal sent in the stream, before anything else.
    let error = r#"{"error":{"message":"this template does not support tools"}}"#;
    let (endpoint, _server) = serve_once(sse(&[error])).await;
    let result = chat_stream_tools(
        &reqwest::Client::new(),
        &endpoint,
        "x",
        &[ChatMessage::user("hi")],
        &[web_search()],
        |_| {},
    )
    .await;
    assert!(matches!(result, Err(Error::ToolsUnsupported(_))), "{result:?}");

    // Once the answer has started, an error is a failure of the answer.
    let content = r#"{"choices":[{"delta":{"content":"Hel"}}]}"#;
    let (endpoint, _server) = serve_once(sse(&[content, error])).await;
    let result = chat_stream_tools(
        &reqwest::Client::new(),
        &endpoint,
        "x",
        &[ChatMessage::user("hi")],
        &[web_search()],
        |_| {},
    )
    .await;
    assert!(matches!(result, Err(Error::Server(_))), "{result:?}");
}

#[tokio::test]
async fn reports_http_errors_with_server_message() {
    let body = r#"{"error":{"message":"model 'x' not found"}}"#;
    let (endpoint, _server) = serve_once(http("404 Not Found", "application/json", body)).await;

    let result =
        chat_stream(&reqwest::Client::new(), &endpoint, "x", &[ChatMessage::user("hi")], |_| {})
            .await;
    match result {
        Err(Error::Status { status, message }) => {
            assert_eq!(status, 404);
            assert_eq!(message, "model 'x' not found");
        }
        other => panic!("unexpected result: {other:?}"),
    }
}

#[tokio::test]
async fn lists_models_sorted_and_deduplicated() {
    let body = r#"{"object":"list","data":[{"id":"b:7b"},{"id":"a:latest"},{"id":"b:7b"}]}"#;
    let (endpoint, server) = serve_once(http("200 OK", "application/json", body)).await;

    let models = list_models(&reqwest::Client::new(), &endpoint).await.unwrap();
    assert_eq!(models, vec!["a:latest", "b:7b"]);
    assert!(server.await.unwrap().starts_with("GET /v1/models "));
}

#[tokio::test]
async fn probe_marks_closed_port_offline() {
    // Grab a free port, then close it.
    let port = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port();
    let endpoint =
        Endpoint::new("off", RuntimeKind::Custom, "Off", format!("http://127.0.0.1:{port}/v1"));

    let status = probe(&reqwest::Client::new(), &endpoint).await;
    assert!(!status.online);
    assert!(status.models.is_empty());
    assert!(status.error.is_some());
}

/// Serves one connection per response, in order; the handle yields the raw requests.
async fn serve_each(responses: Vec<String>, kind: RuntimeKind) -> (Endpoint, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let mut requests = Vec::new();
        for response in responses {
            let (mut socket, _) = listener.accept().await.unwrap();
            requests.push(read_request(&mut socket).await);
            socket.write_all(response.as_bytes()).await.unwrap();
            socket.shutdown().await.ok();
        }
        requests
    });
    (Endpoint::new("test", kind, "Test", format!("http://{addr}/v1")), handle)
}

#[tokio::test]
async fn thinking_off_is_sent_and_dropped_when_the_server_rejects_it() {
    let ok = sse(&[r#"{"choices":[{"delta":{"content":"Canberra."},"finish_reason":"stop"}]}"#, "[DONE]"]);
    let client = reqwest::Client::new();
    let messages = [ChatMessage::user("Capital of Australia?")];
    let off = ChatOptions { thinking: Thinking::Off, ..ChatOptions::default() };

    // Accepted: the fields go with the request.
    let (endpoint, server) = serve_each(vec![ok.clone()], RuntimeKind::LlamaCpp).await;
    let mut text = String::new();
    chat_stream_with(&client, &endpoint, "m", &messages, &off, |event| {
        if let ChatEvent::Content(t) = event {
            text.push_str(&t);
        }
    })
    .await
    .unwrap();
    assert_eq!(text, "Canberra.");
    let requests = server.await.unwrap();
    assert!(requests[0].contains(r#""enable_thinking":false"#), "{}", requests[0]);
    assert!(requests[0].contains(r#""thinking_budget_tokens":0"#), "{}", requests[0]);

    // Rejected: asked again without them, and the answer still comes.
    let rejected = http("400 Bad Request", "application/json", r#"{"error":{"message":"unknown field `chat_template_kwargs`"}}"#);
    let (endpoint, server) = serve_each(vec![rejected, ok], RuntimeKind::Vllm).await;
    let outcome = chat_stream_with(&client, &endpoint, "m", &messages, &off, |_| {}).await.unwrap();
    assert_eq!(outcome.finish_reason.as_deref(), Some("stop"));
    let requests = server.await.unwrap();
    assert!(requests[0].contains("chat_template_kwargs"));
    assert!(!requests[1].contains("chat_template_kwargs"), "{}", requests[1]);
}

#[tokio::test]
async fn asks_each_server_for_the_context_window_it_loaded() {
    let client = reqwest::Client::new();
    let json = |body: &str| http("200 OK", "application/json", body);

    // Ollama loads the model on demand, then says how much context it gave it.
    let loaded = r#"{"models":[{"name":"qwen3:8b","model":"qwen3:8b","context_length":4096}]}"#;
    let responses = vec![json(r#"{"models":[]}"#), json(r#"{"done":true}"#), json(loaded)];
    let (endpoint, server) = serve_each(responses, RuntimeKind::Ollama).await;
    assert_eq!(context_window(&client, &endpoint, "qwen3:8b").await, None);
    preload(&client, &endpoint, "qwen3:8b").await;
    assert_eq!(context_window(&client, &endpoint, "qwen3:8b").await, Some(4096));
    let requests = server.await.unwrap();
    assert!(requests[0].starts_with("GET /api/ps "), "{}", requests[0]);
    assert!(requests[1].starts_with("POST /api/generate "), "{}", requests[1]);
    assert!(!requests[1].contains("prompt"), "nothing is generated: {}", requests[1]);

    // An LM Studio from before its new API.
    let old = r#"{"data":[{"id":"phi","state":"loaded","max_context_length":131072,"loaded_context_length":8192}]}"#;
    let responses = vec![http("404 Not Found", "application/json", "{}"), json(old)];
    let (endpoint, server) = serve_each(responses, RuntimeKind::LmStudio).await;
    assert_eq!(context_window(&client, &endpoint, "phi").await, Some(8192));
    assert!(server.await.unwrap()[1].starts_with("GET /api/v0/models "));
}

#[tokio::test]
async fn bounds_the_answer_and_reports_the_tokens_used() {
    let response = sse(&[
        r#"{"choices":[{"delta":{"content":"ok"},"finish_reason":"stop"}]}"#,
        r#"{"choices":[],"usage":{"prompt_tokens":120,"completion_tokens":2}}"#,
        "[DONE]",
    ]);
    let (endpoint, server) = serve_once(response).await;
    let options = ChatOptions { max_tokens: Some(512), ..ChatOptions::default() };
    let outcome =
        chat_stream_with(&reqwest::Client::new(), &endpoint, "m", &[ChatMessage::user("hi")], &options, |_| {})
            .await
            .unwrap();
    let usage = outcome.usage.expect("the server counted");
    assert_eq!((usage.prompt_tokens, usage.completion_tokens), (120, 2));
    let request = server.await.unwrap();
    assert!(request.contains(r#""max_tokens":512"#), "{request}");
    assert!(request.contains(r#""include_usage":true"#), "{request}");
}
