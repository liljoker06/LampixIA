//! End-to-end tests against a throwaway HTTP server that replays canned responses.

use lampix_inference::{
    ChatEvent, ChatMessage, Endpoint, Error, RuntimeKind, ToolCall, ToolSpec, chat_stream,
    chat_stream_tools, list_models, probe,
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
