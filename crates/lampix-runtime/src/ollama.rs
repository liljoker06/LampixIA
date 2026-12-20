//! Ollama's own API (not its OpenAI-compatible one): list, pull and delete models, plus
//! where Ollama lives on this machine.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use futures_util::StreamExt;
use lampix_core::{Cancel, Progress};
use serde::{Deserialize, Serialize};

use crate::{Error, ProgressFn, Result, command::until_cancelled, package::of, paths};

pub const DEFAULT_URL: &str = "http://127.0.0.1:11434";

/// Processes of a running Ollama, tray app first (it restarts the server it owns).
pub(crate) const PROCESSES: &[&str] = if cfg!(windows) {
    &["ollama app.exe", "ollama.exe", "ollama_llama_server.exe"]
} else {
    &["Ollama", "ollama", "ollama_llama_server"]
};

/// A model in Ollama's local store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OllamaModel {
    /// "qwen3:8b" or "hf.co/unsloth/Qwen3-8B-GGUF:Q4_K_M".
    pub name: String,
    pub size: u64,
    /// "8.2B".
    pub parameter_size: Option<String>,
    /// "Q4_K_M".
    pub quantization: Option<String>,
    pub modified_at: Option<String>,
}

/// The name under which Ollama pulls a GGUF straight from Hugging Face.
pub fn hf_model_name(repo: &str, quant: &str) -> String {
    format!("hf.co/{}:{}", repo.trim().trim_matches('/'), quant.trim())
}

/// "http://127.0.0.1:11434/v1/" -> "http://127.0.0.1:11434".
fn root(base_url: &str) -> &str {
    let url = base_url.trim().trim_end_matches('/');
    url.strip_suffix("/v1").unwrap_or(url).trim_end_matches('/')
}

#[derive(Deserialize)]
struct ErrorBody {
    error: String,
}

/// Turns a non-2xx answer into `Error::Status` with Ollama's own message.
async fn check(response: reqwest::Response) -> Result<reqwest::Response> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = response.text().await.unwrap_or_default();
    let message = serde_json::from_str::<ErrorBody>(&body)
        .map(|b| b.error)
        .unwrap_or_else(|_| body.trim().chars().take(300).collect());
    Err(Error::Status { status: status.as_u16(), message })
}

#[derive(Deserialize)]
struct Tags {
    #[serde(default)]
    models: Vec<ApiModel>,
}

#[derive(Deserialize)]
struct ApiModel {
    name: String,
    #[serde(default)]
    size: u64,
    modified_at: Option<String>,
    details: Option<ApiDetails>,
}

#[derive(Deserialize)]
struct ApiDetails {
    parameter_size: Option<String>,
    quantization_level: Option<String>,
}

/// Models in Ollama's store (`/api/tags`).
pub async fn list(client: &reqwest::Client, base_url: &str) -> Result<Vec<OllamaModel>> {
    let response = client
        .get(format!("{}/api/tags", root(base_url)))
        .timeout(Duration::from_secs(10))
        .send()
        .await?;
    let tags: Tags = check(response).await?.json().await.map_err(|e| Error::Invalid(e.to_string()))?;
    Ok(tags
        .models
        .into_iter()
        .map(|m| {
            let details = m.details;
            OllamaModel {
                name: m.name,
                size: m.size,
                parameter_size: details.as_ref().and_then(|d| d.parameter_size.clone()).filter(|s| !s.is_empty()),
                quantization: details.and_then(|d| d.quantization_level).filter(|s| !s.is_empty()),
                modified_at: m.modified_at,
            }
        })
        .collect())
}

/// Downloads `name` into Ollama (`/api/pull`, NDJSON progress). Cancelling closes the
/// connection, which makes Ollama stop the download.
pub async fn pull(
    client: &reqwest::Client,
    base_url: &str,
    name: &str,
    progress: ProgressFn<'_>,
    cancel: &Cancel,
) -> Result<()> {
    progress(Progress::step(format!("Préparation du téléchargement {}…", of(name))));
    let request = client
        .post(format!("{}/api/pull", root(base_url)))
        .json(&serde_json::json!({ "model": name, "name": name, "stream": true }))
        // A big model takes hours on a slow line: never let a client-wide timeout cut it.
        .timeout(Duration::from_secs(48 * 3600))
        .send();
    let response = check(until_cancelled(request, cancel).await??).await?;
    let mut stream = response.bytes_stream();
    let mut state = PullState::new(name);
    let mut buffer = Vec::new();
    while let Some(chunk) = until_cancelled(stream.next(), cancel).await? {
        buffer.extend_from_slice(&chunk?);
        while let Some(end) = buffer.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = buffer.drain(..=end).collect();
            if state.feed(&String::from_utf8_lossy(&line), progress)? {
                return Ok(());
            }
        }
    }
    if state.feed(&String::from_utf8_lossy(&buffer), progress)? {
        return Ok(());
    }
    Err(Error::Server(format!("le téléchargement {} s'est arrêté avant la fin", of(name))))
}

/// Removes `name` from Ollama's store.
pub async fn delete(client: &reqwest::Client, base_url: &str, name: &str) -> Result<()> {
    let response = client
        .delete(format!("{}/api/delete", root(base_url)))
        .json(&serde_json::json!({ "model": name, "name": name }))
        .timeout(Duration::from_secs(30))
        .send()
        .await?;
    check(response).await?;
    Ok(())
}

#[derive(Deserialize)]
struct VersionBody {
    version: String,
}

/// The version of the Ollama server answering at `base_url`, or `None` if none answers.
pub async fn server_version(client: &reqwest::Client, base_url: &str) -> Option<String> {
    let response = client
        .get(format!("{}/api/version", root(base_url)))
        .timeout(Duration::from_millis(1500))
        .send()
        .await
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    response.json::<VersionBody>().await.ok().map(|b| b.version)
}

#[derive(Deserialize)]
struct PullLine {
    status: Option<String>,
    digest: Option<String>,
    total: Option<u64>,
    completed: Option<u64>,
    error: Option<String>,
}

/// Turns `/api/pull` lines into progress, summing the layers' bytes.
pub(crate) struct PullState {
    downloading: String,
    layers: Vec<(String, u64, u64)>,
}

impl PullState {
    pub fn new(name: &str) -> Self {
        Self { downloading: format!("Téléchargement {}…", of(name)), layers: Vec::new() }
    }

    /// Reports one line. `Ok(true)` once Ollama says "success"; an error line becomes `Err`.
    pub fn feed(&mut self, line: &str, progress: ProgressFn<'_>) -> Result<bool> {
        let line = line.trim();
        if line.is_empty() {
            return Ok(false);
        }
        let Ok(event) = serde_json::from_str::<PullLine>(line) else {
            return Ok(false);
        };
        if let Some(error) = event.error {
            return Err(Error::Server(format!("Ollama : {error}")));
        }
        let Some(status) = event.status else {
            return Ok(false);
        };
        if let (Some(digest), Some(total)) = (event.digest, event.total) {
            let completed = event.completed.unwrap_or(0).min(total);
            match self.layers.iter_mut().find(|(d, ..)| *d == digest) {
                Some(layer) => *layer = (digest, completed, total),
                None => self.layers.push((digest, completed, total)),
            }
            let done = self.layers.iter().map(|(_, c, _)| c).sum();
            let total = self.layers.iter().map(|(.., t)| t).sum();
            progress(Progress::bytes(self.downloading.clone(), done, Some(total)));
            return Ok(false);
        }
        let message = match status.as_str() {
            "success" => return Ok(true),
            "pulling manifest" => "Récupération du manifeste…".to_owned(),
            "verifying sha256 digest" => "Vérification de l'intégrité…".to_owned(),
            "writing manifest" => "Enregistrement du modèle…".to_owned(),
            s if s.starts_with("removing") => "Nettoyage…".to_owned(),
            s if s.starts_with("pulling") => self.downloading.clone(),
            other => other.to_owned(),
        };
        progress(Progress::step(message));
        Ok(false)
    }
}

/// Reads the version out of `ollama --version`, which may also warn that no server runs.
pub(crate) fn parse_cli_version(text: &str) -> Option<String> {
    let mut found = None;
    for line in text.lines() {
        if let Some(at) = line.find("client version is ") {
            return first_token(&line[at + "client version is ".len()..]);
        }
        if let Some(at) = line.find("version is ") {
            found = first_token(&line[at + "version is ".len()..]);
        }
    }
    found
}

fn first_token(text: &str) -> Option<String> {
    let token = text.split_whitespace().next()?;
    crate::version::looks_like_version(token).then(|| token.to_owned())
}

/// The `ollama` executable, wherever the official installer or a package manager put it.
pub(crate) fn exe_path() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if cfg!(windows) {
        if let Some(local) = paths::local_app_data() {
            candidates.push(local.join(r"Programs\Ollama\ollama.exe"));
        }
    } else {
        candidates.extend(["/opt/homebrew/bin/ollama", "/usr/local/bin/ollama", "/usr/bin/ollama"].map(PathBuf::from));
        candidates.push(PathBuf::from("/Applications/Ollama.app/Contents/Resources/ollama"));
    }
    paths::first_file(candidates).or_else(|| paths::find_in_path(&paths::exe_name("ollama")))
}

/// The official Windows installer's uninstaller, used when winget is missing.
pub(crate) fn windows_uninstaller() -> Option<PathBuf> {
    let path = paths::local_app_data()?.join(r"Programs\Ollama\unins000.exe");
    paths::is_file(&path).then_some(path)
}

/// Starts `ollama serve` detached and hidden: it keeps running after LampixIA quits,
/// like the tray app would. Output goes to `log`.
pub(crate) fn spawn_serve(exe: &Path, log: &Path) -> std::io::Result<std::process::Child> {
    use std::process::Stdio;

    let mut cmd = std::process::Command::new(exe);
    cmd.arg("serve").stdin(Stdio::null());
    if let Some(dir) = log.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match std::fs::OpenOptions::new().create(true).append(true).open(log) {
        Ok(file) => {
            let copy = file.try_clone()?;
            cmd.stdout(file).stderr(copy);
        }
        Err(_) => {
            cmd.stdout(Stdio::null()).stderr(Stdio::null());
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use crate::command::{CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW};
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    cmd.spawn()
}

/// The last lines of a log file, for an error message.
pub(crate) fn log_tail(log: &Path, count: usize) -> String {
    let Ok(bytes) = std::fs::read(log) else {
        return String::new();
    };
    let start = bytes.len().saturating_sub(8 * 1024);
    let text = String::from_utf8_lossy(&bytes[start..]);
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    lines[lines.len().saturating_sub(count)..].join(" — ")
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[test]
    fn builds_hugging_face_names() {
        assert_eq!(hf_model_name("unsloth/Qwen3-8B-GGUF", "Q4_K_M"), "hf.co/unsloth/Qwen3-8B-GGUF:Q4_K_M");
        assert_eq!(hf_model_name(" /bartowski/x-GGUF/ ", "UD-Q4_K_XL"), "hf.co/bartowski/x-GGUF:UD-Q4_K_XL");
    }

    #[test]
    fn strips_the_openai_suffix() {
        assert_eq!(root("http://127.0.0.1:11434/v1/"), "http://127.0.0.1:11434");
        assert_eq!(root("http://127.0.0.1:11434/"), "http://127.0.0.1:11434");
        assert_eq!(root(DEFAULT_URL), DEFAULT_URL);
    }

    #[test]
    fn reads_cli_versions() {
        let offline = "Warning: could not connect to a running Ollama instance\nWarning: client version is 0.33.2\n";
        assert_eq!(parse_cli_version(offline).as_deref(), Some("0.33.2"));
        assert_eq!(parse_cli_version("ollama version is 0.40.25\n").as_deref(), Some("0.40.25"));
        let mismatch = "ollama version is 0.5.1\nWarning: client version is 0.5.4\n";
        assert_eq!(parse_cli_version(mismatch).as_deref(), Some("0.5.4"));
        assert_eq!(parse_cli_version("Error: something broke"), None);
    }

    fn feed_all(lines: &[&str]) -> (Result<bool>, Vec<Progress>) {
        let seen = Mutex::new(Vec::new());
        let progress = |p: Progress| seen.lock().unwrap().push(p);
        let mut state = PullState::new("qwen3:8b");
        let mut result = Ok(false);
        for line in lines {
            result = state.feed(line, &progress);
            if !matches!(result, Ok(false)) {
                break;
            }
        }
        (result, seen.into_inner().unwrap())
    }

    #[test]
    fn sums_layers_and_stops_on_success() {
        let (result, seen) = feed_all(&[
            r#"{"status":"pulling manifest"}"#,
            r#"{"status":"pulling aaa","digest":"sha256:aaa","total":1000,"completed":250}"#,
            r#"{"status":"pulling aaa","digest":"sha256:aaa","total":1000,"completed":1000}"#,
            r#"{"status":"pulling bbb","digest":"sha256:bbb","total":24}"#,
            "not json",
            r#"{"status":"verifying sha256 digest"}"#,
            r#"{"status":"writing manifest"}"#,
            r#"{"status":"success"}"#,
            r#"{"status":"never read"}"#,
        ]);
        assert!(result.unwrap());
        let summary: Vec<(String, u64, Option<u64>)> =
            seen.into_iter().map(|p| (p.message, p.done, p.total)).collect();
        assert_eq!(
            summary,
            [
                ("Récupération du manifeste…".into(), 0, None),
                ("Téléchargement de qwen3:8b…".into(), 250, Some(1000)),
                ("Téléchargement de qwen3:8b…".into(), 1000, Some(1000)),
                ("Téléchargement de qwen3:8b…".into(), 1000, Some(1024)),
                ("Vérification de l'intégrité…".into(), 0, None),
                ("Enregistrement du modèle…".into(), 0, None),
            ]
        );
    }

    #[test]
    fn an_error_line_fails_the_pull() {
        let (result, _) = feed_all(&[
            r#"{"status":"pulling manifest"}"#,
            r#"{"error":"pull model manifest: file does not exist"}"#,
        ]);
        let error = result.unwrap_err().to_string();
        assert!(error.contains("file does not exist"), "{error}");
    }
}
