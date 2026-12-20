//! vLLM: a high-throughput server for recent NVIDIA GPUs, Linux only. LampixIA installs it
//! in its own Python environment (`data_dir/runtimes/vllm/venv`), so nothing system-wide changes.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use lampix_core::{Cancel, Progress};
use lampix_i18n::pick;
use serde::Deserialize;

use crate::{Error, ProgressFn, Result, command, paths, process::Proc};

pub(crate) const URL: &str = "http://127.0.0.1:8000";
const PIP_TIMEOUT: Duration = Duration::from_secs(2 * 3600);
const PYPI_URL: &str = "https://pypi.org/pypi/vllm/json";

/// Why vLLM cannot run here, or `None` on Linux.
pub(crate) fn unsupported_reason(os: &str) -> Option<String> {
    let reason = match os {
        "linux" => return None,
        "windows" => pick(
            "vLLM does not run natively on Windows: it needs Linux (or WSL2) and a recent NVIDIA GPU. \
             Use the built-in runtime (llama.cpp) or Ollama instead.",
            "vLLM ne tourne pas nativement sous Windows : il lui faut Linux (ou WSL2) et un GPU NVIDIA récent. \
             Utilisez plutôt le moteur intégré (llama.cpp) ou Ollama.",
            "vLLM no funciona de forma nativa en Windows: necesita Linux (o WSL2) y una GPU NVIDIA reciente. \
             Usa mejor el motor integrado (llama.cpp) u Ollama.",
        ),
        "macos" => pick(
            "vLLM does not run on macOS unless you build it yourself (experimental support). \
             Use the built-in runtime (llama.cpp, accelerated by Metal) or Ollama instead.",
            "vLLM ne tourne pas sur macOS sans compilation manuelle (prise en charge expérimentale). \
             Utilisez plutôt le moteur intégré (llama.cpp, accéléré par Metal) ou Ollama.",
            "vLLM no funciona en macOS sin compilarlo a mano (compatibilidad experimental). \
             Usa mejor el motor integrado (llama.cpp, acelerado por Metal) u Ollama.",
        ),
        _ => pick(
            "vLLM is only supported on Linux.",
            "vLLM n'est pris en charge que sous Linux.",
            "vLLM solo es compatible con Linux.",
        ),
    };
    Some(reason.to_owned())
}

/// Program names that may be a vLLM server: its `vllm` entry point, or Python running it.
pub(crate) fn is_candidate(program: &str) -> bool {
    program == "vllm" || program.starts_with("python")
}

/// A vLLM server process (`vllm serve …`, `python -m vllm.entrypoints.openai.api_server …`).
pub(crate) fn is_server(process: &Proc) -> bool {
    process.is("vllm") || process.cmd.iter().skip(1).any(|arg| arg.to_ascii_lowercase().contains("vllm"))
}

pub(crate) fn root(data_dir: &Path) -> PathBuf {
    data_dir.join("runtimes").join("vllm")
}

pub(crate) fn venv(data_dir: &Path) -> PathBuf {
    root(data_dir).join("venv")
}

fn venv_python(venv: &Path) -> PathBuf {
    venv.join("bin").join("python")
}

/// A Python 3 able to create the environment.
pub(crate) fn system_python() -> Option<PathBuf> {
    paths::find_in_path("python3")
}

/// The installed version, read from pip's metadata folder (importing vLLM takes seconds).
pub(crate) fn installed_version(venv: &Path) -> Option<String> {
    let lib = std::fs::read_dir(venv.join("lib")).ok()?;
    lib.flatten().find_map(|python| {
        let site = std::fs::read_dir(python.path().join("site-packages")).ok()?;
        site.flatten().find_map(|entry| dist_info_version(&entry.file_name().to_string_lossy()))
    })
}

/// "vllm-0.10.1.dist-info" -> "0.10.1".
fn dist_info_version(name: &str) -> Option<String> {
    let version = name.strip_prefix("vllm-")?.strip_suffix(".dist-info")?;
    crate::version::looks_like_version(version).then(|| version.to_owned())
}

#[derive(Deserialize)]
struct PypiInfo {
    info: PypiVersion,
}

#[derive(Deserialize)]
struct PypiVersion {
    version: String,
}

/// The latest vLLM on PyPI.
pub(crate) async fn latest_on_pypi(client: &reqwest::Client) -> Option<String> {
    let response = client.get(PYPI_URL).timeout(Duration::from_secs(2)).send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    response.json::<PypiInfo>().await.ok().map(|p| p.info.version)
}

/// Creates the environment if needed, then installs or upgrades vLLM with pip.
/// A fresh install that fails or is cancelled leaves nothing behind.
pub(crate) async fn install(data_dir: &Path, progress: ProgressFn<'_>, cancel: &Cancel) -> Result<()> {
    if let Some(reason) = unsupported_reason(std::env::consts::OS) {
        return Err(Error::Unsupported(reason));
    }
    let venv = venv(data_dir);
    let fresh = !paths::is_file(&venv_python(&venv));
    let result = pip_install(&venv, fresh, progress, cancel).await;
    if result.is_err() && fresh {
        let _ = tokio::fs::remove_dir_all(root(data_dir)).await;
    }
    result
}

async fn pip_install(venv: &Path, fresh: bool, progress: ProgressFn<'_>, cancel: &Cancel) -> Result<()> {
    if fresh {
        let python = system_python().ok_or_else(|| Error::Unsupported(python_hint()))?;
        progress(Progress::step(pick(
            "Creating the Python environment…",
            "Création de l'environnement Python…",
            "Creando el entorno de Python…",
        )));
        tokio::fs::create_dir_all(venv).await?;
        let mut cmd = command::command(&python);
        cmd.args(["-m", "venv"]).arg(venv);
        let output = command::run(cmd, "python3 -m venv", Some(cancel), Some(Duration::from_secs(300)), &mut |_| {}).await?;
        if !output.success {
            return Err(Error::Command {
                program: "python3 -m venv".into(),
                message: format!("{} ({})", output.tail(2), python_hint()),
            });
        }
    }
    progress(Progress::step(pick(
        "Installing vLLM with pip (several GB, this can take a while)…",
        "Installation de vLLM avec pip (plusieurs Go, cela peut être long)…",
        "Instalando vLLM con pip (varios GB, puede tardar un buen rato)…",
    )));
    let mut cmd = command::command(venv_python(venv));
    cmd.args(["-m", "pip", "install", "--upgrade", "--progress-bar", "off", "--disable-pip-version-check", "vllm"]);
    let output = command::run(cmd, "pip", Some(cancel), Some(PIP_TIMEOUT), &mut |line| {
        let shown = ["Collecting", "Downloading", "Installing", "Successfully"];
        if shown.iter().any(|s| line.starts_with(s)) {
            progress(Progress::step(line.chars().take(140).collect::<String>()));
        }
    })
    .await?;
    if output.success {
        Ok(())
    } else {
        Err(Error::Command { program: "pip".into(), message: output.tail(3) })
    }
}

pub(crate) fn python_hint() -> String {
    pick(
        "Install Python 3 with its venv module (for example: sudo apt install python3-venv), then try again.",
        "Installez Python 3 avec son module venv (par exemple : sudo apt install python3-venv), puis réessayez.",
        "Instala Python 3 con su módulo venv (por ejemplo: sudo apt install python3-venv) y vuelve a intentarlo.",
    )
    .into()
}

pub(crate) async fn uninstall(data_dir: &Path, progress: ProgressFn<'_>) -> Result<()> {
    progress(Progress::step(pick(
        "Removing the vLLM environment…",
        "Suppression de l'environnement vLLM…",
        "Eliminando el entorno de vLLM…",
    )));
    match tokio::fs::remove_dir_all(root(data_dir)).await {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_vllm_servers() {
        assert!(is_server(&Proc::sample("vllm", "/home/x/.venv/bin/vllm serve Qwen/Qwen3-8B")));
        assert!(is_server(&Proc::sample("python3", "python3 -m vllm.entrypoints.openai.api_server --model x")));
        assert!(!is_server(&Proc::sample("python3", "python3 manage.py runserver")));
        assert!(is_candidate("python3.12") && is_candidate("vllm") && !is_candidate("node"));
    }

    #[test]
    fn only_linux_is_supported() {
        assert!(unsupported_reason("linux").is_none());
        assert!(unsupported_reason("windows").unwrap().contains("WSL2"));
        assert!(unsupported_reason("macos").is_some());
    }

    #[test]
    fn reads_the_version_from_pip_metadata() {
        assert_eq!(dist_info_version("vllm-0.10.1.dist-info").as_deref(), Some("0.10.1"));
        assert_eq!(dist_info_version("vllm_flash_attn-2.6.dist-info"), None);
        assert_eq!(dist_info_version("vllm-0.10.1.data"), None);

        let venv = std::env::temp_dir().join(format!("lampix-vllm-test-{}", std::process::id()));
        let site = venv.join("lib").join("python3.12").join("site-packages");
        std::fs::create_dir_all(site.join("vllm-0.11.0.dist-info")).unwrap();
        std::fs::create_dir_all(site.join("torch-2.8.0.dist-info")).unwrap();
        assert_eq!(installed_version(&venv).as_deref(), Some("0.11.0"));
        std::fs::remove_dir_all(&venv).unwrap();
        assert_eq!(installed_version(&venv), None);
    }
}
