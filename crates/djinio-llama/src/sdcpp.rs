//! The engine that makes pictures: stable-diffusion.cpp. The project publishes a build for
//! nearly every change, and its server's options and answers still move: each version of
//! Djinio goes with one of them, the one it was written for, told here file by file. No
//! list of releases to ask for, and an archive that isn't this very one is refused.

use std::path::Path;

use djinio_core::{Cancel, Progress, RuntimeId, RuntimeStatus};
use djinio_hardware::Hardware;
use djinio_i18n::tr;

use crate::{
    Error, InstalledBuild, Result,
    builds::{self, Asset, Builds, Plan, Platform, Release},
    installer::Installer,
};

pub(crate) const NAME: &str = "stable-diffusion.cpp";
const TAG: &str = "master-1278-f5917dd";
const PUBLISHED_AT: &str = "2026-12-20T00:00:00Z";
const DOWNLOADS_URL: &str = "https://github.com/leejet/stable-diffusion.cpp/releases/download";

/// An archive of the release: its system, its variant, its name, its size and its SHA-256.
type Archive = (&'static str, &'static str, &'static str, u64, &'static str);

/// Every build is for x64, but for the Mac's.
const ARCHIVES: [Archive; 9] = [
    (
        "win",
        "cpu",
        "sd-master-f5917dd-bin-win-cpu-x64.zip",
        20_719_875,
        "df424fb3bbbc8424d8d18ee2cc4db5109017bac4919e2da1466709e334a17eef",
    ),
    (
        "win",
        "vulkan",
        "sd-master-f5917dd-bin-win-vulkan-x64.zip",
        32_800_677,
        "0c2b339282763ffcaba16ea177e5176fb6cb11f3370c48610bb255f7c234afc4",
    ),
    (
        "win",
        "cuda-12",
        "sd-master-f5917dd-bin-win-cuda12-x64.zip",
        445_938_425,
        "dc814cb8bdb7e07225e1d354fdcf4dc281617fe4c1f56cad241c31aa18afd420",
    ),
    // The CUDA libraries, next to the build.
    (
        "win",
        "cuda-12",
        "cudart-sd-bin-win-cu12-x64.zip",
        563_452_046,
        "fe20366827d357c00797eebb58244dddab7fd9a348d70090c3871004c320f38d",
    ),
    (
        "win",
        "rocm-10.1.0",
        "sd-master-f5917dd-bin-win-rocm-10.1.0-x64.zip",
        296_787_243,
        "abc3c15324fb72aa5cb2440544f77313d585ac6dbafc80ef2588fbb40c4e6994",
    ),
    (
        "ubuntu",
        "cpu",
        "sd-master-f5917dd-bin-Linux-Ubuntu-24.04-x86_64.zip",
        35_489_846,
        "df7bad29e6522d28463ecc6b01dabc3804d671aeb49cf766984cd7f265059299",
    ),
    (
        "ubuntu",
        "vulkan",
        "sd-master-f5917dd-bin-Linux-Ubuntu-24.04-x86_64-vulkan.zip",
        48_700_400,
        "428d3af2dd36176cfc1201e48bbeda56a3cf86f67bf5a2b02e23abfa270a8974",
    ),
    (
        "ubuntu",
        "rocm-10.1.0",
        "sd-master-f5917dd-bin-Linux-Ubuntu-24.04-x86_64-rocm-10.1.0.zip",
        341_258_485,
        "e55d5c24c52b17867f7fc21da3bdc35adf02f22530f65ed06fdfcd7ea1090431",
    ),
    (
        "macos",
        "metal",
        "sd-master-f5917dd-bin-Darwin-macOS-26.7.3-arm64.zip",
        48_775_825,
        "05071a13729682d422b4b7db38640715442d67c74b4dce0fd2d3a03729f145a7",
    ),
];

#[derive(Clone)]
pub struct SdCpp {
    installer: Installer,
    /// The release this version goes with; another one in the tests.
    release: std::sync::Arc<Release>,
}

impl SdCpp {
    pub fn new(client: reqwest::Client, data_dir: &Path) -> Self {
        Self::with_release(client, data_dir, release(&ARCHIVES, DOWNLOADS_URL))
    }

    fn with_release(client: reqwest::Client, data_dir: &Path, release: Release) -> Self {
        Self { installer: Installer::new(client, data_dir, NAME, "sd-server"), release: release.into() }
    }

    pub fn root(&self) -> &Path {
        self.installer.root()
    }

    pub fn installed(&self) -> Option<InstalledBuild> {
        self.installer.installed()
    }

    /// The builds for this machine, recommended first.
    pub fn variants(&self, hw: &Hardware) -> Result<Builds> {
        let plans = self.plans(hw)?;
        Ok(builds::builds(&self.release, &plans))
    }

    fn plans(&self, hw: &Hardware) -> Result<Vec<Plan>> {
        let plans = builds::this_platform().map(|here| plans(&self.release, here, hw)).unwrap_or_default();
        if plans.is_empty() { Err(Error::NoBuild(NAME)) } else { Ok(plans) }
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
            .ok_or_else(|| {
                Error::UnknownVariant { engine: NAME, variant: variant_id.unwrap_or_default().to_owned() }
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
        let current = self.installed().ok_or(Error::NotInstalled(NAME))?;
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
        let supported = builds::this_platform().is_some_and(|here| self.release.assets.iter().any(|a| suits(a, here)));
        let installed = self.installed();
        RuntimeStatus {
            id: RuntimeId::StableDiffusionCpp,
            name: tr!(
                "stable-diffusion.cpp (built-in)",
                "stable-diffusion.cpp (intégré)",
                "stable-diffusion.cpp (integrado)",
            ),
            summary: tr!(
                "Makes and changes pictures. Djinio installs it with the first image model you download.",
                "Crée et modifie des images. Djinio l'installe avec le premier modèle d'images que vous téléchargez.",
                "Crea y modifica imágenes. Djinio lo instala con el primer modelo de imágenes que descargues.",
            ),
            website: "https://github.com/leejet/stable-diffusion.cpp".into(),
            supported,
            unsupported_reason: (!supported).then(|| Error::NoBuild(NAME).to_string()),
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
            // Started by loading a model, not on its own.
            can_start: false,
            detail: installed.as_ref().map(|build| format!("{} · {}", builds::variant_label(&build.variant), build.tag)),
        }
    }
}

/// The release as GitHub would describe it, from the table above.
fn release(archives: &[Archive], url: &str) -> Release {
    Release {
        tag_name: TAG.into(),
        published_at: Some(PUBLISHED_AT.into()),
        draft: false,
        assets: archives
            .iter()
            .map(|(_, _, name, size, sha256)| Asset {
                name: (*name).to_owned(),
                size: *size,
                browser_download_url: format!("{url}/{TAG}/{name}"),
                digest: Some(format!("sha256:{sha256}")),
            })
            .collect(),
    }
}

fn described(asset: &Asset) -> Option<&'static Archive> {
    ARCHIVES.iter().find(|(_, _, name, ..)| *name == asset.name)
}

fn suits(asset: &Asset, platform: Platform) -> bool {
    let arch = if platform.os == "macos" { "arm64" } else { "x64" };
    platform.arch == arch && described(asset).is_some_and(|(os, ..)| *os == platform.os)
}

fn plans(release: &Release, platform: Platform, hw: &Hardware) -> Vec<Plan> {
    let mut plans: Vec<Plan> = Vec::new();
    for asset in release.assets.iter().filter(|asset| suits(asset, platform)) {
        let Some((_, variant, ..)) = described(asset) else { continue };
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
mod tests {
    use djinio_hardware::Vendor;

    use super::*;
    use crate::testutil::{gpu, machine};

    fn offered(os: &str, arch: &str, hw: &Hardware) -> Vec<(String, usize)> {
        let here = builds::platform(os, arch).unwrap();
        let plans = plans(&release(&ARCHIVES, "https://example.invalid"), here, hw);
        assert!(plans.is_empty() || plans[0].variant.recommended);
        plans.into_iter().map(|plan| (plan.variant.id, plan.assets.len())).collect()
    }

    #[test]
    fn each_machine_gets_the_build_that_suits_it() {
        let ids = |list: Vec<(String, usize)>| list.into_iter().map(|(id, _)| id).collect::<Vec<_>>();
        let nvidia = machine(Some(gpu(Vendor::Nvidia, Some("621.47"))));
        let windows = offered("windows", "x86_64", &nvidia);
        assert_eq!(windows[0], ("cuda-12".to_owned(), 2), "with the CUDA libraries");
        assert_eq!(ids(windows), ["cuda-12", "vulkan", "cpu", "rocm-10.1.0"]);
        // No CUDA build for Linux: Vulkan drives the NVIDIA cards.
        assert_eq!(ids(offered("linux", "x86_64", &nvidia))[0], "vulkan");
        assert_eq!(ids(offered("linux", "x86_64", &machine(None)))[0], "cpu");
        assert_eq!(ids(offered("macos", "aarch64", &machine(Some(gpu(Vendor::Apple, None))))), ["metal"]);
        assert!(offered("macos", "x86_64", &nvidia).is_empty());
        assert!(offered("windows", "aarch64", &nvidia).is_empty());
    }

    #[cfg(not(target_os = "macos"))]
    #[tokio::test]
    async fn installs_the_build_and_replaces_an_older_one() {
        use crate::{
            installer::{exe_name, tests::zip_bytes},
            testutil::{FakeServer, sha256_hex, temp_dir},
        };

        let os = if cfg!(windows) { "win" } else { "ubuntu" };
        let (_, _, name, ..) = ARCHIVES.iter().find(|(o, v, ..)| (*o, *v) == (os, "cpu")).unwrap();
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
        let data = temp_dir("sdcpp-install");
        let (hw, progress, cancel) = (machine(None), |_: Progress| {}, Cancel::default());
        let old = SdCpp::with_release(reqwest::Client::new(), &data, published("master-1"));
        assert!(!old.status(false).installed && old.status(false).can_install);
        let build = old.install(None, &hw, &progress, &cancel).await.unwrap();
        assert_eq!((build.variant.as_str(), std::fs::read(&build.server).unwrap()), ("cpu", b"the server".to_vec()));

        let new = SdCpp::with_release(reqwest::Client::new(), &data, published("master-2"));
        assert_eq!(new.status(false).update_available.as_deref(), Some("master-2"));
        let updated = new.update(&hw, &progress, &cancel).await.unwrap();
        assert_eq!((updated.tag.as_str(), updated.variant.as_str()), ("master-2", "cpu"));
        assert!(!build.dir.exists() && new.status(false).update_available.is_none());
        let error = new.install(Some("cuda-99"), &hw, &progress, &cancel).await.unwrap_err();
        assert!(matches!(error, Error::UnknownVariant { engine: NAME, .. }), "{error}");
        new.uninstall().await.unwrap();
        assert!(new.installed().is_none());
    }
}
