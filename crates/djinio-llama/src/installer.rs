//! What the built-in engines share: their official builds are downloaded, checked and
//! unpacked in a folder of their own (`data_dir/runtimes/<engine>`). Each build gets its
//! own subfolder (`b13549-vulkan/`); `current.json` names the active one.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use djinio_core::{Cancel, Progress};
use djinio_i18n::tr;
use serde::{Deserialize, Serialize};

use crate::{
    Error, Result, archive, blocking,
    builds::Plan,
    creating,
    download::{self, FileSpec, Meter},
    io_err, writing,
};

const CURRENT: &str = "current.json";
pub(crate) const DOWNLOADS: &str = ".downloads";

/// The active build of an engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledBuild {
    pub tag: String,
    pub variant: String,
    pub backend: String,
    pub dir: PathBuf,
    /// The server's executable: `llama-server`, `sd-server` or `whisper-server`.
    pub server: PathBuf,
}

/// `current.json`, with paths relative to the runtime folder so it survives a move.
#[derive(Serialize, Deserialize)]
struct Current {
    tag: String,
    variant: String,
    backend: String,
    dir: String,
    server: String,
}

#[derive(Clone)]
pub(crate) struct Installer {
    client: reqwest::Client,
    root: PathBuf,
    /// "llama.cpp", as shown and as its folder is called.
    name: &'static str,
    /// The server's file name in the archives, without `.exe`.
    server: &'static str,
    /// One operation at a time: the image engine is installed from two places.
    busy: Arc<tokio::sync::Mutex<()>>,
}

impl Installer {
    pub fn new(client: reqwest::Client, data_dir: &Path, name: &'static str, server: &'static str) -> Self {
        Self { client, root: data_dir.join("runtimes").join(name), name, server, busy: Arc::default() }
    }

    pub fn client(&self) -> &reqwest::Client {
        &self.client
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn installed(&self) -> Option<InstalledBuild> {
        let text = std::fs::read_to_string(self.root.join(CURRENT)).ok()?;
        let current: Current = serde_json::from_str(&text).ok()?;
        let dir = self.root.join(&current.dir);
        let server = dir.join(&current.server);
        if !server.is_file() {
            return None;
        }
        Some(InstalledBuild { tag: current.tag, variant: current.variant, backend: current.backend, dir, server })
    }

    /// Downloads and unpacks a build, then removes the old one. The active build again: nothing.
    pub async fn install(
        &self,
        plan: Plan,
        progress: &(dyn Fn(Progress) + Send + Sync),
        cancel: &Cancel,
    ) -> Result<InstalledBuild> {
        let name = self.name;
        let _turn = self.busy.lock().await;
        if let Some(current) = self.installed()
            && current.tag == plan.tag
            && current.variant == plan.variant.id
        {
            let tag = &current.tag;
            progress(Progress::step(tr!(
                "{name} {tag} is already installed",
                "{name} {tag} est déjà installé",
                "{name} {tag} ya está instalado",
            )));
            return Ok(current);
        }

        let downloads = self.root.join(DOWNLOADS);
        tokio::fs::create_dir_all(&downloads)
            .await
            .map_err(io_err(creating(&downloads)))?;
        let total = plan.assets.iter().map(|a| a.size).sum();
        let (tag, label) = (&plan.tag, &plan.variant.label);
        let mut meter = Meter::new(
            progress,
            tr!(
                "Downloading {name} {tag} ({label})…",
                "Téléchargement de {name} {tag} ({label})…",
                "Descargando {name} {tag} ({label})…",
            ),
            Some(total),
        );
        let mut archives = Vec::new();
        for asset in &plan.assets {
            let dest = downloads.join(safe_name(&asset.name));
            let spec = FileSpec {
                url: asset.browser_download_url.clone(),
                dest: &dest,
                size: Some(asset.size),
                sha256: asset.sha256(),
                token: None,
                repo: None,
            };
            download::fetch(&self.client, &spec, &mut meter, cancel).await?;
            archives.push(dest);
        }

        progress(Progress::step(tr!("Extracting {name}…", "Extraction de {name}…", "Extrayendo {name}…")));
        let folder = safe_name(&format!("{}-{}", plan.tag, plan.variant.id));
        let root = self.root.clone();
        let task_cancel = cancel.clone();
        let extract_archives = archives.clone();
        let extract_folder = folder.clone();
        let exe = exe_name(self.server);
        let server = blocking(move || unpack(&root, &extract_folder, &exe, &extract_archives, &task_cancel)).await?;

        let current = Current {
            tag: plan.tag.clone(),
            variant: plan.variant.id.clone(),
            backend: plan.variant.backend.clone(),
            dir: folder.clone(),
            server: server.to_string_lossy().replace('\\', "/"),
        };
        write_atomic(&self.root.join(CURRENT), &serde_json::to_vec_pretty(&current).expect("serializable")).await?;

        for archive in &archives {
            let _ = tokio::fs::remove_file(archive).await;
        }
        let root = self.root.clone();
        let _ = blocking(move || {
            prune(&root, &folder);
            Ok(())
        })
        .await;

        let installed = self.installed().ok_or_else(|| {
            Error::Invalid(tr!(
                "incomplete {name} installation",
                "installation de {name} incomplète",
                "instalación de {name} incompleta",
            ))
        })?;
        let (tag, label) = (&installed.tag, &plan.variant.label);
        progress(Progress::step(tr!(
            "{name} {tag} installed ({label})",
            "{name} {tag} installé ({label})",
            "{name} {tag} instalado ({label})",
        )));
        Ok(installed)
    }

    /// Removes every build and download. Fails if the server still runs (files in use on Windows).
    pub async fn uninstall(&self) -> Result<()> {
        let (root, name) = (self.root.clone(), self.name);
        let _turn = self.busy.lock().await;
        blocking(move || match std::fs::remove_dir_all(&root) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(Error::Io {
                context: tr!(
                    "deleting {name} (is the server still running?)",
                    "suppression de {name} (le serveur est-il encore lancé ?)",
                    "al eliminar {name} (¿sigue en ejecución el servidor?)",
                ),
                source: e,
            }),
        })
        .await
    }
}

/// Extracts the archives into `root/<folder>` (via a `.partial` folder removed on
/// failure) and returns the server path relative to it.
fn unpack(root: &Path, folder: &str, exe: &str, archives: &[PathBuf], cancel: &Cancel) -> Result<PathBuf> {
    let staging = root.join(format!("{folder}.partial"));
    let result = (|| {
        if staging.exists() {
            std::fs::remove_dir_all(&staging).map_err(io_err(tr!(
                "cleaning up an earlier extraction",
                "nettoyage d'une extraction précédente",
                "al limpiar una extracción anterior",
            )))?;
        }
        let build = staging.join("build");
        for (index, archive) in archives.iter().enumerate() {
            let out = staging.join(format!("archive-{index}"));
            archive::extract(archive, &out, cancel)?;
            archive::merge_into(&archive::content_root(&out)?, &build)?;
        }
        let server = archive::find_file(&build, exe).ok_or_else(|| {
            Error::Archive(tr!(
                "{exe} not found in the archive",
                "{exe} introuvable dans l'archive",
                "no se encontró {exe} en el archivo comprimido",
            ))
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&server, std::fs::Permissions::from_mode(0o755));
        }
        let relative = server.strip_prefix(&build).expect("found under build").to_path_buf();
        let target = root.join(folder);
        let path = target.display();
        if target.exists() {
            std::fs::remove_dir_all(&target).map_err(io_err(tr!(
                "replacing {path} (is the server still running?)",
                "remplacement de {path} (le serveur est-il encore lancé ?)",
                "al reemplazar {path} (¿sigue en ejecución el servidor?)",
            )))?;
        }
        std::fs::rename(&build, &target).map_err(io_err(tr!(
            "installing into {path}",
            "installation dans {path}",
            "al instalar en {path}",
        )))?;
        Ok(relative)
    })();
    let _ = std::fs::remove_dir_all(&staging);
    result
}

/// Removes the builds other than `keep` (best effort: a running server keeps its files).
fn prune(root: &Path, keep: &str) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if entry.file_type().is_ok_and(|t| t.is_dir()) && name != keep && name != DOWNLOADS {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// `llama-server.exe` on Windows, `llama-server` elsewhere.
pub(crate) fn exe_name(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

fn safe_name(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect()
}

pub(crate) async fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let tmp = path.with_file_name(format!("{name}.tmp"));
    tokio::fs::write(&tmp, bytes).await.map_err(io_err(writing(&name)))?;
    tokio::fs::rename(&tmp, path).await.map_err(io_err(writing(&name)))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::Write;

    use super::*;
    use crate::testutil::temp_dir;

    pub(crate) fn zip_bytes(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, data) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn unpack_cleans_up_when_the_server_is_missing() {
        let dir = temp_dir("installer-unpack");
        let archive = dir.join("a.zip");
        std::fs::write(&archive, zip_bytes(&[("README.md", b"no server here")])).unwrap();
        let error = unpack(&dir, "b1-cpu", "llama-server", &[archive], &Cancel::default()).unwrap_err();
        assert!(matches!(error, Error::Archive(_)), "{error}");
        assert!(!dir.join("b1-cpu.partial").exists());
        assert!(!dir.join("b1-cpu").exists());
    }
}
