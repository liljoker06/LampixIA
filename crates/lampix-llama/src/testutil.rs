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

use lampix_hardware::{Cpu, Gpu, Hardware, Vendor};
use lampix_hub::{ModelSummary, RemoteFile, Variant};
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
    let dir = std::env::temp_dir().join("lampix-llama-tests").join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

struct Shared {
    routes: Mutex<HashMap<String, Vec<u8>>>,
    ignore_range: bool,
    requests: AtomicUsize,
    last_range: Mutex<Option<String>>,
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
            routes: Mutex::new(routes.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()),
            ignore_range,
            requests: AtomicUsize::new(0),
            last_range: Mutex::new(None),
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

    pub fn add(&self, path: &str, body: Vec<u8>) {
        self.shared.routes.lock().unwrap().insert(path.to_owned(), body);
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
    let range = head.lines().find_map(|l| {
        let (name, value) = l.split_once(':')?;
        name.eq_ignore_ascii_case("range").then(|| value.trim().to_owned())
    });
    *state.last_range.lock().unwrap() = range.clone();

    let Some(body) = state.routes.lock().unwrap().get(&path).cloned() else {
        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnot found");
        return;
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
