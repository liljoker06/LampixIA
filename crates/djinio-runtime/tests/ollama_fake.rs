//! Ollama's API against a throwaway HTTP server that replays canned answers.

use std::sync::Mutex;

use djinio_runtime::{Cancel, Error, Progress, ollama};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinHandle,
};

/// Serves one connection with `response`; the handle yields the raw request.
async fn serve_once(response: String) -> (String, JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let request = read_request(&mut socket).await;
        socket.write_all(response.as_bytes()).await.unwrap();
        socket.shutdown().await.ok();
        request
    });
    (format!("http://{addr}"), handle)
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

fn http(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// A streamed body: no content-length, it runs until the connection closes.
fn ndjson(lines: &[&str]) -> String {
    let body: String = lines.iter().map(|l| format!("{l}\n")).collect();
    format!("HTTP/1.1 200 OK\r\ncontent-type: application/x-ndjson\r\nconnection: close\r\n\r\n{body}")
}

#[tokio::test]
async fn lists_models() {
    let body = r#"{"models":[
        {"name":"qwen3:8b","model":"qwen3:8b","modified_at":"2026-11-02T10:00:00Z","size":5200000000,
         "details":{"format":"gguf","family":"qwen3","parameter_size":"8.2B","quantization_level":"Q4_K_M"}},
        {"name":"hf.co/unsloth/x-GGUF:Q8_0","size":42,"details":{"parameter_size":"","quantization_level":""}},
        {"name":"bare"}
    ]}"#;
    let (url, server) = serve_once(http("200 OK", body)).await;
    let models = ollama::list(&reqwest::Client::new(), &format!("{url}/v1/")).await.unwrap();
    let request = server.await.unwrap();
    assert!(request.starts_with("GET /api/tags "), "{request}");
    assert_eq!(models.len(), 3);
    assert_eq!(models[0].name, "qwen3:8b");
    assert_eq!(models[0].size, 5_200_000_000);
    assert_eq!(models[0].parameter_size.as_deref(), Some("8.2B"));
    assert_eq!(models[0].quantization.as_deref(), Some("Q4_K_M"));
    assert_eq!(models[0].modified_at.as_deref(), Some("2026-11-02T10:00:00Z"));
    assert_eq!(models[1].parameter_size, None);
    assert_eq!(models[2].size, 0);

    let json = serde_json::to_value(&models[0]).unwrap();
    assert_eq!(json["parameterSize"], "8.2B");
    assert_eq!(json["modifiedAt"], "2026-11-02T10:00:00Z");
}

#[tokio::test]
async fn pulls_with_progress() {
    let response = ndjson(&[
        r#"{"status":"pulling manifest"}"#,
        r#"{"status":"pulling aaa","digest":"sha256:aaa","total":2048,"completed":1024}"#,
        r#"{"status":"pulling aaa","digest":"sha256:aaa","total":2048,"completed":2048}"#,
        r#"{"status":"verifying sha256 digest"}"#,
        r#"{"status":"writing manifest"}"#,
        r#"{"status":"success"}"#,
    ]);
    let (url, server) = serve_once(response).await;
    let seen = Mutex::new(Vec::<Progress>::new());
    let progress = |p: Progress| seen.lock().unwrap().push(p);
    let name = ollama::hf_model_name("unsloth/Qwen3-0.6B-GGUF", "Q4_K_M");
    ollama::pull(&reqwest::Client::new(), &url, &name, &progress, &Cancel::default()).await.unwrap();

    let request = server.await.unwrap();
    assert!(request.starts_with("POST /api/pull "), "{request}");
    assert!(request.contains(r#""model":"hf.co/unsloth/Qwen3-0.6B-GGUF:Q4_K_M""#), "{request}");
    assert!(request.contains(r#""stream":true"#), "{request}");
    let seen = seen.into_inner().unwrap();
    let last_bytes = seen.iter().rev().find(|p| p.total.is_some()).unwrap();
    assert_eq!((last_bytes.done, last_bytes.total), (2048, Some(2048)));
    assert_eq!(seen.last().unwrap().message, "Saving the model…");
}

#[tokio::test]
async fn a_pull_error_line_is_reported() {
    let response = ndjson(&[
        r#"{"status":"pulling manifest"}"#,
        r#"{"error":"pull model manifest: file does not exist"}"#,
    ]);
    let (url, _server) = serve_once(response).await;
    let error = ollama::pull(&reqwest::Client::new(), &url, "nope:1b", &|_| {}, &Cancel::default())
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Server(_)), "{error:?}");
    assert!(error.to_string().contains("file does not exist"));
}

#[tokio::test]
async fn a_pull_cut_short_fails() {
    let response = ndjson(&[r#"{"status":"pulling manifest"}"#]);
    let (url, _server) = serve_once(response).await;
    let error = ollama::pull(&reqwest::Client::new(), &url, "qwen3:8b", &|_| {}, &Cancel::default())
        .await
        .unwrap_err();
    assert!(error.to_string().contains("stopped before it finished"), "{error}");
}

#[tokio::test]
async fn a_cancelled_pull_stops() {
    // The server accepts and never answers: only the cancel flag can end the call.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let _server = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        drop(socket);
    });
    let cancel = Cancel::default();
    let canceller = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        canceller.cancel();
    });
    let started = std::time::Instant::now();
    let error = ollama::pull(&reqwest::Client::new(), &url, "qwen3:8b", &|_| {}, &cancel).await.unwrap_err();
    assert!(matches!(error, Error::Cancelled), "{error:?}");
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

#[tokio::test]
async fn deletes_a_model() {
    let (url, server) = serve_once(http("200 OK", "")).await;
    ollama::delete(&reqwest::Client::new(), &url, "qwen3:8b").await.unwrap();
    let request = server.await.unwrap();
    assert!(request.starts_with("DELETE /api/delete "), "{request}");
    assert!(request.contains(r#""model":"qwen3:8b""#), "{request}");
}

#[tokio::test]
async fn deleting_a_missing_model_reports_ollama_s_message() {
    let (url, _server) = serve_once(http("404 Not Found", r#"{"error":"model 'nope' not found"}"#)).await;
    let error = ollama::delete(&reqwest::Client::new(), &url, "nope").await.unwrap_err();
    match error {
        Error::Status { status, message } => {
            assert_eq!(status, 404);
            assert_eq!(message, "model 'nope' not found");
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn reads_the_server_version() {
    let (url, _server) = serve_once(http("200 OK", r#"{"version":"0.40.25"}"#)).await;
    assert_eq!(ollama::server_version(&reqwest::Client::new(), &url).await.as_deref(), Some("0.40.25"));
    // Nothing listens on port 9 (discard): no server, no version.
    assert_eq!(ollama::server_version(&reqwest::Client::new(), "http://127.0.0.1:9").await, None);
}
