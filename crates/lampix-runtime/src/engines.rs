//! [`Engines`]: status, install, update, uninstall, start and stop of Ollama, LM Studio and vLLM.

use std::{
    collections::HashMap,
    fmt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError},
    time::{Duration, Instant},
};

use lampix_core::{Cancel, Progress, RuntimeId, RuntimeStatus};

use crate::{
    Error, ProgressFn, Result,
    command::{self, blocking},
    lmstudio,
    ollama::{self, Role},
    package::{self, Entry, Manager, Spec, Verb, of},
    process::{self, Proc},
    version, vllm,
};

/// How long a package-manager answer stays fresh. `winget list` takes about a second.
const PACKAGE_TTL: Duration = Duration::from_secs(5 * 60);
/// Past this, the status goes out without the package manager's answer (it lands in the
/// cache for the next call).
const LOOKUP_TIMEOUT: Duration = Duration::from_millis(2500);
const PYPI_TTL: Duration = Duration::from_secs(3600);
const PROBE_TIMEOUT: Duration = Duration::from_millis(1200);
const POLL: Duration = Duration::from_millis(300);

const NOT_HANDLED: &str = "llama.cpp est le moteur intégré : il est géré à part.";

/// The external runtimes of this machine. Cheap to clone; clones share their caches.
#[derive(Clone)]
pub struct Engines {
    inner: Arc<Inner>,
}

struct Inner {
    client: reqwest::Client,
    data_dir: PathBuf,
    manager: OnceLock<Option<Manager>>,
    packages: Mutex<HashMap<RuntimeId, (Instant, Option<Entry>)>>,
    pypi: Mutex<Option<(Instant, Option<String>)>>,
}

impl fmt::Debug for Engines {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Engines").field("data_dir", &self.inner.data_dir).finish_non_exhaustive()
    }
}

/// What the package manager said about a runtime.
enum Lookup {
    /// No package manager LampixIA can drive here.
    NoManager,
    /// The manager did not answer in time.
    Unknown,
    /// `None`: not installed through it.
    Found(Option<Entry>),
}

impl Lookup {
    fn entry(&self) -> Option<&Entry> {
        match self {
            Self::Found(Some(entry)) => Some(entry),
            _ => None,
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Engines {
    /// The runtimes handled here, in the order the app shows them.
    pub const IDS: [RuntimeId; 3] = [RuntimeId::Ollama, RuntimeId::LmStudio, RuntimeId::Vllm];

    /// `data_dir` is LampixIA's data folder (managed installs and logs go under it).
    pub fn new(client: reqwest::Client, data_dir: PathBuf) -> Self {
        Self {
            inner: Arc::new(Inner {
                client,
                data_dir,
                manager: OnceLock::new(),
                packages: Mutex::new(HashMap::new()),
                pypi: Mutex::new(None),
            }),
        }
    }

    pub async fn status(&self, id: RuntimeId) -> RuntimeStatus {
        match id {
            RuntimeId::Ollama => self.ollama_status().await,
            RuntimeId::LmStudio => self.lmstudio_status().await,
            RuntimeId::Vllm => self.vllm_status().await,
            RuntimeId::LlamaCpp => {
                let mut status = base(id);
                status.supported = false;
                status.unsupported_reason = Some(NOT_HANDLED.into());
                status
            }
        }
    }

    /// Every runtime of [`Self::IDS`], probed concurrently.
    pub async fn status_all(&self) -> Vec<RuntimeStatus> {
        let (ollama, lmstudio, vllm) = tokio::join!(
            self.status(RuntimeId::Ollama),
            self.status(RuntimeId::LmStudio),
            self.status(RuntimeId::Vllm),
        );
        vec![ollama, lmstudio, vllm]
    }

    pub async fn install(&self, id: RuntimeId, progress: ProgressFn<'_>, cancel: &Cancel) -> Result<()> {
        let result = match id {
            RuntimeId::Vllm => vllm::install(&self.inner.data_dir, progress, cancel).await,
            _ => {
                let (spec, manager) = self.managed(id)?;
                manager.apply(spec, Verb::Install, name(id), progress, cancel).await
            }
        };
        self.forget(id);
        result
    }

    /// Stops the runtime, then removes it. Downloaded models stay (Ollama keeps them in `~/.ollama`).
    pub async fn uninstall(&self, id: RuntimeId, progress: ProgressFn<'_>, cancel: &Cancel) -> Result<()> {
        let result = self.uninstall_inner(id, progress, cancel).await;
        if result.is_ok() {
            finish_removal(id, progress).await;
        }
        self.forget(id);
        result
    }

    /// Stops the runtime, updates it, and starts it again if it was running.
    pub async fn update(&self, id: RuntimeId, progress: ProgressFn<'_>, cancel: &Cancel) -> Result<()> {
        let result = match id {
            RuntimeId::Vllm => vllm::install(&self.inner.data_dir, progress, cancel).await,
            _ => {
                let (spec, manager) = self.managed(id)?;
                let was_running = self.is_up(id).await;
                progress(Progress::step(format!("Arrêt {}…", of(name(id)))));
                self.halt(id).await;
                let result = manager.apply(spec, Verb::Upgrade, name(id), progress, cancel).await;
                if was_running && !self.is_up(id).await {
                    progress(Progress::step(format!("Redémarrage {}…", of(name(id)))));
                    let _ = self.start(id).await;
                } else if !was_running {
                    // Some installers (Ollama's) launch the app when they finish:
                    // leave the runtime stopped, as it was before the update.
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    self.halt(id).await;
                }
                result
            }
        };
        self.forget(id);
        result
    }

    /// Starts the runtime's server. Does nothing if it already answers.
    pub async fn start(&self, id: RuntimeId) -> Result<()> {
        match id {
            RuntimeId::Ollama => self.start_ollama().await,
            RuntimeId::LmStudio => self.start_lmstudio().await,
            RuntimeId::Vllm => Err(Error::Unsupported(
                "Le lancement de vLLM depuis l'app arrive bientôt : il faudra choisir un modèle.".into(),
            )),
            RuntimeId::LlamaCpp => Err(Error::Unsupported(NOT_HANDLED.into())),
        }
    }

    /// Stops the runtime's server. Does nothing if it is not running.
    pub async fn stop(&self, id: RuntimeId) -> Result<()> {
        match id {
            RuntimeId::Ollama => {
                let url = ollama::default_url();
                if !ollama::is_local(&url) {
                    return Err(remote_ollama(&url, "arrêtez-le"));
                }
                kill_ollama().await;
                if self.wait_down(id, Duration::from_secs(10)).await {
                    Ok(())
                } else {
                    Err(Error::Other(
                        "Ollama répond toujours : il tourne peut-être comme service système ou avec les droits \
                         administrateur (sous Linux : sudo systemctl stop ollama)."
                            .into(),
                    ))
                }
            }
            RuntimeId::LmStudio => {
                if !self.is_up(id).await {
                    return Ok(());
                }
                let lms = lmstudio::lms_path().ok_or_else(lms_missing)?;
                let mut cmd = command::command(&lms);
                cmd.args(["server", "stop"]);
                let output = command::run(cmd, "lms server stop", None, Some(Duration::from_secs(60)), &mut |_| {}).await?;
                if !output.success {
                    return Err(Error::Command { program: "lms server stop".into(), message: output.tail(3) });
                }
                if self.wait_down(id, Duration::from_secs(10)).await {
                    Ok(())
                } else {
                    Err(Error::Other("LM Studio répond toujours sur le port 1234.".into()))
                }
            }
            RuntimeId::Vllm => Err(Error::Unsupported("Arrêtez vLLM là où vous l'avez lancé.".into())),
            RuntimeId::LlamaCpp => Err(Error::Unsupported(NOT_HANDLED.into())),
        }
    }

    // --- Status -------------------------------------------------------------------------

    async fn ollama_status(&self) -> RuntimeStatus {
        let id = RuntimeId::Ollama;
        let mut status = base(id);
        let exe = ollama::exe_path();
        let url = ollama::default_url();
        let local = ollama::is_local(&url);
        // The probe only runs when something may answer: a refused connection to localhost
        // takes about 2 s on Windows.
        let probe = async {
            let presence = presence(id).await;
            let server = if !local || presence.may_answer() {
                ollama::server_version(&self.inner.client, &url).await
            } else {
                None
            };
            (presence, server)
        };
        let (lookup, (presence, server)) = tokio::join!(self.package(id), probe);
        let running = server.is_some() || presence.processes.iter().any(|p| ollama::role(p) == Some(Role::Server));
        let entry = lookup.entry().cloned();
        let mut version = server.or_else(|| entry.as_ref().map(|e| e.version.clone()));
        if version.is_none()
            && let Some(exe) = &exe
        {
            version = cli_version(exe).await;
        }
        status.installed = exe.is_some() || entry.is_some();
        status.version = version;
        status.update_available = entry.as_ref().and_then(|e| e.available.clone());
        status.running = running;
        status.can_install = !matches!(lookup, Lookup::NoManager);
        status.install_hint = (!status.can_install).then(|| install_hint(id));
        status.can_start = exe.is_some() && local;
        let place = if local { ollama::port(&url).map(|port| format!("port {port}")) } else { Some(url.clone()) };
        status.detail = detail(self.source(&lookup), if running || !local { place } else { None });
        status
    }

    async fn lmstudio_status(&self) -> RuntimeStatus {
        let id = RuntimeId::LmStudio;
        let mut status = base(id);
        let (app, lms) = (lmstudio::app_path(), lmstudio::lms_path());
        let (lookup, running) = tokio::join!(self.package(id), self.is_up(id));
        let entry = lookup.entry().cloned();
        status.installed = app.is_some() || lms.is_some() || entry.is_some();
        status.version = entry.as_ref().map(|e| e.version.clone());
        status.update_available = entry.and_then(|e| e.available);
        status.running = running;
        status.can_install = !matches!(lookup, Lookup::NoManager);
        status.install_hint = (!status.can_install).then(|| install_hint(id));
        status.can_start = lms.is_some();
        status.detail = if status.installed && lms.is_none() {
            Some("Ouvrez LM Studio une fois pour activer la commande « lms ».".into())
        } else {
            detail(self.source(&lookup), running.then(|| "port 1234".to_owned()))
        };
        status
    }

    async fn vllm_status(&self) -> RuntimeStatus {
        let id = RuntimeId::Vllm;
        let mut status = base(id);
        if let Some(reason) = vllm::unsupported_reason(std::env::consts::OS) {
            status.supported = false;
            status.unsupported_reason = Some(reason);
            status.running = self.is_up(id).await;
            if status.running {
                status.detail = Some("Un serveur vLLM répond sur le port 8000 (WSL2 ?).".into());
            }
            return status;
        }
        let version = vllm::installed_version(&vllm::venv(&self.inner.data_dir));
        let installed = version.is_some();
        let (running, latest) = tokio::join!(self.is_up(id), async {
            if installed { self.pypi_latest().await } else { None }
        });
        status.managed = true;
        status.installed = installed;
        status.update_available = latest.filter(|l| version.as_deref().is_some_and(|v| version::newer(l, v)));
        status.version = version;
        status.running = running;
        status.can_install = installed || vllm::system_python().is_some();
        status.install_hint = (!status.can_install).then(|| install_hint(id));
        status.detail = Some("Lancement depuis l'app : bientôt (il faudra choisir un modèle).".into());
        status
    }

    // --- Package manager ----------------------------------------------------------------

    fn manager(&self) -> Option<&Manager> {
        self.inner.manager.get_or_init(Manager::detect).as_ref()
    }

    fn managed(&self, id: RuntimeId) -> Result<(Spec, Manager)> {
        let spec = package::spec(id).ok_or_else(|| Error::Unsupported(NOT_HANDLED.into()))?;
        let manager = self.manager().cloned().ok_or_else(|| Error::Unsupported(install_hint(id)))?;
        Ok((spec, manager))
    }

    /// Asks the package manager, through a cache: `winget list` costs about a second.
    async fn package(&self, id: RuntimeId) -> Lookup {
        let (Some(spec), Some(manager)) = (package::spec(id), self.manager().cloned()) else {
            return Lookup::NoManager;
        };
        let cached = lock(&self.inner.packages).get(&id).cloned();
        if let Some((at, entry)) = &cached
            && at.elapsed() < PACKAGE_TTL
        {
            return Lookup::Found(entry.clone());
        }
        let inner = Arc::clone(&self.inner);
        let lookup = blocking(move || {
            let found = manager.lookup_blocking(spec);
            if let Some(entry) = &found {
                lock(&inner.packages).insert(id, (Instant::now(), entry.clone()));
            }
            found
        });
        match tokio::time::timeout(LOOKUP_TIMEOUT, lookup).await {
            Ok(Some(Some(entry))) => Lookup::Found(entry),
            _ => cached.map_or(Lookup::Unknown, |(_, entry)| Lookup::Found(entry)),
        }
    }

    fn forget(&self, id: RuntimeId) {
        lock(&self.inner.packages).remove(&id);
    }

    /// "via winget" when the package manager knows the install.
    fn source(&self, lookup: &Lookup) -> Option<String> {
        let manager = self.manager()?;
        lookup.entry().map(|_| format!("via {}", manager.label()))
    }

    async fn pypi_latest(&self) -> Option<String> {
        if let Some((at, latest)) = lock(&self.inner.pypi).clone()
            && at.elapsed() < PYPI_TTL
        {
            return latest;
        }
        let latest = vllm::latest_on_pypi(&self.inner.client).await;
        *lock(&self.inner.pypi) = Some((Instant::now(), latest.clone()));
        latest
    }

    // --- Lifecycle ----------------------------------------------------------------------

    async fn uninstall_inner(&self, id: RuntimeId, progress: ProgressFn<'_>, cancel: &Cancel) -> Result<()> {
        let spec = match id {
            RuntimeId::Vllm => return vllm::uninstall(&self.inner.data_dir, progress).await,
            RuntimeId::LlamaCpp => return Err(Error::Unsupported(NOT_HANDLED.into())),
            _ => package::spec(id).expect("Ollama and LM Studio have a package spec"),
        };
        progress(Progress::step(format!("Arrêt {}…", of(name(id)))));
        self.halt(id).await;
        match self.manager().cloned() {
            Some(Manager::Brew(_)) if self.package(id).await.entry().is_none() => {
                Err(Error::Unsupported(manual_uninstall_hint(id)))
            }
            Some(manager) => manager.apply(spec, Verb::Uninstall, name(id), progress, cancel).await,
            None if id == RuntimeId::Ollama && cfg!(windows) => match ollama::windows_uninstaller() {
                Some(uninstaller) => run_uninstaller(&uninstaller, progress, cancel).await,
                None => Err(Error::Unsupported(manual_uninstall_hint(id))),
            },
            None => Err(Error::Unsupported(manual_uninstall_hint(id))),
        }
    }

    async fn start_ollama(&self) -> Result<()> {
        let client = &self.inner.client;
        let url = ollama::default_url();
        if !ollama::is_local(&url) {
            return Err(remote_ollama(&url, "démarrez-le"));
        }
        if self.is_up(RuntimeId::Ollama).await {
            return Ok(());
        }
        let exe = ollama::exe_path().ok_or_else(|| Error::Unsupported("Ollama n'est pas installé.".into()))?;
        let log = self.inner.data_dir.join("logs").join("ollama.log");
        let failed = |message: String| Error::Command { program: "ollama serve".into(), message };
        let mut child = ollama::spawn_serve(&exe, &log).map_err(|e| failed(e.to_string()))?;
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if ollama::server_version(client, &url).await.is_some() {
                return Ok(());
            }
            if let Ok(Some(exit)) = child.try_wait() {
                return Err(failed(format!("arrêté aussitôt ({exit}) : {}", ollama::log_tail(&log, 3))));
            }
            if Instant::now() >= deadline {
                return Err(failed("Ollama ne répond pas après 20 s".into()));
            }
            tokio::time::sleep(POLL).await;
        }
    }

    async fn start_lmstudio(&self) -> Result<()> {
        let id = RuntimeId::LmStudio;
        if self.is_up(id).await {
            return Ok(());
        }
        let lms = lmstudio::lms_path().ok_or_else(lms_missing)?;
        let mut cmd = command::command(&lms);
        cmd.args(["server", "start"]);
        let output = command::run(cmd, "lms server start", None, Some(Duration::from_secs(120)), &mut |_| {}).await?;
        if !output.success {
            return Err(Error::Command { program: "lms server start".into(), message: output.tail(3) });
        }
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if self.is_up(id).await {
                return Ok(());
            }
            tokio::time::sleep(POLL).await;
        }
        Err(Error::Other("LM Studio ne répond pas sur le port 1234.".into()))
    }

    /// Best-effort stop before an uninstall or update, which fail on files in use.
    async fn halt(&self, id: RuntimeId) {
        match id {
            RuntimeId::Ollama => {
                if !ollama::is_local(&ollama::default_url()) {
                    return;
                }
                kill_ollama().await;
                self.wait_down(id, Duration::from_secs(5)).await;
            }
            RuntimeId::LmStudio => {
                if let Some(lms) = lmstudio::lms_path()
                    && self.is_up(id).await
                {
                    let mut cmd = command::command(&lms);
                    cmd.args(["server", "stop"]);
                    let _ = command::quick(cmd, "lms server stop", Duration::from_secs(30)).await;
                }
                let _ = blocking(|| process::kill(&lmstudio::app_processes(&process::find(lmstudio::is_program)))).await;
            }
            RuntimeId::Vllm | RuntimeId::LlamaCpp => return,
        }
        // Let the killed processes release their files.
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    /// The runtime's server answers. Without any of its processes (nor a VM or container that
    /// could serve it) there is nothing to ask, and the answer comes at once.
    async fn is_up(&self, id: RuntimeId) -> bool {
        let client = &self.inner.client;
        let url = match id {
            RuntimeId::Ollama => ollama::default_url(),
            RuntimeId::LmStudio => lmstudio::URL.to_owned(),
            RuntimeId::Vllm => vllm::URL.to_owned(),
            RuntimeId::LlamaCpp => return false,
        };
        if ollama::is_local(&url) && !presence(id).await.may_answer() {
            return false;
        }
        match id {
            RuntimeId::Ollama => ollama::server_version(client, &url).await.is_some(),
            _ => responds(client, &format!("{url}/v1/models")).await,
        }
    }

    /// Waits until the server stops answering. `true` once it is down.
    async fn wait_down(&self, id: RuntimeId, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if !self.is_up(id).await {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(POLL).await;
        }
    }
}

async fn responds(client: &reqwest::Client, url: &str) -> bool {
    client.get(url).timeout(PROBE_TIMEOUT).send().await.is_ok_and(|r| r.status().is_success())
}

/// What a process scan says about a runtime.
#[derive(Debug, Default)]
struct Presence {
    /// The runtime's own processes.
    processes: Vec<Proc>,
    /// Some of them serve, or may (a command line we could not read).
    serving: bool,
    /// A VM or container that forwards ports to localhost runs (WSL2, Docker Desktop…).
    forwarded: bool,
}

impl Presence {
    /// Something here may answer an HTTP probe.
    fn may_answer(&self) -> bool {
        self.serving || self.forwarded
    }
}

/// Program names worth reading the command line of, for `id`.
fn wanted(id: RuntimeId, program: &str) -> bool {
    match id {
        RuntimeId::Ollama => ollama::is_program(program),
        RuntimeId::LmStudio => lmstudio::is_program(program),
        RuntimeId::Vllm => vllm::is_candidate(program),
        RuntimeId::LlamaCpp => false,
    }
}

/// Sorts a scan's processes: `id`'s own, and whether a forwarder runs.
fn classify(id: RuntimeId, found: Vec<Proc>) -> Presence {
    let forwarded = found.iter().any(|p| p.programs().iter().any(|name| process::is_forwarder(name)));
    let processes: Vec<Proc> = found
        .into_iter()
        .filter(|p| match id {
            RuntimeId::Ollama => ollama::role(p).is_some(),
            RuntimeId::LmStudio => p.programs().iter().any(|name| lmstudio::is_program(name)),
            RuntimeId::Vllm => vllm::is_server(p),
            RuntimeId::LlamaCpp => false,
        })
        .collect();
    let serving = processes.iter().any(|p| match id {
        RuntimeId::Ollama => ollama::role(p).is_some_and(Role::serves),
        _ => true,
    });
    Presence { processes, serving, forwarded }
}

/// One scan of the running processes (~20 ms). If it cannot run, assume something may answer.
async fn presence(id: RuntimeId) -> Presence {
    let scan = blocking(move || classify(id, process::find(|p| wanted(id, p) || process::is_forwarder(p))));
    scan.await.unwrap_or(Presence { serving: true, ..Presence::default() })
}

/// Ends Ollama's app, server and model runners. `ollama run` and other CLI sessions stay.
async fn kill_ollama() -> usize {
    blocking(|| process::kill(&ollama::to_stop(&process::find(ollama::is_program)))).await.unwrap_or(0)
}

fn remote_ollama(url: &str, action: &str) -> Error {
    Error::Unsupported(format!(
        "Ollama est configuré sur une autre machine ({url}, variable OLLAMA_HOST) : {action} là-bas."
    ))
}

async fn cli_version(exe: &Path) -> Option<String> {
    let mut cmd = command::command(exe);
    cmd.arg("--version");
    let output = command::quick(cmd, "ollama --version", Duration::from_secs(3)).await?;
    ollama::parse_cli_version(&output.lines.join("\n"))
}

/// Inno Setup's uninstaller of the official Ollama installer.
async fn run_uninstaller(uninstaller: &Path, progress: ProgressFn<'_>, cancel: &Cancel) -> Result<()> {
    progress(Progress::step("Désinstallation d'Ollama…"));
    let mut cmd = command::command(uninstaller);
    cmd.args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]);
    let output = command::run(cmd, "unins000.exe", Some(cancel), Some(Duration::from_secs(600)), &mut |_| {}).await?;
    if output.success {
        Ok(())
    } else {
        Err(Error::Command { program: "unins000.exe".into(), message: output.tail(3) })
    }
}

fn detail(source: Option<String>, place: Option<String>) -> Option<String> {
    let parts: Vec<String> = source.into_iter().chain(place).collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

fn lms_missing() -> Error {
    Error::Unsupported("La commande « lms » est introuvable : ouvrez LM Studio une fois pour l'activer.".into())
}

fn name(id: RuntimeId) -> &'static str {
    match id {
        RuntimeId::LlamaCpp => "llama.cpp",
        RuntimeId::Ollama => "Ollama",
        RuntimeId::LmStudio => "LM Studio",
        RuntimeId::Vllm => "vLLM",
    }
}

/// A status with the fixed facts filled in and everything else off.
fn base(id: RuntimeId) -> RuntimeStatus {
    let (summary, website) = match id {
        RuntimeId::LlamaCpp => ("Moteur intégré à LampixIA.", "https://github.com/ggml-org/llama.cpp"),
        RuntimeId::Ollama => (
            "Serveur de modèles simple et populaire, avec sa propre bibliothèque de modèles.",
            "https://ollama.com",
        ),
        RuntimeId::LmStudio => (
            "Application de bureau pour découvrir et faire tourner des modèles, avec un serveur compatible OpenAI.",
            "https://lmstudio.ai",
        ),
        RuntimeId::Vllm => (
            "Serveur haute performance pour GPU NVIDIA récents, pensé pour Linux et les gros volumes.",
            "https://docs.vllm.ai",
        ),
    };
    RuntimeStatus {
        id,
        name: name(id).into(),
        summary: summary.into(),
        website: website.into(),
        supported: true,
        unsupported_reason: None,
        installed: false,
        version: None,
        update_available: None,
        running: false,
        managed: false,
        can_install: false,
        install_hint: None,
        can_start: false,
        detail: None,
    }
}

fn install_hint(id: RuntimeId) -> String {
    let os = std::env::consts::OS;
    let hint = match (id, os) {
        (RuntimeId::Ollama, "windows") => {
            "winget est introuvable : installez « App Installer » depuis le Microsoft Store, \
             ou téléchargez Ollama sur https://ollama.com/download."
        }
        (RuntimeId::Ollama, "macos") => {
            "Installez Homebrew (https://brew.sh) pour installer Ollama d'ici, \
             ou téléchargez-le sur https://ollama.com/download."
        }
        (RuntimeId::Ollama, _) => "Dans un terminal : curl -fsSL https://ollama.com/install.sh | sh",
        (RuntimeId::LmStudio, "windows") => {
            "winget est introuvable : installez « App Installer » depuis le Microsoft Store, \
             ou téléchargez LM Studio sur https://lmstudio.ai/download."
        }
        (RuntimeId::LmStudio, "macos") => {
            "Installez Homebrew (https://brew.sh) pour installer LM Studio d'ici, \
             ou téléchargez-le sur https://lmstudio.ai/download."
        }
        (RuntimeId::LmStudio, _) => {
            "Téléchargez LM Studio (AppImage) sur https://lmstudio.ai/download, puis lancez-le une fois."
        }
        (RuntimeId::Vllm, _) => return vllm::python_hint(),
        (RuntimeId::LlamaCpp, _) => NOT_HANDLED,
    };
    hint.to_owned()
}

fn manual_uninstall_hint(id: RuntimeId) -> String {
    let os = std::env::consts::OS;
    let hint = match (id, os) {
        (RuntimeId::Ollama, "windows") => "winget est introuvable : désinstallez Ollama depuis Paramètres > Applications.",
        (RuntimeId::Ollama, "macos") => {
            "Ollama n'a pas été installé avec Homebrew : quittez-le, puis supprimez l'application du dossier Applications."
        }
        (RuntimeId::Ollama, _) => {
            "Ollama a été installé pour tout le système : désinstallez-le dans un terminal \
             (voir https://github.com/ollama/ollama/blob/main/docs/linux.md)."
        }
        (RuntimeId::LmStudio, "windows") => {
            "winget est introuvable : désinstallez LM Studio depuis Paramètres > Applications."
        }
        (RuntimeId::LmStudio, "macos") => {
            "LM Studio n'a pas été installé avec Homebrew : supprimez l'application du dossier Applications."
        }
        (RuntimeId::LmStudio, _) => "Supprimez l'AppImage de LM Studio et le dossier ~/.lmstudio.",
        (RuntimeId::Vllm | RuntimeId::LlamaCpp, _) => NOT_HANDLED,
    };
    hint.to_owned()
}

/// Some uninstallers (LM Studio's) hand over to a background process and
/// return before the files are gone: wait for the app to disappear, so the
/// status the UI reads next is right. Then remove what the vendor leaves behind.
async fn finish_removal(id: RuntimeId, progress: ProgressFn<'_>) {
    let installed = || match id {
        RuntimeId::Ollama => ollama::exe_path().is_some(),
        RuntimeId::LmStudio => lmstudio::app_path().is_some(),
        _ => false,
    };
    if installed() {
        progress(Progress::step("Finalisation de la désinstallation…".to_owned()));
        let deadline = Instant::now() + Duration::from_secs(90);
        while installed() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }
    // LM Studio keeps a copy of its installer (~600 MB) in this folder.
    if id == RuntimeId::LmStudio
        && cfg!(windows)
        && let Some(local) = crate::paths::local_app_data()
    {
        let updater = local.join("lm-studio-updater");
        if updater.is_dir()
            && let Err(error) = tokio::fs::remove_dir_all(&updater).await
        {
            eprintln!("lampix: could not remove {}: {error}", updater.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_send<T: Send>(_: &T) {}

    #[test]
    fn long_operations_are_send() {
        let engines = Engines::new(reqwest::Client::new(), PathBuf::from("unused"));
        let cancel = Cancel::default();
        let progress = |_: Progress| {};
        let client = reqwest::Client::new();
        // Built, never polled: nothing runs.
        assert_send(&engines.status(RuntimeId::Ollama));
        assert_send(&engines.status_all());
        assert_send(&engines.install(RuntimeId::Ollama, &progress, &cancel));
        assert_send(&engines.uninstall(RuntimeId::LmStudio, &progress, &cancel));
        assert_send(&engines.update(RuntimeId::Vllm, &progress, &cancel));
        assert_send(&engines.start(RuntimeId::Ollama));
        assert_send(&engines.stop(RuntimeId::Ollama));
        assert_send(&ollama::list(&client, ollama::DEFAULT_URL));
        assert_send(&ollama::pull(&client, ollama::DEFAULT_URL, "x", &progress, &cancel));
        assert_send(&ollama::delete(&client, ollama::DEFAULT_URL, "x"));
    }

    #[test]
    fn engines_is_shared_between_threads() {
        fn assert_sync<T: Send + Sync + Clone>() {}
        assert_sync::<Engines>();
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn vllm_is_unsupported_on_windows() {
        let engines = Engines::new(reqwest::Client::new(), std::env::temp_dir());
        let status = engines.status(RuntimeId::Vllm).await;
        assert!(!status.supported);
        assert!(!status.can_install && !status.can_start && !status.installed);
        assert!(status.unsupported_reason.unwrap().contains("WSL2"));
        let error = engines.install(RuntimeId::Vllm, &|_| {}, &Cancel::default()).await.unwrap_err();
        assert!(matches!(error, Error::Unsupported(_)), "{error}");
    }

    #[tokio::test]
    async fn llama_cpp_is_not_handled_here() {
        let engines = Engines::new(reqwest::Client::new(), PathBuf::from("unused"));
        let status = engines.status(RuntimeId::LlamaCpp).await;
        assert!(!status.supported);
        let error = engines.install(RuntimeId::LlamaCpp, &|_| {}, &Cancel::default()).await.unwrap_err();
        assert!(matches!(error, Error::Unsupported(_)));
        assert!(matches!(engines.start(RuntimeId::LlamaCpp).await, Err(Error::Unsupported(_))));
    }

    #[test]
    fn cli_sessions_alone_do_not_make_ollama_answer() {
        let found = vec![
            Proc::sample("ollama.exe", "ollama run qwen3"),
            Proc::sample("notepad.exe", "notepad.exe"),
        ];
        let presence = classify(RuntimeId::Ollama, found);
        assert_eq!(presence.processes.len(), 1);
        assert!(!presence.may_answer());

        let presence = classify(RuntimeId::Ollama, vec![Proc::sample("ollama.exe", "ollama serve")]);
        assert!(presence.serving);
        let presence = classify(RuntimeId::Ollama, vec![Proc::sample("ollama.exe", "")]);
        assert!(presence.may_answer(), "an unreadable command line may be a server");
    }

    #[test]
    fn lm_studio_and_vllm_processes_make_them_worth_a_probe() {
        let lm = classify(RuntimeId::LmStudio, vec![Proc::sample("LM Studio.exe", "LM Studio.exe")]);
        assert!(lm.may_answer());
        let python = classify(RuntimeId::Vllm, vec![Proc::sample("python3", "python3 -m http.server")]);
        assert!(!python.may_answer());
        let vllm = classify(RuntimeId::Vllm, vec![Proc::sample("vllm", "vllm serve Qwen/Qwen3-8B")]);
        assert!(vllm.may_answer());
    }

    #[cfg(windows)]
    #[test]
    fn wsl_and_docker_forward_ports_on_windows() {
        let presence = classify(RuntimeId::Vllm, vec![Proc::sample("wslrelay.exe", r"C:\Program Files\WSL\wslrelay.exe --mode 2")]);
        assert!(presence.forwarded && presence.processes.is_empty());
        assert!(presence.may_answer());
    }

    /// With none of a runtime's processes running, its status comes without waiting for a probe.
    #[tokio::test]
    async fn a_runtime_without_processes_is_not_probed() {
        let engines = Engines::new(reqwest::Client::new(), std::env::temp_dir());
        for id in Engines::IDS {
            if presence(id).await.may_answer() || (id == RuntimeId::Ollama && !ollama::is_local(&ollama::default_url())) {
                continue; // something runs here: a probe is due
            }
            let started = Instant::now();
            assert!(!engines.is_up(id).await, "{id:?}");
            assert!(started.elapsed() < Duration::from_millis(500), "{id:?} took {:?}", started.elapsed());
        }
    }

    #[test]
    fn details_join_their_parts() {
        assert_eq!(detail(Some("via winget".into()), Some("port 11434".into())).as_deref(), Some("via winget · port 11434"));
        assert_eq!(detail(None, None), None);
    }
}
