//! Ollama's own API (not its OpenAI-compatible one): list, pull and delete models, plus
//! where Ollama lives on this machine.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use futures_util::StreamExt;
use lampix_core::{Cancel, Progress};
use lampix_i18n::{pick, tr};
use serde::{Deserialize, Serialize};

use crate::{Error, ProgressFn, Result, command::until_cancelled, package::of, paths, process::Proc};

/// Where Ollama listens when `OLLAMA_HOST` is not set.
pub const DEFAULT_URL: &str = "http://127.0.0.1:11434";

/// Where this machine's Ollama answers: `OLLAMA_HOST` when set (the server reads it too),
/// [`DEFAULT_URL`] otherwise. Use it rather than `DEFAULT_URL`.
pub fn default_url() -> String {
    match std::env::var("OLLAMA_HOST") {
        Ok(value) if !value.trim().is_empty() => url_from_host(&value),
        _ => DEFAULT_URL.to_owned(),
    }
}

/// The URL a client uses for an `OLLAMA_HOST` value, by Ollama's own rules: without a
/// scheme, http on port 11434; `http://host` alone means port 80, `https://host` 443.
/// "Any address" hosts (`0.0.0.0`, `::`, empty) mean this machine.
pub fn url_from_host(value: &str) -> String {
    let value = value.trim();
    let (scheme, rest, default_port) = match value.split_once("://") {
        None => ("http", value, 11434),
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("https") => ("https", rest, 443),
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("http") => ("http", rest, 80),
        Some((_, rest)) => ("http", rest, 11434),
    };
    let host_port = rest.split('/').next().unwrap_or_default();
    let (host, port) = split_host_port(host_port);
    let port = port.and_then(|p| p.parse::<u16>().ok()).unwrap_or(default_port);
    let host = match host.trim_matches(['[', ']']) {
        "" | "0.0.0.0" | "::" => "127.0.0.1".to_owned(),
        ipv6 if ipv6.contains(':') => format!("[{ipv6}]"),
        name => name.to_owned(),
    };
    format!("{scheme}://{host}:{port}")
}

/// "host:port", "[::1]:port", "host", "::1" → (host, port).
fn split_host_port(text: &str) -> (&str, Option<&str>) {
    if let Some(rest) = text.strip_prefix('[')
        && let Some((host, after)) = rest.split_once(']')
    {
        return (host, after.strip_prefix(':'));
    }
    match text.split_once(':') {
        Some((host, port)) if !port.contains(':') => (host, Some(port)),
        _ => (text, None),
    }
}

/// The URL points at this machine, so a process scan tells whether a server can answer.
pub(crate) fn is_local(url: &str) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let (host, _) = split_host_port(rest.split('/').next().unwrap_or_default());
    matches!(host.to_ascii_lowercase().as_str(), "127.0.0.1" | "localhost" | "::1" | "0.0.0.0" | "")
}

/// The port of a URL, for the status line.
pub(crate) fn port(url: &str) -> Option<u16> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    split_host_port(rest.split('/').next().unwrap_or_default()).1?.parse().ok()
}

/// What an Ollama process is, from its name and command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    /// The tray / desktop app. It restarts a server it owns, so it stops first.
    App,
    /// `ollama serve`.
    Server,
    /// A model runner the server spawned (`ollama runner …`, or `ollama_llama_server` before).
    Runner,
    /// An `ollama` whose command line cannot be read (another user's, an elevated one):
    /// maybe a server. Looked at, never killed.
    Unknown,
    /// A command-line session (`ollama run`, `ollama pull`…): never touched.
    Client,
}

impl Role {
    /// Part of a running server: worth probing for.
    pub fn serves(self) -> bool {
        !matches!(self, Role::Client)
    }

    /// Order in which `stop` kills, `None` for what it leaves alone.
    pub fn stop_rank(self) -> Option<u8> {
        match self {
            Role::App => Some(0),
            Role::Server => Some(1),
            Role::Runner => Some(2),
            Role::Unknown | Role::Client => None,
        }
    }
}

/// Runner program names; Linux cuts `ollama_llama_server` to 15 characters.
const RUNNERS: [&str; 3] = ["ollama_llama_server", "ollama_llama_se", "ollama_runner"];

/// Program names worth a closer look (see `process::find`).
pub(crate) fn is_program(program: &str) -> bool {
    matches!(program, "ollama" | "ollama app") || RUNNERS.contains(&program)
}

/// The role of an Ollama process, `None` for any other process.
pub(crate) fn role(process: &Proc) -> Option<Role> {
    let programs = process.programs();
    let in_macos_bundle =
        process.launched_from().is_some_and(|path| path.contains("ollama.app/contents/macos/"));
    if programs.iter().any(|p| p == "ollama app")
        || in_macos_bundle
        || (process.name == "Ollama" && process.subcommand().is_none())
    {
        return Some(Role::App);
    }
    if programs.iter().any(|p| RUNNERS.contains(&p.as_str())) {
        return Some(Role::Runner);
    }
    if !programs.iter().any(|p| p == "ollama") {
        return None;
    }
    if process.cmd.is_empty() {
        return Some(Role::Unknown);
    }
    Some(match process.subcommand().as_deref() {
        Some("serve") => Role::Server,
        Some("runner") => Role::Runner,
        _ => Role::Client,
    })
}

/// The processes `stop` ends, in order: app, server, runners. CLI sessions stay.
pub(crate) fn to_stop(processes: &[Proc]) -> Vec<Proc> {
    let mut ranked: Vec<(u8, &Proc)> =
        processes.iter().filter_map(|p| Some((role(p)?.stop_rank()?, p))).collect();
    ranked.sort_by_key(|(rank, _)| *rank);
    ranked.into_iter().map(|(_, p)| p.clone()).collect()
}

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
    let of_name = of(name);
    progress(Progress::step(tr!(
        "Preparing to download {name}…",
        "Préparation du téléchargement {of_name}…",
        "Preparando la descarga de {name}…",
    )));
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
    Err(Error::Server(tr!(
        "the download of {name} stopped before it finished",
        "le téléchargement {of_name} s'est arrêté avant la fin",
        "la descarga de {name} se detuvo antes de terminar",
    )))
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
        let of_name = of(name);
        let downloading = tr!("Downloading {name}…", "Téléchargement {of_name}…", "Descargando {name}…");
        Self { downloading, layers: Vec::new() }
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
            return Err(Error::Server(tr!("Ollama: {error}", "Ollama : {error}", "Ollama: {error}")));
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
            "pulling manifest" => {
                pick("Fetching the manifest…", "Récupération du manifeste…", "Obteniendo el manifiesto…").to_owned()
            }
            "verifying sha256 digest" => {
                pick("Verifying integrity…", "Vérification de l'intégrité…", "Verificando la integridad…").to_owned()
            }
            "writing manifest" => pick("Saving the model…", "Enregistrement du modèle…", "Guardando el modelo…").to_owned(),
            s if s.starts_with("removing") => pick("Cleaning up…", "Nettoyage…", "Limpiando…").to_owned(),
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

    use lampix_i18n::{Lang, with_lang};

    use super::*;

    fn roles(samples: &[(&str, &str)]) -> Vec<Option<Role>> {
        samples.iter().map(|(name, line)| role(&Proc::sample(name, line))).collect()
    }

    #[test]
    fn tells_the_server_from_cli_sessions_on_windows() {
        use Role::*;
        let found = roles(&[
            ("ollama app.exe", r#""C:\Users\x\AppData\Local\Programs\Ollama\ollama app.exe""#),
            ("ollama.exe", r#""C:\Users\x\AppData\Local\Programs\Ollama\ollama.exe" serve"#),
            ("ollama.exe", r"C:\Users\x\AppData\Local\Programs\Ollama\ollama.exe runner --model C:\m --port 53000"),
            ("ollama_llama_server.exe", r"C:\o\lib\ollama\runners\cuda_v12\ollama_llama_server.exe --model x"),
            ("ollama.exe", "ollama run qwen3:8b"),
            ("Ollama.exe", r#""C:\Program Files\Ollama\ollama.exe" pull qwen3"#),
            ("OLLAMA.EXE", "OLLAMA.EXE --verbose run x"),
            ("ollama.exe", "ollama"),
            ("ollama.exe", ""),
            ("notepad.exe", "notepad.exe serve"),
        ]);
        let expected =
            [Some(App), Some(Server), Some(Runner), Some(Runner), Some(Client), Some(Client), Some(Client), Some(Client), Some(Unknown), None];
        assert_eq!(found, expected);
    }

    #[test]
    fn tells_the_server_from_cli_sessions_on_unix() {
        use Role::*;
        let found = roles(&[
            ("Ollama", "/Applications/Ollama.app/Contents/MacOS/Ollama"),
            ("ollama", "/Applications/Ollama.app/Contents/Resources/ollama serve"),
            ("ollama", "/usr/local/bin/ollama serve"),
            ("ollama", "/usr/local/bin/ollama runner --ollama-engine --port 41000"),
            ("ollama_llama_se", "/usr/lib/ollama/runners/cpu_avx2/ollama_llama_server --model /x"),
            ("ollama", "ollama run llama3"),
            ("ollama", "/opt/homebrew/bin/ollama list"),
            ("Ollama", ""),
            ("ollama", ""),
            ("bash", "bash -c ollama serve"),
        ]);
        let expected =
            [Some(App), Some(Server), Some(Server), Some(Runner), Some(Runner), Some(Client), Some(Client), Some(App), Some(Unknown), None];
        assert_eq!(found, expected);
    }

    #[test]
    fn stops_app_then_server_then_runners_and_spares_the_rest() {
        let processes = [
            Proc::sample("ollama.exe", "ollama.exe runner --model x"),
            Proc::sample("ollama.exe", "ollama.exe run qwen3"),
            Proc::sample("ollama.exe", "ollama.exe serve"),
            Proc::sample("ollama.exe", ""),
            Proc::sample("ollama app.exe", r#""C:\o\ollama app.exe""#),
        ];
        let stopped: Vec<Option<Role>> = to_stop(&processes).iter().map(role).collect();
        assert_eq!(stopped, [Some(Role::App), Some(Role::Server), Some(Role::Runner)]);
        assert!(Role::Unknown.serves() && !Role::Client.serves());
    }

    #[test]
    fn reads_ollama_host_like_ollama_does() {
        let cases = [
            ("0.0.0.0", "http://127.0.0.1:11434"),
            ("0.0.0.0:8080", "http://127.0.0.1:8080"),
            (":11500", "http://127.0.0.1:11500"),
            ("127.0.0.1:11434", "http://127.0.0.1:11434"),
            ("localhost", "http://localhost:11434"),
            ("gpu-box.lan:9000", "http://gpu-box.lan:9000"),
            ("http://gpu-box.lan", "http://gpu-box.lan:80"),
            ("https://ollama.example.com", "https://ollama.example.com:443"),
            ("HTTP://10.0.0.2:11434/", "http://10.0.0.2:11434"),
            ("[::1]:11434", "http://[::1]:11434"),
            ("::", "http://127.0.0.1:11434"),
            ("[::]:9999", "http://127.0.0.1:9999"),
            ("fe80::1", "http://[fe80::1]:11434"),
            ("host:notaport", "http://host:11434"),
            ("  0.0.0.0  ", "http://127.0.0.1:11434"),
        ];
        for (value, url) in cases {
            assert_eq!(url_from_host(value), url, "OLLAMA_HOST={value}");
        }
    }

    #[test]
    fn knows_local_urls_and_ports() {
        assert!(is_local(DEFAULT_URL));
        assert!(is_local("http://localhost:11434/v1"));
        assert!(is_local("http://[::1]:11434"));
        assert!(!is_local("http://gpu-box.lan:11434"));
        assert_eq!(port(DEFAULT_URL), Some(11434));
        assert_eq!(port("https://ollama.example.com:443"), Some(443));
        assert_eq!(port("http://[::1]:8080"), Some(8080));
    }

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
                ("Fetching the manifest…".into(), 0, None),
                ("Downloading qwen3:8b…".into(), 250, Some(1000)),
                ("Downloading qwen3:8b…".into(), 1000, Some(1000)),
                ("Downloading qwen3:8b…".into(), 1000, Some(1024)),
                ("Verifying integrity…".into(), 0, None),
                ("Saving the model…".into(), 0, None),
            ]
        );
    }

    #[test]
    fn pull_steps_are_translated() {
        let lines = [r#"{"status":"pulling manifest"}"#, r#"{"status":"pulling aaa","digest":"sha256:aaa","total":8}"#];
        let messages = |lang| {
            let (_, seen) = with_lang(lang, || feed_all(&lines));
            seen.into_iter().map(|p| p.message).collect::<Vec<_>>()
        };
        assert_eq!(messages(Lang::Fr), ["Récupération du manifeste…", "Téléchargement de qwen3:8b…"]);
        assert_eq!(messages(Lang::Es), ["Obteniendo el manifiesto…", "Descargando qwen3:8b…"]);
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
