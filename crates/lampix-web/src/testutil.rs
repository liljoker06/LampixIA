//! Test helpers: a throwaway HTTP server on 127.0.0.1, and a [`Web`] allowed to reach it.

use std::{
    collections::HashMap,
    io::{Read, Write},
    net::{IpAddr, Ipv4Addr, TcpListener, TcpStream},
    sync::{Arc, Mutex},
    time::Duration,
};

use crate::{Config, Web};

/// Identifies the live tests to the sites they visit.
pub const LIVE_USER_AGENT: &str =
    concat!("LampixIA/", env!("CARGO_PKG_VERSION"), " (+https://github.com/liljoker06/LampixIA)");

/// A [`Web`] whose fetch guard lets the test server (127.0.0.1, written literally)
/// through, and nothing else; `configure` adjusts the rest.
pub fn test_web(configure: impl FnOnce(&mut Config)) -> Web {
    let mut config = Config {
        allowed_ips: vec![IpAddr::V4(Ipv4Addr::LOCALHOST)],
        engine_interval: Duration::from_millis(10),
        ..Config::default()
    };
    configure(&mut config);
    Web::with_config("LampixIA-tests", config).unwrap()
}

#[derive(Clone)]
enum Reply {
    /// Status line ("404 Not Found"), headers, body.
    Fixed { status: String, headers: Vec<(String, String)>, body: Vec<u8> },
    /// `302 Found` to this location.
    Redirect(String),
    /// Accepts the request and never answers.
    Hang,
}

/// What one request carried.
#[derive(Debug, Clone)]
pub struct Seen {
    /// Path and query.
    pub target: String,
    pub user_agent: Option<String>,
    pub accept: Option<String>,
    pub accept_language: Option<String>,
    pub referer: Option<String>,
}

#[derive(Default)]
struct Shared {
    routes: Mutex<HashMap<String, Reply>>,
    seen: Mutex<Vec<Seen>>,
}

/// Answers fixed replies by path (the query is ignored for routing).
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

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    fn route(&self, path: &str, reply: Reply) {
        self.shared.routes.lock().unwrap().insert(path.to_owned(), reply);
    }

    pub fn page(&self, path: &str, content_type: &str, body: &str) {
        self.bytes(path, content_type, body.as_bytes().to_vec());
    }

    pub fn bytes(&self, path: &str, content_type: &str, body: Vec<u8>) {
        let headers = vec![("Content-Type".to_owned(), content_type.to_owned())];
        self.route(path, Reply::Fixed { status: "200 OK".into(), headers, body });
    }

    pub fn fixed(&self, path: &str, status: &str, headers: &[(&str, &str)], body: &str) {
        let headers = headers.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        self.route(path, Reply::Fixed { status: status.into(), headers, body: body.as_bytes().to_vec() });
    }

    pub fn redirect(&self, path: &str, location: &str) {
        self.route(path, Reply::Redirect(location.to_owned()));
    }

    pub fn hang(&self, path: &str) {
        self.route(path, Reply::Hang);
    }

    /// Every request received so far, in order.
    pub fn seen(&self) -> Vec<Seen> {
        self.shared.seen.lock().unwrap().clone()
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
    let head = String::from_utf8_lossy(&head).into_owned();
    let target = head.split_whitespace().nth(1).unwrap_or("/").to_owned();
    let header = |wanted: &str| {
        head.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case(wanted).then(|| value.trim().to_owned())
        })
    };
    state.seen.lock().unwrap().push(Seen {
        target: target.clone(),
        user_agent: header("user-agent"),
        accept: header("accept"),
        accept_language: header("accept-language"),
        referer: header("referer"),
    });
    let path = target.split('?').next().unwrap_or("/");
    let reply = state.routes.lock().unwrap().get(path).cloned();
    match reply {
        None => {
            let _ =
                stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 9\r\nConnection: close\r\n\r\nnot found");
        }
        Some(Reply::Redirect(location)) => {
            let _ = write!(
                stream,
                "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
        }
        Some(Reply::Hang) => std::thread::sleep(Duration::from_secs(5)),
        Some(Reply::Fixed { status, headers, body }) => {
            let mut answer = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n", body.len());
            for (name, value) in headers {
                answer.push_str(&format!("{name}: {value}\r\n"));
            }
            answer.push_str("\r\n");
            if stream.write_all(answer.as_bytes()).is_err() {
                return;
            }
            // In pieces, so a client that stops reading stops the server too.
            for piece in body.chunks(64 * 1024) {
                if stream.write_all(piece).is_err() {
                    return;
                }
            }
        }
    }
}
