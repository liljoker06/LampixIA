//! The engine that runs the models that write text: finds the llama.cpp build that suits the
//! machine in the project's latest release (see `installer.rs` for what happens to it).

use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use djinio_core::{Cancel, Progress, RuntimeId, RuntimeStatus};
use djinio_hardware::Hardware;
use djinio_i18n::tr;
use reqwest::header::{ACCEPT, USER_AGENT};

use crate::{
    Error, InstalledBuild, Result,
    builds::{self, Builds, Plan, Platform, Release},
    installer::Installer,
};

const RELEASES_URL: &str = "https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=10";
/// GitHub allows 60 anonymous API calls an hour: reuse a recent answer.
const CACHE_FOR: Duration = Duration::from_secs(10 * 60);
pub(crate) const NAME: &str = "llama.cpp";

type ReleaseCache = Arc<Mutex<Option<(Instant, Arc<Vec<Release>>)>>>;

#[derive(Clone)]
pub struct LlamaCpp {
    installer: Installer,
    releases_url: String,
    cache: ReleaseCache,
}

impl LlamaCpp {
    pub fn new(client: reqwest::Client, data_dir: &Path) -> Self {
        Self {
            installer: Installer::new(client, data_dir, NAME, "llama-server"),
            releases_url: RELEASES_URL.to_owned(),
            cache: ReleaseCache::default(),
        }
    }

    /// Reads releases from another URL (tests, mirrors).
    #[doc(hidden)]
    pub fn with_releases_url(mut self, url: impl Into<String>) -> Self {
        self.releases_url = url.into();
        self
    }

    pub fn root(&self) -> &Path {
        self.installer.root()
    }

    pub fn installed(&self) -> Option<InstalledBuild> {
        self.installer.installed()
    }

    /// Removes every build and download. Fails if the server still runs (files in use on Windows).
    pub async fn uninstall(&self) -> Result<()> {
        self.installer.uninstall().await
    }

    async fn releases(&self, fresh: bool) -> Result<Arc<Vec<Release>>> {
        if !fresh && let Some(cached) = self.cached() {
            return Ok(cached);
        }
        let response = self
            .installer
            .client()
            .get(&self.releases_url)
            .header(USER_AGENT, crate::USER_AGENT)
            .header(ACCEPT, "application/vnd.github+json")
            .send()
            .await?;
        let status = response.status();
        if !status.is_success() {
            return Err(Error::Status { url: self.releases_url.clone(), status: status.as_u16() });
        }
        let releases: Arc<Vec<Release>> = Arc::new(response.json().await?);
        *self.cache.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), releases.clone()));
        Ok(releases)
    }

    fn cached(&self) -> Option<Arc<Vec<Release>>> {
        let cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.as_ref().filter(|(at, _)| at.elapsed() < CACHE_FOR).map(|(_, r)| r.clone())
    }

    /// The latest release with binaries for this machine and its variants, recommended first.
    pub async fn variants(&self, hw: &Hardware) -> Result<Builds> {
        let platform = platform()?;
        let releases = self.releases(false).await?;
        let release = builds::pick_release(&releases, platform).ok_or_else(no_build)?;
        Ok(builds::builds(release, &builds::plans(release, platform, hw)))
    }

    /// Installs `variant_id` (or the recommended variant) from the latest release.
    /// Installing the active build again does nothing.
    pub async fn install(
        &self,
        variant_id: Option<&str>,
        hw: &Hardware,
        progress: &(dyn Fn(Progress) + Send + Sync),
        cancel: &Cancel,
    ) -> Result<InstalledBuild> {
        progress(Progress::step(tr!(
            "Looking for the latest llama.cpp version…",
            "Recherche de la dernière version de llama.cpp…",
            "Buscando la última versión de llama.cpp…",
        )));
        let platform = platform()?;
        let releases = self.releases(false).await?;
        let plan = choose(&releases, platform, hw, variant_id)?;
        self.installer.install(plan, progress, cancel).await
    }

    /// Installs the newest release of the active variant, then removes the old build.
    pub async fn update(
        &self,
        hw: &Hardware,
        progress: &(dyn Fn(Progress) + Send + Sync),
        cancel: &Cancel,
    ) -> Result<InstalledBuild> {
        let current = self.installed().ok_or(Error::NotInstalled(NAME))?;
        progress(Progress::step(tr!(
            "Checking for a new llama.cpp version…",
            "Recherche d'une nouvelle version de llama.cpp…",
            "Buscando una nueva versión de llama.cpp…",
        )));
        let platform = platform()?;
        let releases = self.releases(true).await?;
        let release = builds::pick_release(&releases, platform).ok_or_else(no_build)?;
        if release.tag_name == current.tag {
            let tag = &current.tag;
            progress(Progress::step(tr!(
                "llama.cpp {tag} is already up to date",
                "llama.cpp {tag} est déjà à jour",
                "llama.cpp {tag} ya está actualizado",
            )));
            return Ok(current);
        }
        let plans = builds::plans(release, platform, hw);
        let plan = plans
            .iter()
            .find(|p| p.variant.id == current.variant)
            // The variant was renamed (e.g. a newer CUDA): same backend, recommended or newest.
            .or_else(|| plans.iter().find(|p| p.variant.backend == current.backend && p.variant.recommended))
            .or_else(|| plans.iter().find(|p| p.variant.backend == current.backend))
            .cloned()
            .ok_or_else(|| unknown_variant(&current.variant))?;
        self.installer.install(plan, progress, cancel).await
    }

    /// What the Runtimes page shows. Uses the last release list fetched, if any,
    /// to tell whether an update exists (never waits on the network).
    pub fn status(&self, running: bool) -> RuntimeStatus {
        let platform = builds::this_platform();
        let installed = self.installed();
        let latest = platform.and_then(|p| {
            let releases = self.cached()?;
            builds::pick_release(&releases, p).map(|r| r.tag_name.clone())
        });
        let update_available = match (&installed, latest) {
            (Some(i), Some(latest))
                if builds::tag_number(&latest) > builds::tag_number(&i.tag) =>
            {
                Some(latest)
            }
            _ => None,
        };
        RuntimeStatus {
            id: RuntimeId::LlamaCpp,
            name: tr!("llama.cpp (built-in)", "llama.cpp (intégré)", "llama.cpp (integrado)"),
            summary: tr!(
                "Built-in runtime: Djinio downloads and runs it itself, with no system install.",
                "Moteur intégré : Djinio le télécharge et le lance lui-même, sans installation système.",
                "Motor integrado: Djinio lo descarga y lo ejecuta por sí mismo, sin instalación en el sistema.",
            ),
            website: "https://github.com/ggml-org/llama.cpp".into(),
            supported: platform.is_some(),
            unsupported_reason: platform.is_none().then(|| {
                let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
                tr!(
                    "llama.cpp publishes no build for {os} {arch}.",
                    "llama.cpp ne publie pas de version pour {os} {arch}.",
                    "llama.cpp no publica ninguna versión para {os} {arch}.",
                )
            }),
            installed: installed.is_some(),
            version: installed.as_ref().map(|i| i.tag.clone()),
            update_available,
            running,
            managed: true,
            can_install: platform.is_some(),
            install_hint: None,
            // Started by loading a model (`server_load`), not on its own.
            can_start: false,
            detail: installed.as_ref().map(|i| format!("{} · {}", builds::variant_label(&i.variant), i.tag)),
        }
    }
}

fn platform() -> Result<Platform> {
    builds::this_platform().ok_or_else(no_build)
}

fn no_build() -> Error {
    Error::NoBuild(NAME)
}

fn unknown_variant(id: &str) -> Error {
    Error::UnknownVariant { engine: NAME, variant: id.to_owned() }
}

/// The variant to install: `variant_id` (searched in older releases too, in case the
/// newest is still uploading it) or the recommended one.
fn choose(releases: &[Release], platform: Platform, hw: &Hardware, variant_id: Option<&str>) -> Result<Plan> {
    let release = builds::pick_release(releases, platform).ok_or_else(no_build)?;
    let plans = builds::plans(release, platform, hw);
    let Some(id) = variant_id else {
        return plans.into_iter().find(|p| p.variant.recommended).ok_or_else(no_build);
    };
    if let Some(plan) = plans.into_iter().find(|p| p.variant.id == id) {
        return Ok(plan);
    }
    releases
        .iter()
        .filter(|r| builds::is_tag(&r.tag_name))
        .flat_map(|r| builds::plans(r, platform, hw))
        .find(|p| p.variant.id == id)
        .ok_or_else(|| unknown_variant(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::temp_dir;

    /// Asset name of `variant` for this machine (Linux spells the CPU build without "cpu").
    // macOS has a single (Metal) build: these scenarios use the CPU and Vulkan builds.
    #[cfg(not(target_os = "macos"))]
    mod releases {
        use std::sync::Mutex;

        use super::*;
        use crate::{
            installer::{DOWNLOADS, exe_name, tests::zip_bytes},
            testutil::{FakeServer, machine, sha256_hex},
        };

        fn asset_name(tag: &str, variant: &str) -> String {
            let p = builds::this_platform().expect("tests run on a supported platform");
            if variant == "cpu" && p.os != "win" {
                format!("llama-{tag}-bin-{}-{}.zip", p.os, p.arch)
            } else {
                format!("llama-{tag}-bin-{}-{variant}-{}.zip", p.os, p.arch)
            }
        }

        /// A release with a CPU and a Vulkan build for this machine, served locally.
        fn fake_release(server: &FakeServer, tag: &str) {
            let mut assets = Vec::new();
            for variant in ["cpu", "vulkan"] {
                let name = asset_name(tag, variant);
                let body = zip_bytes(&[
                    (exe_name("llama-server").as_str(), format!("{tag} {variant}").as_bytes()),
                    ("ggml.dll", b"lib"),
                ]);
                assets.push(serde_json::json!({
                    "name": name,
                    "size": body.len(),
                    "browser_download_url": server.url(&format!("/{name}")),
                    "digest": format!("sha256:{}", sha256_hex(&body)),
                }));
                server.add(&format!("/{name}"), body);
            }
            let releases = serde_json::json!([
                { "tag_name": "v1.2.0", "published_at": null, "assets": [] },
                { "tag_name": tag, "published_at": "2026-12-20T00:00:00Z", "assets": assets },
            ]);
            server.add("/releases", serde_json::to_vec(&releases).unwrap());
        }

        #[tokio::test]
        async fn installs_updates_and_uninstalls_a_build() {
            let server = FakeServer::start([], false);
            fake_release(&server, "b100");
            let data = temp_dir("llamacpp-install");
            let llama = LlamaCpp::new(reqwest::Client::new(), &data).with_releases_url(server.url("/releases"));
            let hw = machine(None);

            let builds = llama.variants(&hw).await.unwrap();
            assert_eq!(builds.tag, "b100");
            assert_eq!(builds.variants[0].id, "cpu");
            assert!(builds.variants[0].recommended);

            let messages = Mutex::new(Vec::new());
            let progress = |p: Progress| messages.lock().unwrap().push(p.message);
            let installed = llama.install(None, &hw, &progress, &Cancel::default()).await.unwrap();
            assert_eq!((installed.tag.as_str(), installed.variant.as_str()), ("b100", "cpu"));
            assert_eq!(std::fs::read_to_string(&installed.server).unwrap(), "b100 cpu");
            assert_eq!(llama.installed(), Some(installed.clone()));
            assert!(!llama.root().join(DOWNLOADS).read_dir().unwrap().any(|_| true), "archives removed");
            assert!(messages.lock().unwrap().iter().any(|m| m.starts_with("Downloading llama.cpp b100")));

            let status = llama.status(false);
            assert!(status.installed && status.managed && !status.can_start);
            assert_eq!(status.version.as_deref(), Some("b100"));
            assert_eq!(status.detail.as_deref(), Some("CPU · b100"));
            assert_eq!(status.name, "llama.cpp (built-in)");
            let es = djinio_i18n::with_lang(djinio_i18n::Lang::Es, || llama.status(false));
            assert_eq!(es.detail.as_deref(), Some("Procesador (CPU) · b100"));
            assert_eq!(es.name, "llama.cpp (integrado)");
            assert_eq!(status.update_available, None);

            // Same build again: nothing downloaded.
            let requests = server.requests();
            llama.install(Some("cpu"), &hw, &progress, &Cancel::default()).await.unwrap();
            assert_eq!(server.requests(), requests);

            // Switching variant replaces the old build.
            let vulkan = llama.install(Some("vulkan"), &hw, &progress, &Cancel::default()).await.unwrap();
            assert_eq!(std::fs::read_to_string(&vulkan.server).unwrap(), "b100 vulkan");
            assert!(!installed.dir.exists(), "old build pruned");

            // A newer release: update keeps the variant and removes the old tag.
            fake_release(&server, "b101");
            let updated = llama.update(&hw, &progress, &Cancel::default()).await.unwrap();
            assert_eq!((updated.tag.as_str(), updated.variant.as_str()), ("b101", "vulkan"));
            assert!(!vulkan.dir.exists());

            let error = llama.install(Some("cuda-99"), &hw, &progress, &Cancel::default()).await.unwrap_err();
            assert!(matches!(error, Error::UnknownVariant { .. }), "{error}");

            llama.uninstall().await.unwrap();
            assert!(llama.installed().is_none());
            assert!(!llama.root().exists());
            llama.uninstall().await.unwrap(); // idempotent
        }

        #[tokio::test]
        async fn a_corrupt_download_installs_nothing() {
            let server = FakeServer::start([], false);
            fake_release(&server, "b100");
            // Replace the CPU archive with other bytes: the published digest no longer matches.
            server.add(&format!("/{}", asset_name("b100", "cpu")), vec![0u8; 10]);
            let data = temp_dir("llamacpp-corrupt");
            let llama = LlamaCpp::new(reqwest::Client::new(), &data).with_releases_url(server.url("/releases"));
            let progress = |_: Progress| {};
            let error = llama.install(Some("cpu"), &machine(None), &progress, &Cancel::default()).await.unwrap_err();
            assert!(matches!(error, Error::Size { .. } | Error::Checksum { .. }), "{error}");
            assert!(llama.installed().is_none());
        }
    }

}
