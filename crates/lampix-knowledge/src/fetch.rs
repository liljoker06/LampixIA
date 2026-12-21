//! Downloads from the data server: the manifest, then each file it lists, checked
//! against the size and SHA-256 the manifest gives before anything uses it.

use std::time::Instant;

use lampix_core::{Cancel, Progress};
use reqwest::header::CACHE_CONTROL;
use sha2::{Digest, Sha256};
use url::Url;

use crate::{Error, FileEntry, MANIFEST_TIMEOUT, MAX_MANIFEST_BYTES, Manifest, Result, STALL, manifest};

const EMIT_EVERY: std::time::Duration = std::time::Duration::from_millis(100);

pub(crate) async fn manifest(client: &reqwest::Client, base: &Url) -> Result<Manifest> {
    let url = base.join("manifest.json").map_err(|e| Error::Invalid { what: "manifest", reason: e.to_string() })?;
    let request = async {
        let response = send(client, &url).await?;
        read_capped(response, MAX_MANIFEST_BYTES, "manifest", &mut |_| {}, &Cancel::default()).await
    };
    let bytes = tokio::time::timeout(MANIFEST_TIMEOUT, request).await.map_err(|_| Error::Stalled)??;
    manifest::parse(&bytes)
}

/// Downloads a file the manifest lists and checks it. `message` is the progress step
/// shown while the bytes arrive.
pub(crate) async fn file(
    client: &reqwest::Client,
    url: &Url,
    entry: &FileEntry,
    what: &'static str,
    message: &str,
    progress: &(dyn Fn(Progress) + Send + Sync),
    cancel: &Cancel,
) -> Result<Vec<u8>> {
    let response = tokio::time::timeout(STALL, send(client, url)).await.map_err(|_| Error::Stalled)??;
    let mut last: Option<Instant> = None;
    let mut report = |done: u64| {
        if last.is_none_or(|at| at.elapsed() >= EMIT_EVERY) {
            last = Some(Instant::now());
            progress(Progress::bytes(message, done, Some(entry.size)));
        }
    };
    // One byte more than announced is enough to know the file is not the one listed.
    let bytes = match read_capped(response, entry.size, what, &mut report, cancel).await {
        Err(Error::TooLarge { .. }) => return Err(Error::Integrity { what }),
        other => other?,
    };
    progress(Progress::bytes(message, bytes.len() as u64, Some(entry.size)));
    if bytes.len() as u64 != entry.size || !hex(&Sha256::digest(&bytes)).eq_ignore_ascii_case(entry.sha256.trim()) {
        return Err(Error::Integrity { what });
    }
    Ok(bytes)
}

async fn send(client: &reqwest::Client, url: &Url) -> Result<reqwest::Response> {
    // Pages are cached a few minutes by the CDN: asking for a fresh copy costs nothing.
    let response = client.get(url.clone()).header(CACHE_CONTROL, "no-cache").send().await?;
    let status = response.status();
    if !status.is_success() {
        return Err(Error::Status { url: url.to_string(), status: status.as_u16() });
    }
    Ok(response)
}

/// The body, refused past `max` bytes: neither a wrong file nor a broken server can
/// fill the memory.
async fn read_capped(
    mut response: reqwest::Response,
    max: u64,
    what: &'static str,
    report: &mut (dyn FnMut(u64) + Send),
    cancel: &Cancel,
) -> Result<Vec<u8>> {
    if response.content_length().is_some_and(|length| length > max) {
        return Err(Error::TooLarge { what });
    }
    let mut bytes = Vec::with_capacity(usize::try_from(max.min(1 << 20)).unwrap_or(0));
    loop {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let chunk = tokio::time::timeout(STALL, response.chunk()).await.map_err(|_| Error::Stalled)??;
        let Some(chunk) = chunk else { break };
        if bytes.len() as u64 + chunk.len() as u64 > max {
            return Err(Error::TooLarge { what });
        }
        bytes.extend_from_slice(&chunk);
        report(bytes.len() as u64);
    }
    Ok(bytes)
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}
