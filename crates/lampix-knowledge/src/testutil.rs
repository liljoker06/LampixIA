//! Test helpers: a throwaway HTTP server on 127.0.0.1 that plays the data server,
//! and fixture files written to the contract.

use std::{
    collections::HashMap,
    io::{Read, Write},
    ffi::OsStr,
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use url::Url;

use crate::fetch::sha256_hex;

#[derive(Clone)]
enum Reply {
    Fixed { status: String, body: Vec<u8> },
    /// Announces the whole body, sends the first `sent` bytes and closes.
    Cut { body: Vec<u8>, sent: usize },
}

#[derive(Default)]
struct Shared {
    routes: Mutex<HashMap<String, Reply>>,
    /// Requests per path.
    hits: Mutex<HashMap<String, usize>>,
    user_agents: Mutex<Vec<String>>,
    requests: AtomicUsize,
}

pub struct Server {
    port: u16,
    shared: Arc<Shared>,
}

impl Server {
    pub fn start() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let shared = Arc::new(Shared::default());
        let state = shared.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let state = state.clone();
                std::thread::spawn(move || serve(stream, &state));
            }
        });
        Self { port, shared }
    }

    /// The base address, as the app's settings give it.
    pub fn base(&self) -> Url {
        Url::parse(&format!("http://127.0.0.1:{}/data/v1/", self.port)).unwrap()
    }

    pub fn file(&self, name: &str, body: &[u8]) {
        self.route(name, Reply::Fixed { status: "200 OK".into(), body: body.to_vec() });
    }

    pub fn status(&self, name: &str, status: &str) {
        self.route(name, Reply::Fixed { status: status.into(), body: b"no".to_vec() });
    }

    pub fn cut(&self, name: &str, body: &[u8], sent: usize) {
        self.route(name, Reply::Cut { body: body.to_vec(), sent });
    }

    fn route(&self, name: &str, reply: Reply) {
        self.shared.routes.lock().unwrap().insert(format!("/data/v1/{name}"), reply);
    }

    pub fn hits(&self, name: &str) -> usize {
        self.shared.hits.lock().unwrap().get(&format!("/data/v1/{name}")).copied().unwrap_or(0)
    }

    pub fn user_agents(&self) -> Vec<String> {
        self.shared.user_agents.lock().unwrap().clone()
    }

    /// Serves a publication: the manifest and its files, with their real size and hash.
    pub fn publish(&self, version: &str, versions: Option<&[u8]>, catalog: Option<&[u8]>) -> String {
        let manifest = manifest(version, versions, catalog);
        if let Some(bytes) = versions {
            self.file(&format!("versions-{version}.json"), bytes);
        }
        if let Some(bytes) = catalog {
            self.file(&format!("catalog-{version}.json"), bytes);
        }
        self.file("manifest.json", manifest.as_bytes());
        manifest
    }
}

fn serve(mut stream: TcpStream, state: &Shared) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        match stream.read(&mut byte) {
            Ok(1) => head.push(byte[0]),
            _ => return,
        }
    }
    state.requests.fetch_add(1, Ordering::SeqCst);
    let head = String::from_utf8_lossy(&head).into_owned();
    let target = head.split_whitespace().nth(1).unwrap_or("/").to_owned();
    let path = target.split('?').next().unwrap_or("/").to_owned();
    if let Some(agent) = head.lines().find_map(|l| l.split_once(':').filter(|(n, _)| n.eq_ignore_ascii_case("user-agent")))
    {
        state.user_agents.lock().unwrap().push(agent.1.trim().to_owned());
    }
    *state.hits.lock().unwrap().entry(path.clone()).or_default() += 1;
    let reply = state.routes.lock().unwrap().get(&path).cloned();
    let (status, body, sent) = match reply {
        None => ("404 Not Found".to_owned(), b"not found".to_vec(), None),
        Some(Reply::Fixed { status, body }) => (status, body, None),
        Some(Reply::Cut { body, sent }) => ("200 OK".to_owned(), body, Some(sent)),
    };
    let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    if stream.write_all(head.as_bytes()).is_err() {
        return;
    }
    let _ = stream.write_all(&body[..sent.unwrap_or(body.len()).min(body.len())]);
    let _ = stream.flush();
}

/// A manifest for these files, as the pipeline writes it.
pub fn manifest(version: &str, versions: Option<&[u8]>, catalog: Option<&[u8]>) -> String {
    let entry = |name: &str, bytes: &[u8]| {
        format!(r#"{{ "path": "{name}-{version}.json", "sha256": "{}", "size": {} }}"#, sha256_hex(bytes), bytes.len())
    };
    let mut files = Vec::new();
    if let Some(bytes) = versions {
        files.push(format!(r#""versions": {}"#, entry("versions", bytes)));
    }
    if let Some(bytes) = catalog {
        files.push(format!(r#""catalog": {}"#, entry("catalog", bytes)));
    }
    format!(
        r#"{{ "schema": 1, "version": "{version}", "generatedAt": "{version}T03:41:12Z",
             "files": {{ {} }},
             "sources": [ {{ "id": "endoflife", "name": "endoflife.date", "url": "https://endoflife.date",
                            "license": "MIT", "items": 4, "updatedAt": "{version}T03:00:00Z" }} ] }}"#,
        files.join(", ")
    )
}

/// A small versions file: Python, Node.js, PostgreSQL and 7-Zip. `version` changes
/// Python's latest 3.13 release, so two publications differ.
pub fn versions_json(version: &str) -> String {
    format!(
        r#"{{ "schema": 1, "generatedAt": "{version}T03:41:12Z", "products": [
  {{ "id": "python", "name": "Python", "aliases": ["py", "cpython"], "category": "lang",
     "url": "https://endoflife.date/python", "releases": [
    {{ "cycle": "3.15", "codename": null, "releaseDate": null, "latest": null, "latestDate": null, "lts": false, "support": null, "eol": null }},
    {{ "cycle": "3.14", "releaseDate": "2025-10-07", "latest": "3.14.2", "latestDate": "2026-12-05", "lts": false, "support": "no", "eol": "no" }},
    {{ "cycle": "3.13", "releaseDate": "2024-10-07", "latest": "3.13.1-{version}", "latestDate": "2024-12-03", "lts": false, "support": "2026-10-01", "eol": "2029-10-31" }},
    {{ "cycle": "3.9", "releaseDate": "2020-10-05", "latest": "3.9.25", "latestDate": "2025-10-31", "lts": false, "support": "2022-05-17", "eol": "2026-12-21" }},
    {{ "cycle": "2.7", "releaseDate": "2010-07-03", "latest": "2.7.18", "latestDate": "2020-04-20", "lts": false, "support": "no", "eol": "yes" }} ] }},
  {{ "id": "nodejs", "name": "Node.js", "aliases": [], "category": "framework", "url": "https://endoflife.date/nodejs", "releases": [
    {{ "cycle": "24", "codename": "Krypton", "releaseDate": "2025-05-06", "latest": "24.12.0", "latestDate": "2026-12-01", "lts": true, "support": "2026-10-20", "eol": "2028-04-30" }},
    {{ "cycle": "22", "codename": "Jod", "releaseDate": "2024-04-24", "latest": "22.21.1", "latestDate": "2026-11-11", "lts": true, "support": "2025-10-21", "eol": "2027-04-30" }} ] }},
  {{ "id": "postgresql", "name": "PostgreSQL", "aliases": ["postgres"], "category": "db", "url": "https://endoflife.date/postgresql", "releases": [
    {{ "cycle": "18", "releaseDate": "2025-09-25", "latest": "18.1", "latestDate": "2025-11-13", "lts": false, "support": "2030-11-14", "eol": "2030-11-14" }} ] }},
  {{ "id": "7-zip", "name": "7-Zip", "releases": [] }}
] }}"#
    )
}

/// A catalog with a full entry and a minimal one.
pub fn catalog_json() -> String {
    let sha = "ab".repeat(32);
    format!(
        r#"{{ "schema": 1, "generatedAt": "2026-12-21T03:41:12Z", "models": [
  {{ "id": "unsloth/Qwen3-8B-GGUF", "family": "qwen3",
     "summary": {{ "id": "unsloth/Qwen3-8B-GGUF", "author": "unsloth", "name": "Qwen3-8B-GGUF", "downloads": 1200, "likes": 30,
                  "lastModified": "2026-12-01T00:00:00.000Z", "createdAt": null, "params": 8000000000, "activeParams": null,
                  "architecture": "qwen3", "contextLength": 40960, "license": "apache-2.0", "task": "text-generation",
                  "baseModel": "Qwen/Qwen3-8B", "gated": false }},
     "variants": [ {{ "quant": "Q4_K_M", "files": [ {{ "path": "Qwen3-8B-Q4_K_M.gguf", "size": 5027783488, "sha256": "{sha}" }} ], "size": 5027783488 }},
                   {{ "quant": "Q8_0", "files": [ {{ "path": "Qwen3-8B-Q8_0.gguf", "size": 8709519168, "sha256": null }} ], "size": 8709519168 }} ],
     "meta": {{ "architecture": "qwen3", "blockCount": 36, "contextLength": 40960, "embeddingLength": 4096, "headCount": 32, "headCountKv": 8, "keyLength": 128, "valueLength": 128 }},
     "capabilities": {{ "tools": true, "vision": false, "reasoning": true }},
     "uses": ["general", "coding"], "note": "A strong all-rounder.",
     "license": {{ "id": "apache-2.0", "name": "Apache 2.0", "url": "https://www.apache.org/licenses/LICENSE-2.0", "open": true }},
     "updatedAt": "2026-12-01T00:00:00Z" }},
  {{ "id": "org/Tiny-GGUF", "summary": {{ "id": "org/Tiny-GGUF" }} }}
] }}"#
    )
}

/// An empty folder of its own for one test, deleted when the test is over (each run
/// would otherwise leave a few in the system's temporary folder).
pub fn temp_dir(name: &str) -> TempDir {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("lampix-knowledge-{name}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    TempDir(dir)
}

pub struct TempDir(PathBuf);

impl std::ops::Deref for TempDir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

/// So `Knowledge::open(&dir, …)` takes it, as it takes a path.
impl AsRef<OsStr> for TempDir {
    fn as_ref(&self) -> &OsStr {
        self.0.as_os_str()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
