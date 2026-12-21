//! Test helpers: a throwaway HTTP server with Range support, sample hardware and models.

use std::{
    collections::HashMap,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use djinio_hardware::{Cpu, Gpu, Hardware, Vendor};
use djinio_hub::{ModelSummary, RemoteFile, Variant};
use sha2::{Digest, Sha256};

const GIB: u64 = 1 << 30;

pub fn payload(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 31 % 251) as u8).collect()
}

pub fn sha256_hex(data: &[u8]) -> String {
    crate::hex(&Sha256::digest(data))
}

/// A fresh, empty folder for one test.
pub fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("djinio-llama-tests").join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

enum Route {
    /// A file, with Range support.
    Body(Vec<u8>),
    /// `302 Found` to this location.
    Redirect(String),
    /// A fixed answer: status line ("401 Unauthorized"), extra headers, body.
    Fixed { status: String, headers: Vec<(String, String)>, body: Vec<u8> },
}

/// What one request carried.
#[derive(Debug, Clone)]
pub struct Seen {
    pub path: String,
    pub authorization: Option<String>,
    pub range: Option<String>,
}

struct Shared {
    routes: Mutex<HashMap<String, Route>>,
    ignore_range: bool,
    requests: AtomicUsize,
    last_range: Mutex<Option<String>>,
    seen: Mutex<Vec<Seen>>,
}

/// Serves fixed bodies on 127.0.0.1, in small pieces so clients see many chunks.
pub struct FakeServer {
    port: u16,
    shared: Arc<Shared>,
}

impl FakeServer {
    pub fn start<const N: usize>(routes: [(&str, Vec<u8>); N], ignore_range: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let shared = Arc::new(Shared {
            routes: Mutex::new(routes.into_iter().map(|(k, v)| (k.to_owned(), Route::Body(v))).collect()),
            ignore_range,
            requests: AtomicUsize::new(0),
            last_range: Mutex::new(None),
            seen: Mutex::new(Vec::new()),
        });
        let state = shared.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let state = state.clone();
                std::thread::spawn(move || serve(stream, &state));
            }
        });
        Self { port, shared }
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    // Only the release scenarios, which do not run on macOS, add routes later.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub fn add(&self, path: &str, body: Vec<u8>) {
        self.shared.routes.lock().unwrap().insert(path.to_owned(), Route::Body(body));
    }

    /// Answers `path` with a `302 Found` to `location`.
    pub fn redirect(&self, path: &str, location: &str) {
        self.shared.routes.lock().unwrap().insert(path.to_owned(), Route::Redirect(location.to_owned()));
    }

    /// Answers `path` with a fixed status, headers and body.
    pub fn fixed(&self, path: &str, status: &str, headers: &[(&str, &str)], body: &str) {
        let headers = headers.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        let route = Route::Fixed { status: status.to_owned(), headers, body: body.as_bytes().to_vec() };
        self.shared.routes.lock().unwrap().insert(path.to_owned(), route);
    }

    /// Every request received so far, in order.
    pub fn seen(&self) -> Vec<Seen> {
        self.shared.seen.lock().unwrap().clone()
    }

    pub fn requests(&self) -> usize {
        self.shared.requests.load(Ordering::SeqCst)
    }

    pub fn last_range(&self) -> Option<String> {
        self.shared.last_range.lock().unwrap().clone()
    }
}

fn serve(mut stream: TcpStream, state: &Shared) {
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
    let path = head.split_whitespace().nth(1).unwrap_or("/").to_owned();
    let header = |wanted: &str| {
        head.lines().find_map(|l| {
            let (name, value) = l.split_once(':')?;
            name.eq_ignore_ascii_case(wanted).then(|| value.trim().to_owned())
        })
    };
    let range = header("range");
    *state.last_range.lock().unwrap() = range.clone();
    state.seen.lock().unwrap().push(Seen { path: path.clone(), authorization: header("authorization"), range: range.clone() });

    let body = match state.routes.lock().unwrap().get(&path) {
        None => {
            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnot found");
            return;
        }
        Some(Route::Redirect(location)) => {
            let _ = write!(
                stream,
                "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            return;
        }
        Some(Route::Fixed { status, headers, body }) => {
            let mut answer = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
            for (name, value) in headers {
                answer.push_str(&format!("{name}: {value}\r\n"));
            }
            answer.push_str("\r\n");
            let _ = stream.write_all(answer.as_bytes()).and_then(|()| stream.write_all(body));
            return;
        }
        Some(Route::Body(body)) => body.clone(),
    };
    let len = body.len();
    let start = range
        .filter(|_| !state.ignore_range)
        .and_then(|r| r.strip_prefix("bytes=")?.strip_suffix('-')?.parse::<usize>().ok());
    let (status, from, extra) = match start {
        Some(s) if s >= len => {
            let _ = write!(
                stream,
                "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{len}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            return;
        }
        Some(s) => ("206 Partial Content", s, format!("Content-Range: bytes {s}-{}/{len}\r\n", len - 1)),
        None => ("200 OK", 0, String::new()),
    };
    let header = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\n{extra}Accept-Ranges: bytes\r\nConnection: close\r\n\r\n",
        len - from
    );
    if stream.write_all(header.as_bytes()).is_err() {
        return;
    }
    for piece in body[from..].chunks(8 * 1024) {
        if stream.write_all(piece).and_then(|()| stream.flush()).is_err() {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

pub fn machine(gpu: Option<Gpu>) -> Hardware {
    Hardware {
        os: "windows".into(),
        arch: "x86_64".into(),
        cpu: Cpu { name: "Test CPU".into(), cores: 8, threads: 16, avx2: true, avx512: false },
        ram_total: 32 * GIB,
        ram_available: 20 * GIB,
        gpus: gpu.into_iter().collect(),
    }
}

pub fn gpu(vendor: Vendor, driver: Option<&str>) -> Gpu {
    Gpu {
        name: format!("{vendor:?} Test GPU"),
        vendor,
        memory_total: 16 * GIB,
        memory_free: Some(14 * GIB),
        driver: driver.map(str::to_owned),
        integrated: false,
        unified: vendor == Vendor::Apple,
    }
}

pub fn sample_summary() -> ModelSummary {
    ModelSummary {
        id: "org/Tiny-GGUF".into(),
        author: "org".into(),
        name: "Tiny-GGUF".into(),
        downloads: 1,
        likes: 1,
        last_modified: None,
        created_at: None,
        params: Some(135_000_000),
        active_params: None,
        architecture: Some("llama".into()),
        context_length: Some(8192),
        license: None,
        task: None,
        kind: Default::default(),
        base_model: None,
        gated: false,
    }
}

pub fn sample_variant() -> Variant {
    Variant {
        quant: "Q4_K_M".into(),
        files: vec![RemoteFile { path: "tiny-Q4_K_M.gguf".into(), size: 10, sha256: None }],
        size: 10,
    }
}
