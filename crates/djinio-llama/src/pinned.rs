//! The engines each version of Djinio goes with: one precise release of theirs, the one it was
//! written for, told here file by file. No list of releases to ask for, and an archive that
//! isn't this very one is refused.

use std::{path::Path, sync::Arc};

use djinio_core::{Cancel, Progress, RuntimeId, RuntimeStatus};
use djinio_hardware::Hardware;

use crate::{
    Error, InstalledBuild, Result,
    builds::{self, Asset, Builds, Plan, Platform, Release},
    installer::Installer,
};

/// An archive of a release: its system, its processor, its variant, its name, its size and its
/// SHA-256. Libraries a build needs come after it, under the same variant.
pub(crate) type Archive = (&'static str, &'static str, &'static str, &'static str, u64, &'static str);

/// An engine, and its release.
pub(crate) struct About {
    pub runtime: RuntimeId,
    pub name: &'static str,
    /// The server's file name, without `.exe`.
    pub server: &'static str,
    pub website: &'static str,
    /// Where its releases are downloaded from.
    pub downloads: &'static str,
    pub tag: &'static str,
    pub published_at: &'static str,
    pub archives: &'static [Archive],
    /// Its name and one sentence, in the language of the moment.
    pub words: fn() -> (String, String),
    /// Where else it may be, when Djinio didn't install it.
    pub elsewhere: fn() -> Option<InstalledBuild>,
}

#[derive(Clone)]
pub struct PinnedEngine {
    about: &'static About,
    installer: Installer,
    /// The release this version goes with; another one in the tests.
    release: Arc<Release>,
}

impl PinnedEngine {
    /// The engine of the image models: stable-diffusion.cpp.
    pub fn pictures(client: reqwest::Client, data_dir: &Path) -> Self {
        Self::new(client, data_dir, &crate::sdcpp::ABOUT)
    }

    /// The engine that writes down what is said: whisper.cpp.
    pub fn dictation(client: reqwest::Client, data_dir: &Path) -> Self {
        Self::new(client, data_dir, &crate::whisper::ABOUT)
    }

    fn new(client: reqwest::Client, data_dir: &Path, about: &'static About) -> Self {
        Self::with_release(client, data_dir, about, release(about))
    }

    fn with_release(client: reqwest::Client, data_dir: &Path, about: &'static About, release: Release) -> Self {
        Self { about, installer: Installer::new(client, data_dir, about.name, about.server), release: release.into() }
    }

    pub fn root(&self) -> &Path {
        self.installer.root()
    }

    pub fn installed(&self) -> Option<InstalledBuild> {
        self.installer.installed().or_else(self.about.elsewhere)
    }

    /// The builds for this machine, recommended first.
    pub fn variants(&self, hw: &Hardware) -> Result<Builds> {
        let plans = self.plans(hw)?;
        Ok(builds::builds(&self.release, &plans))
    }

    fn plans(&self, hw: &Hardware) -> Result<Vec<Plan>> {
        let here = builds::this_platform();
        let plans = here.map(|here| plans(self.about, &self.release, here, hw)).unwrap_or_default();
        if plans.is_empty() { Err(Error::NoBuild(self.about.name)) } else { Ok(plans) }
    }

    /// Installs `variant_id`, or the variant that suits this machine.
    pub async fn install(
        &self,
        variant_id: Option<&str>,
        hw: &Hardware,
        progress: &(dyn Fn(Progress) + Send + Sync),
        cancel: &Cancel,
    ) -> Result<InstalledBuild> {
        let plan = self
            .plans(hw)?
            .into_iter()
            .find(|plan| variant_id.map_or(plan.variant.recommended, |id| plan.variant.id == id))
            .ok_or_else(|| Error::UnknownVariant {
                engine: self.about.name,
                variant: variant_id.unwrap_or_default().to_owned(),
            })?;
        self.installer.install(plan, progress, cancel).await
    }

    /// Replaces an older build with the one this version of Djinio goes with.
    pub async fn update(
        &self,
        hw: &Hardware,
        progress: &(dyn Fn(Progress) + Send + Sync),
        cancel: &Cancel,
    ) -> Result<InstalledBuild> {
        let current = self.installed().ok_or(Error::NotInstalled(self.about.name))?;
        let plans = self.plans(hw)?;
        let same = plans.iter().find(|plan| plan.variant.id == current.variant);
        // Renamed (a newer CUDA): the same kind of build.
        let plan = same.or_else(|| plans.iter().find(|plan| plan.variant.backend == current.backend));
        let id = plan.map(|plan| plan.variant.id.clone());
        self.install(id.as_deref(), hw, progress, cancel).await
    }

    /// Removes every build. Fails if the server still runs (files in use on Windows).
    pub async fn uninstall(&self) -> Result<()> {
        self.installer.uninstall().await
    }

    /// What the Runtimes page shows.
    pub fn status(&self, running: bool) -> RuntimeStatus {
        let here = builds::this_platform();
        let supported = here.is_some_and(|here| self.release.assets.iter().any(|a| suits(self.about, a, here)));
        let installed = self.installed();
        let (name, summary) = (self.about.words)();
        RuntimeStatus {
            id: self.about.runtime,
            name,
            summary,
            website: self.about.website.into(),
            supported,
            unsupported_reason: (!supported).then(|| Error::NoBuild(self.about.name).to_string()),
            installed: installed.is_some(),
            version: installed.as_ref().map(|build| build.tag.clone()),
            update_available: installed
                .as_ref()
                .filter(|build| build.tag != self.release.tag_name)
                .map(|_| self.release.tag_name.clone()),
            running,
            managed: true,
            can_install: supported,
            install_hint: None,
            // Started when it is needed, not on its own.
            can_start: false,
            detail: installed.as_ref().map(|build| format!("{} · {}", builds::variant_label(&build.variant), build.tag)),
        }
    }
}

/// The release as GitHub would describe it, from the engine's table.
fn release(about: &About) -> Release {
    let (url, tag) = (about.downloads, about.tag);
    Release {
        tag_name: tag.into(),
        published_at: Some(about.published_at.into()),
        draft: false,
        assets: about
            .archives
            .iter()
            .map(|(.., name, size, sha256)| Asset {
                name: (*name).to_owned(),
                size: *size,
                browser_download_url: format!("{url}/{tag}/{name}"),
                digest: Some(format!("sha256:{sha256}")),
            })
            .collect(),
    }
}

fn described(about: &About, asset: &Asset) -> Option<&'static Archive> {
    about.archives.iter().find(|(.., name, _, _)| *name == asset.name)
}

fn suits(about: &About, asset: &Asset, platform: Platform) -> bool {
    described(about, asset).is_some_and(|(os, arch, ..)| (*os, *arch) == (platform.os, platform.arch))
}

fn plans(about: &About, release: &Release, platform: Platform, hw: &Hardware) -> Vec<Plan> {
    let mut plans: Vec<Plan> = Vec::new();
    for asset in release.assets.iter().filter(|asset| suits(about, asset, platform)) {
        let Some((_, _, variant, ..)) = described(about, asset) else { continue };
        // The CUDA libraries come after the build they go with.
        match plans.iter_mut().find(|plan| plan.variant.id == *variant) {
            Some(plan) => {
                let mut assets = std::mem::take(&mut plan.assets);
                assets.push(asset.clone());
                *plan = builds::plan(&release.tag_name, variant, assets);
            }
            None => plans.push(builds::plan(&release.tag_name, variant, vec![asset.clone()])),
        }
    }
    builds::rank(&mut plans, hw);
    plans
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The variants offered to a machine, with the number of archives of each.
    pub(crate) fn offered(about: &About, os: &str, arch: &str, hw: &Hardware) -> Vec<(String, usize)> {
        let here = builds::platform(os, arch).unwrap();
        let plans = plans(about, &release(about), here, hw);
        assert!(plans.is_empty() || plans[0].variant.recommended);
        plans.into_iter().map(|plan| (plan.variant.id, plan.assets.len())).collect()
    }

    #[cfg(not(target_os = "macos"))]
    #[tokio::test]
    async fn installs_the_build_and_replaces_an_older_one() {
        use crate::{
            installer::{exe_name, tests::zip_bytes},
            sdcpp::ABOUT,
            testutil::{FakeServer, machine, sha256_hex, temp_dir},
        };

        let os = if cfg!(windows) { "win" } else { "ubuntu" };
        let (_, _, _, name, ..) = ABOUT.archives.iter().find(|(o, _, v, ..)| (*o, *v) == (os, "cpu")).unwrap();
        let body = zip_bytes(&[(&exe_name("sd-server"), b"the server"), ("ggml.dll", b"lib")]);
        let server = FakeServer::start([], false);
        let published = |tag: &str| {
            server.add(&format!("/{tag}/{name}"), body.clone());
            Release {
                tag_name: tag.into(),
                published_at: None,
                draft: false,
                assets: vec![Asset {
                    name: (*name).to_owned(),
                    size: body.len() as u64,
                    browser_download_url: server.url(&format!("/{tag}/{name}")),
                    digest: Some(format!("sha256:{}", sha256_hex(&body))),
                }],
            }
        };
        let data = temp_dir("pinned-install");
        let (hw, progress, cancel) = (machine(None), |_: Progress| {}, Cancel::default());
        let engine = |tag: &str| PinnedEngine::with_release(reqwest::Client::new(), &data, &ABOUT, published(tag));
        let old = engine("master-1");
        assert!(!old.status(false).installed && old.status(false).can_install);
        let build = old.install(None, &hw, &progress, &cancel).await.unwrap();
        assert_eq!((build.variant.as_str(), std::fs::read(&build.server).unwrap()), ("cpu", b"the server".to_vec()));

        let new = engine("master-2");
        assert_eq!(new.status(false).update_available.as_deref(), Some("master-2"));
        let updated = new.update(&hw, &progress, &cancel).await.unwrap();
        assert_eq!((updated.tag.as_str(), updated.variant.as_str()), ("master-2", "cpu"));
        assert!(!build.dir.exists() && new.status(false).update_available.is_none());
        let error = new.install(Some("cuda-99"), &hw, &progress, &cancel).await.unwrap_err();
        assert!(matches!(error, Error::UnknownVariant { engine: "stable-diffusion.cpp", .. }), "{error}");
        new.uninstall().await.unwrap();
        assert!(new.installed().is_none());
    }
}
