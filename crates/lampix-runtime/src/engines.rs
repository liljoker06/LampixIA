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
    lmstudio, ollama,
    package::{self, Entry, Manager, Spec, Verb, of},
    process, version, vllm,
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
                let _ = blocking(|| process::kill(ollama::PROCESSES)).await;
                if self.wait_down(id, Duration::from_secs(10)).await {
                    Ok(())
                } else {
                    Err(Error::Other(
                        "Ollama répond toujours : il tourne peut-être comme service système \
                         (sous Linux : sudo systemctl stop ollama)."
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
        let (lookup, server) = tokio::join!(
            self.package(id),
            ollama::server_version(&self.inner.client, ollama::DEFAULT_URL)
        );
        let running = server.is_some()
            || (exe.is_some() && blocking(|| process::running(ollama::PROCESSES, Some("serve"))).await == Some(true));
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
        status.can_start = exe.is_some();
        status.detail = detail(self.source(&lookup), running.then_some("port 11434"));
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
            detail(self.source(&lookup), running.then_some("port 1234"))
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
        if ollama::server_version(client, ollama::DEFAULT_URL).await.is_some() {
            return Ok(());
        }
        let exe = ollama::exe_path().ok_or_else(|| Error::Unsupported("Ollama n'est pas installé.".into()))?;
        let log = self.inner.data_dir.join("logs").join("ollama.log");
        let failed = |message: String| Error::Command { program: "ollama serve".into(), message };
        let mut child = ollama::spawn_serve(&exe, &log).map_err(|e| failed(e.to_string()))?;
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if ollama::server_version(client, ollama::DEFAULT_URL).await.is_some() {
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
                let _ = blocking(|| process::kill(ollama::PROCESSES)).await;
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
                let _ = blocking(|| process::kill(lmstudio::PROCESSES)).await;
            }
            RuntimeId::Vllm | RuntimeId::LlamaCpp => return,
        }
        // Let the killed processes release their files.
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    /// The runtime's server answers on its default port.
    async fn is_up(&self, id: RuntimeId) -> bool {
        let client = &self.inner.client;
        match id {
            RuntimeId::Ollama => ollama::server_version(client, ollama::DEFAULT_URL).await.is_some(),
            RuntimeId::LmStudio => responds(client, &format!("{}/v1/models", lmstudio::URL)).await,
            RuntimeId::Vllm => responds(client, &format!("{}/v1/models", vllm::URL)).await,
            RuntimeId::LlamaCpp => false,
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

fn detail(source: Option<String>, port: Option<&str>) -> Option<String> {
    let parts: Vec<String> = source.into_iter().chain(port.map(str::to_owned)).collect();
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
    fn details_join_their_parts() {
        assert_eq!(detail(Some("via winget".into()), Some("port 11434")).as_deref(), Some("via winget · port 11434"));
        assert_eq!(detail(None, None), None);
    }
}
