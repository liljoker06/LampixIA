//! Resumable, verified downloads: data goes to `<file>.part`, resumes with an HTTP
//! Range request, is hashed on the fly, and is renamed to its final name only once
//! its size and SHA-256 match. A cancelled download keeps its `.part` to resume later.
//!
//! A Hugging Face token rides on the first request only: Hugging Face answers file
//! downloads with a redirect to a CDN on another host, and reqwest's redirect policy
//! drops `Authorization` whenever the host, port or scheme changes (Range is kept, so
//! resuming works through the redirect). The tests below prove both.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use futures_util::StreamExt;
use djinio_core::{Cancel, Progress};
use djinio_i18n::tr;
use reqwest::{
    StatusCode,
    header::{CONTENT_RANGE, RANGE, USER_AGENT},
};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{Error, Result, hex, io_err, writing};

/// A stalled connection fails after this long without data (the `.part` stays).
const STALL: Duration = Duration::from_secs(60);
const EMIT_EVERY: Duration = Duration::from_millis(100);

pub(crate) struct FileSpec<'a> {
    pub url: String,
    pub dest: &'a Path,
    /// Expected size; `None` (or 0) when unknown.
    pub size: Option<u64>,
    /// Expected SHA-256, hex.
    pub sha256: Option<&'a str>,
    /// Sent as a bearer token on the first request, as given: the caller decides
    /// (`djinio_hub::token_for`) that the URL is on Hugging Face.
    pub token: Option<&'a str>,
    /// Hugging Face repository of the file, to explain access errors
    /// (gated repository, refused token). `None` for other downloads.
    pub repo: Option<&'a str>,
}

/// Overall byte progress across several files, throttled.
pub(crate) struct Meter<'a> {
    progress: &'a (dyn Fn(Progress) + Send + Sync),
    message: String,
    total: Option<u64>,
    done: u64,
    last: Option<Instant>,
}

impl<'a> Meter<'a> {
    pub fn new(progress: &'a (dyn Fn(Progress) + Send + Sync), message: String, total: Option<u64>) -> Self {
        Self { progress, message, total, done: 0, last: None }
    }

    pub fn add(&mut self, bytes: u64) {
        self.done += bytes;
        self.emit(false);
    }

    fn sub(&mut self, bytes: u64) {
        self.done = self.done.saturating_sub(bytes);
        self.emit(true);
    }

    pub fn emit(&mut self, force: bool) {
        if force || self.last.is_none_or(|t| t.elapsed() >= EMIT_EVERY) {
            (self.progress)(Progress::bytes(self.message.clone(), self.done, self.total));
            self.last = Some(Instant::now());
        }
    }
}

pub(crate) fn part_path(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().unwrap_or_default().to_owned();
    name.push(".part");
    dest.with_file_name(name)
}

/// A write error, told apart when the drive is full: the `.part` stays, and the
/// message says to free space and resume.
fn write_error(name: &str, dest: &Path) -> impl FnOnce(std::io::Error) -> Error {
    let context = writing(name);
    let folder = dest.parent().unwrap_or(dest).to_path_buf();
    move |source| {
        if is_disk_full(&source) { Error::DiskFull { folder } } else { Error::Io { context, source } }
    }
}

pub(crate) fn is_disk_full(error: &std::io::Error) -> bool {
    // ERROR_HANDLE_DISK_FULL and ERROR_DISK_FULL on Windows, ENOSPC elsewhere.
    let raw: &[i32] = if cfg!(windows) { &[39, 112] } else { &[28] };
    error.kind() == std::io::ErrorKind::StorageFull
        || error.kind() == std::io::ErrorKind::QuotaExceeded
        || error.raw_os_error().is_some_and(|code| raw.contains(&code))
}

fn display_name(dest: &Path) -> String {
    dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Downloads `file` unless it is already complete. Adds its bytes to `meter`.
pub(crate) async fn fetch(
    client: &reqwest::Client,
    file: &FileSpec<'_>,
    meter: &mut Meter<'_>,
    cancel: &Cancel,
) -> Result<()> {
    let expected = file.size.filter(|s| *s > 0);
    let name = display_name(file.dest);

    // A final file only exists once it was verified.
    if let Ok(meta) = tokio::fs::metadata(file.dest).await
        && meta.is_file()
        && expected.is_none_or(|s| s == meta.len())
    {
        meter.add(meta.len());
        return Ok(());
    }

    let part = part_path(file.dest);
    let mut have = tokio::fs::metadata(&part).await.map(|m| m.len()).unwrap_or(0);
    if expected.is_some_and(|s| have > s) {
        remove(&part).await;
        have = 0;
    }
    let mut hasher = Sha256::new();
    if have > 0 {
        hash_existing(&part, &mut hasher, cancel).await?;
        meter.add(have);
    }

    let mut restarted = false;
    loop {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let mut request = client.get(&file.url).header(USER_AGENT, crate::USER_AGENT);
        if let Some(token) = file.token {
            request = request.bearer_auth(token);
        }
        if have > 0 {
            request = request.header(RANGE, format!("bytes={have}-"));
        }
        let response = request.send().await?;
        let status = response.status();

        let append = match status {
            StatusCode::PARTIAL_CONTENT if have > 0 && range_start(&response) == Some(have) => true,
            // The .part is already complete.
            StatusCode::RANGE_NOT_SATISFIABLE if have > 0 && expected == Some(have) => break,
            StatusCode::PARTIAL_CONTENT | StatusCode::RANGE_NOT_SATISFIABLE => {
                // The server disagrees with our .part: start over once, without Range.
                if restarted {
                    return Err(Error::Status { url: file.url.clone(), status: status.as_u16() });
                }
                restarted = true;
                remove(&part).await;
                meter.sub(have);
                have = 0;
                hasher = Sha256::new();
                continue;
            }
            s if s.is_success() => {
                // 200: the whole file (the server ignored Range, or there was nothing to resume).
                if have > 0 {
                    meter.sub(have);
                    have = 0;
                    hasher = Sha256::new();
                }
                false
            }
            s => {
                if let Some(repo) = file.repo {
                    // Hugging Face says why: gated repository, refused token…
                    if let Err(error) = djinio_hub::check_access(response, repo, file.token.is_some()).await {
                        return Err(error.into());
                    }
                }
                return Err(Error::Status { url: file.url.clone(), status: s.as_u16() });
            }
        };

        let mut out = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(append)
            .truncate(!append)
            .open(&part)
            .await
            .map_err(write_error(&name, file.dest))?;

        let mut stream = response.bytes_stream();
        loop {
            let next = tokio::time::timeout(STALL, stream.next()).await.map_err(|_| {
                Error::Invalid(tr!(
                    "downloading {name} stalled (no data received)",
                    "le téléchargement de {name} est bloqué (aucune donnée reçue)",
                    "la descarga de {name} se bloqueó (no se reciben datos)",
                ))
            })?;
            let Some(chunk) = next else { break };
            let chunk = chunk?;
            if cancel.is_cancelled() {
                out.flush().await.ok();
                return Err(Error::Cancelled);
            }
            out.write_all(&chunk).await.map_err(write_error(&name, file.dest))?;
            hasher.update(&chunk);
            have += chunk.len() as u64;
            meter.add(chunk.len() as u64);
        }
        out.flush().await.map_err(write_error(&name, file.dest))?;
        break;
    }

    if let Some(size) = expected
        && have != size
    {
        remove(&part).await;
        return Err(Error::Size { file: name, expected: size, actual: have });
    }
    if let Some(sha) = file.sha256
        && !hex(&hasher.finalize()).eq_ignore_ascii_case(sha.trim())
    {
        remove(&part).await;
        return Err(Error::Checksum { file: name });
    }
    let finishing = tr!("finishing {name}", "finalisation de {name}", "al finalizar {name}");
    tokio::fs::rename(&part, file.dest).await.map_err(io_err(finishing))?;
    meter.emit(true);
    Ok(())
}

/// Start offset of a 206 response: `Content-Range: bytes 100-199/200`.
fn range_start(response: &reqwest::Response) -> Option<u64> {
    let value = response.headers().get(CONTENT_RANGE)?.to_str().ok()?;
    let range = value.trim().strip_prefix("bytes")?.trim_start();
    range.split('-').next()?.trim().parse().ok()
}

async fn hash_existing(part: &Path, hasher: &mut Sha256, cancel: &Cancel) -> Result<()> {
    let reading = || {
        tr!(
            "reading the partial download",
            "lecture du téléchargement partiel",
            "al leer la descarga parcial",
        )
    };
    let mut file = tokio::fs::File::open(part).await.map_err(io_err(reading()))?;
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let n = file.read(&mut buffer).await.map_err(io_err(reading()))?;
        if n == 0 {
            return Ok(());
        }
        hasher.update(&buffer[..n]);
    }
}

async fn remove(path: &Path) {
    let _ = tokio::fs::remove_file(path).await;
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::testutil::{FakeServer, payload, sha256_hex, temp_dir};

    fn spec<'a>(url: String, dest: &'a Path, data: &[u8], sha: &'a str) -> FileSpec<'a> {
        FileSpec { url, dest, size: Some(data.len() as u64), sha256: Some(sha), token: None, repo: None }
    }

    #[tokio::test]
    async fn downloads_and_verifies() {
        let data = payload(200_000);
        let sha = sha256_hex(&data);
        let server = FakeServer::start([("/f.bin", data.clone())], false);
        let dir = temp_dir("download-ok");
        let dest = dir.join("f.bin");
        let seen = Mutex::new(Vec::new());
        let progress = |p: Progress| seen.lock().unwrap().push(p.done);
        let mut meter = Meter::new(&progress, "dl".into(), Some(data.len() as u64));
        fetch(&reqwest::Client::new(), &spec(server.url("/f.bin"), &dest, &data, &sha), &mut meter, &Cancel::default())
            .await
            .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        assert!(!part_path(&dest).exists());
        assert_eq!(*seen.lock().unwrap().last().unwrap(), data.len() as u64);

        // Already there: no new request.
        let requests = server.requests();
        let mut meter = Meter::new(&progress, "dl".into(), None);
        fetch(&reqwest::Client::new(), &spec(server.url("/f.bin"), &dest, &data, &sha), &mut meter, &Cancel::default())
            .await
            .unwrap();
        assert_eq!(server.requests(), requests);
    }

    #[tokio::test]
    async fn cancel_keeps_the_part_and_resume_uses_range() {
        let data = payload(400_000);
        let sha = sha256_hex(&data);
        let server = FakeServer::start([("/big.bin", data.clone())], false);
        let dir = temp_dir("download-resume");
        let dest = dir.join("big.bin");

        let cancel = Cancel::default();
        let trigger = cancel.clone();
        let progress = move |p: Progress| {
            if p.done > 0 {
                trigger.cancel();
            }
        };
        let mut meter = Meter::new(&progress, "dl".into(), None);
        let error = fetch(&reqwest::Client::new(), &spec(server.url("/big.bin"), &dest, &data, &sha), &mut meter, &cancel)
            .await
            .unwrap_err();
        assert!(matches!(error, Error::Cancelled), "{error}");
        let partial = std::fs::metadata(part_path(&dest)).unwrap().len();
        assert!(partial > 0 && partial < data.len() as u64, "partial = {partial}");
        assert!(!dest.exists());

        let done = Arc::new(Mutex::new(0));
        let sink = done.clone();
        let progress = move |p: Progress| *sink.lock().unwrap() = p.done;
        let mut meter = Meter::new(&progress, "dl".into(), None);
        fetch(&reqwest::Client::new(), &spec(server.url("/big.bin"), &dest, &data, &sha), &mut meter, &Cancel::default())
            .await
            .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        assert_eq!(server.last_range().as_deref(), Some(format!("bytes={partial}-").as_str()));
        assert_eq!(*done.lock().unwrap(), data.len() as u64);
    }

    #[tokio::test]
    async fn restarts_when_the_server_ignores_range() {
        let data = payload(100_000);
        let sha = sha256_hex(&data);
        let server = FakeServer::start([("/f.bin", data.clone())], true);
        let dir = temp_dir("download-norange");
        let dest = dir.join("f.bin");
        std::fs::write(part_path(&dest), &data[..1000]).unwrap();
        let progress = |_: Progress| {};
        let mut meter = Meter::new(&progress, "dl".into(), None);
        fetch(&reqwest::Client::new(), &spec(server.url("/f.bin"), &dest, &data, &sha), &mut meter, &Cancel::default())
            .await
            .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), data);
    }

    #[tokio::test]
    async fn checksum_mismatch_discards_the_file() {
        let data = payload(50_000);
        let server = FakeServer::start([("/f.bin", data.clone())], false);
        let dir = temp_dir("download-badsha");
        let dest = dir.join("f.bin");
        let wrong = "0".repeat(64);
        let progress = |_: Progress| {};
        let mut meter = Meter::new(&progress, "dl".into(), None);
        let error = fetch(&reqwest::Client::new(), &spec(server.url("/f.bin"), &dest, &data, &wrong), &mut meter, &Cancel::default())
            .await
            .unwrap_err();
        assert!(matches!(error, Error::Checksum { .. }), "{error}");
        assert!(!dest.exists());
        assert!(!part_path(&dest).exists());
    }

    #[tokio::test]
    async fn corrupt_part_is_detected_on_resume() {
        let data = payload(80_000);
        let sha = sha256_hex(&data);
        let server = FakeServer::start([("/f.bin", data.clone())], false);
        let dir = temp_dir("download-corrupt-part");
        let dest = dir.join("f.bin");
        std::fs::write(part_path(&dest), vec![0xFFu8; 5000]).unwrap();
        let progress = |_: Progress| {};
        let mut meter = Meter::new(&progress, "dl".into(), None);
        let error = fetch(&reqwest::Client::new(), &spec(server.url("/f.bin"), &dest, &data, &sha), &mut meter, &Cancel::default())
            .await
            .unwrap_err();
        assert!(matches!(error, Error::Checksum { .. }), "{error}");
        // The bad .part is gone: the next attempt starts clean and succeeds.
        let mut meter = Meter::new(&progress, "dl".into(), None);
        fetch(&reqwest::Client::new(), &spec(server.url("/f.bin"), &dest, &data, &sha), &mut meter, &Cancel::default())
            .await
            .unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), data);
    }

    /// Hugging Face answers a file with a 302 to a CDN on another host: the token
    /// must reach Hugging Face and never the CDN, while Range still follows the
    /// redirect so a download resumes. Two local servers on different ports are two
    /// origins for reqwest, like huggingface.co and its CDN.
    #[tokio::test]
    async fn token_stays_on_the_first_host_through_a_redirect() {
        let data = payload(120_000);
        let sha = sha256_hex(&data);
        let cdn = FakeServer::start([("/blob/f.gguf", data.clone())], false);
        let hub = FakeServer::start([], false);
        hub.redirect("/org/repo/resolve/main/f.gguf", &cdn.url("/blob/f.gguf"));

        let dir = temp_dir("download-token-redirect");
        let dest = dir.join("f.gguf");
        // A partial download from an earlier attempt: the resume goes through the redirect.
        std::fs::write(part_path(&dest), &data[..1000]).unwrap();
        let progress = |_: Progress| {};
        let mut meter = Meter::new(&progress, "dl".into(), None);
        let file = FileSpec {
            token: Some("hf_secret"),
            repo: Some("org/repo"),
            ..spec(hub.url("/org/repo/resolve/main/f.gguf"), &dest, &data, &sha)
        };
        fetch(&reqwest::Client::new(), &file, &mut meter, &Cancel::default()).await.unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), data);

        let to_hub = hub.seen();
        assert_eq!(to_hub.len(), 1);
        assert_eq!(to_hub[0].path, "/org/repo/resolve/main/f.gguf");
        assert_eq!(to_hub[0].authorization.as_deref(), Some("Bearer hf_secret"));
        let to_cdn = cdn.seen();
        assert_eq!(to_cdn.len(), 1);
        assert_eq!(to_cdn[0].path, "/blob/f.gguf");
        assert_eq!(to_cdn[0].authorization, None, "the token leaked to the CDN");
        assert_eq!(to_cdn[0].range.as_deref(), Some("bytes=1000-"), "Range lost on the redirect");
    }

    #[tokio::test]
    async fn without_a_token_no_authorization_is_sent() {
        let data = payload(10_000);
        let sha = sha256_hex(&data);
        let server = FakeServer::start([("/f.gguf", data.clone())], false);
        let dir = temp_dir("download-anonymous");
        let dest = dir.join("f.gguf");
        let progress = |_: Progress| {};
        let mut meter = Meter::new(&progress, "dl".into(), None);
        let file = FileSpec { repo: Some("org/repo"), ..spec(server.url("/f.gguf"), &dest, &data, &sha) };
        fetch(&reqwest::Client::new(), &file, &mut meter, &Cancel::default()).await.unwrap();
        assert!(server.seen().iter().all(|s| s.authorization.is_none()));
    }

    async fn fetch_error(server: &FakeServer, path: &str, token: Option<&str>, dir_name: &str) -> Error {
        let dir = temp_dir(dir_name);
        let dest = dir.join("f.gguf");
        let progress = |_: Progress| {};
        let mut meter = Meter::new(&progress, "dl".into(), None);
        let file = FileSpec { url: server.url(path), dest: &dest, size: None, sha256: None, token, repo: Some("org/gated") };
        let error = fetch(&reqwest::Client::new(), &file, &mut meter, &Cancel::default()).await.unwrap_err();
        assert!(!dest.exists() && !part_path(&dest).exists());
        error
    }

    #[tokio::test]
    async fn gated_and_refused_downloads_are_explained() {
        let server = FakeServer::start([], false);
        let restricted = "Access to model org/gated is restricted. You must have access to it and be authenticated to access it. Please log in.";
        server.fixed(
            "/anonymous",
            "401 Unauthorized",
            &[("X-Error-Code", "GatedRepo"), ("X-Error-Message", restricted)],
            restricted,
        );
        server.fixed(
            "/not-accepted",
            "403 Forbidden",
            &[("X-Error-Code", "GatedRepo")],
            r#"{"error": "Access to model org/gated is restricted and you are not in the authorized list."}"#,
        );
        server.fixed("/bad-token", "401 Unauthorized", &[], r#"{"error": "Invalid username or password."}"#);

        let error = fetch_error(&server, "/anonymous", None, "download-gated-anon").await;
        assert!(
            matches!(&error, Error::Hub(djinio_hub::Error::Gated { repo, with_token: false }) if repo == "org/gated"),
            "{error:?}"
        );
        assert!(error.to_string().starts_with("This model is gated"), "{error}");

        let error = fetch_error(&server, "/not-accepted", Some("hf_x"), "download-gated-token").await;
        assert!(matches!(error, Error::Hub(djinio_hub::Error::Gated { with_token: true, .. })), "{error:?}");

        let error = fetch_error(&server, "/bad-token", Some("hf_x"), "download-bad-token").await;
        assert!(matches!(error, Error::Hub(djinio_hub::Error::InvalidToken)), "{error:?}");

        // Not a Hugging Face file: the plain status, as before.
        let dir = temp_dir("download-gated-norepo");
        let dest = dir.join("f.gguf");
        let progress = |_: Progress| {};
        let mut meter = Meter::new(&progress, "dl".into(), None);
        let file = FileSpec { url: server.url("/anonymous"), dest: &dest, size: None, sha256: None, token: None, repo: None };
        let error = fetch(&reqwest::Client::new(), &file, &mut meter, &Cancel::default()).await.unwrap_err();
        assert!(matches!(error, Error::Status { status: 401, .. }), "{error:?}");
    }

    #[tokio::test]
    async fn http_errors_carry_the_status() {
        let server = FakeServer::start([("/exists", vec![1])], false);
        let dir = temp_dir("download-404");
        let dest = dir.join("missing.bin");
        let progress = |_: Progress| {};
        let mut meter = Meter::new(&progress, "dl".into(), None);
        let file = FileSpec { url: server.url("/missing"), dest: &dest, size: None, sha256: None, token: None, repo: None };
        let error = fetch(&reqwest::Client::new(), &file, &mut meter, &Cancel::default()).await.unwrap_err();
        assert!(matches!(error, Error::Status { status: 404, .. }), "{error}");
    }
}
