//! The official llama.cpp builds published on GitHub, and the one that suits this
//! machine. Binaries live on the pre-releases tagged `bNNNNN`, one archive per
//! OS, backend and architecture: `llama-b13549-bin-win-vulkan-x64.zip`. CUDA builds
//! also need the CUDA runtime archive: `cudart-llama-bin-win-cuda-13.5-x64.zip`.

use std::cmp::Reverse;

use djinio_hardware::{Hardware, Vendor};
use djinio_i18n::{pick, tr};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Release {
    pub tag_name: String,
    pub published_at: Option<String>,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Asset {
    pub name: String,
    pub size: u64,
    pub browser_download_url: String,
    /// "sha256:…" (GitHub computes it for every asset).
    pub digest: Option<String>,
}

impl Asset {
    pub fn sha256(&self) -> Option<&str> {
        self.digest.as_deref()?.strip_prefix("sha256:")
    }
}

/// The latest llama.cpp release that has binaries for this machine.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Builds {
    pub tag: String,
    pub published_at: Option<String>,
    /// Recommended first.
    pub variants: Vec<BuildVariant>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildVariant {
    /// "cuda-13.5", "vulkan", "cpu", "metal"…
    pub id: String,
    pub label: String,
    /// cpu, vulkan, cuda, metal, rocm, sycl, openvino…
    pub backend: String,
    /// Download size, CUDA runtime included.
    pub size: u64,
    pub recommended: bool,
    /// Why it is recommended, or what it needs.
    pub note: Option<String>,
}

/// OS and architecture as spelled in the asset names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Platform {
    pub os: &'static str,
    pub arch: &'static str,
}

/// `os` and `arch` as in `std::env::consts`. `None` when llama.cpp publishes nothing for it.
pub(crate) fn platform(os: &str, arch: &str) -> Option<Platform> {
    let os = match os {
        "windows" => "win",
        "linux" => "ubuntu",
        "macos" => "macos",
        _ => return None,
    };
    let arch = match arch {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        _ => return None,
    };
    Some(Platform { os, arch })
}

pub(crate) fn this_platform() -> Option<Platform> {
    platform(std::env::consts::OS, std::env::consts::ARCH)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AssetName {
    /// The CUDA runtime that goes with a CUDA build.
    pub cudart: bool,
    pub os: String,
    pub variant: String,
    pub arch: String,
}

/// Parses `llama-{tag}-bin-{os}[-{variant}]-{arch}.{zip|tar.gz}` and the
/// `cudart-llama[-{tag}]-bin-…` archives. Anything else (UI bundle, xcframework) is `None`.
pub(crate) fn parse_asset(name: &str) -> Option<AssetName> {
    let stem = name.strip_suffix(".zip").or_else(|| name.strip_suffix(".tar.gz"))?;
    let (cudart, rest) = match stem.strip_prefix("cudart-llama-") {
        Some(rest) => (true, rest),
        None => (false, stem.strip_prefix("llama-")?),
    };
    let rest = match rest.strip_prefix("bin-") {
        Some(rest) => rest,
        None => {
            let (tag, rest) = rest.split_once("-bin-")?;
            if !is_tag(tag) {
                return None;
            }
            rest
        }
    };
    let tokens: Vec<&str> = rest.split('-').collect();
    let (os, tail) = tokens.split_first()?;
    let (arch, middle) = tail.split_last()?;
    let mut middle = middle.to_vec();
    // "ubuntu-26.04-s390x": a distribution version, not a backend.
    if *os == "ubuntu" && middle.first().is_some_and(|t| t.chars().all(|c| c.is_ascii_digit() || c == '.')) {
        middle.remove(0);
    }
    let variant = if middle.is_empty() {
        if *os == "macos" { "metal" } else { "cpu" }.to_owned()
    } else {
        middle.join("-")
    };
    Some(AssetName { cudart, os: (*os).to_owned(), variant, arch: (*arch).to_owned() })
}

pub(crate) fn is_tag(tag: &str) -> bool {
    tag.strip_prefix('b').is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// Build number of a `bNNNNN` tag, to compare releases.
pub(crate) fn tag_number(tag: &str) -> Option<u64> {
    tag.strip_prefix('b')?.parse().ok()
}

/// A variant of one release with the archives it needs (the build first).
#[derive(Debug, Clone)]
pub(crate) struct Plan {
    pub tag: String,
    pub variant: BuildVariant,
    pub assets: Vec<Asset>,
}

/// A build of `variant`, made of these archives.
pub(crate) fn plan(tag: &str, variant: &str, assets: Vec<Asset>) -> Plan {
    let described = BuildVariant {
        id: variant.to_owned(),
        label: label(variant),
        backend: backend_of(variant).to_owned(),
        size: assets.iter().map(|a| a.size).sum(),
        recommended: false,
        note: requirement(variant),
    };
    Plan { tag: tag.to_owned(), variant: described, assets }
}

fn backend_of(variant: &str) -> &str {
    variant.split('-').next().unwrap_or(variant)
}

/// "13.5" in "cuda-13.5", as numbers.
fn version_of(variant: &str) -> Vec<u32> {
    variant
        .split_once('-')
        .map(|(_, v)| v.split(['.', '-']).filter_map(|p| p.parse().ok()).collect())
        .unwrap_or_default()
}

fn label(variant: &str) -> String {
    let version = variant.split_once('-').map(|(_, v)| v);
    match (backend_of(variant), version) {
        ("cpu", _) => pick("CPU", "Processeur (CPU)", "Procesador (CPU)").into(),
        ("vulkan", _) => "Vulkan (NVIDIA, AMD, Intel)".into(),
        ("metal", _) => "Apple Metal".into(),
        ("cuda", Some(v)) => format!("NVIDIA CUDA {v}"),
        ("rocm", Some(v)) => format!("AMD ROCm {v}"),
        ("hip", _) => "AMD HIP".into(),
        ("sycl", Some(v)) => format!("Intel SYCL {}", v.to_uppercase()),
        ("sycl", None) => "Intel SYCL".into(),
        ("openvino", Some(v)) => format!("Intel OpenVINO {v}"),
        ("opencl", _) => "OpenCL (Adreno)".into(),
        _ => variant.to_owned(),
    }
}

fn requirement(variant: &str) -> Option<String> {
    Some(
        match backend_of(variant) {
            "cpu" => pick(
                "No graphics card needed: the slowest, but runs everywhere.",
                "Sans carte graphique : le plus lent, mais fonctionne partout.",
                "Sin tarjeta gráfica: la más lenta, pero funciona en todas partes.",
            ),
            "vulkan" => pick(
                "Works with most recent graphics cards, small download.",
                "Fonctionne avec la plupart des cartes graphiques récentes, téléchargement léger.",
                "Funciona con la mayoría de las tarjetas gráficas recientes, descarga ligera.",
            ),
            "cuda" => pick(
                "NVIDIA cards: the fastest, large download (CUDA libraries included).",
                "Cartes NVIDIA : le plus rapide, téléchargement lourd (bibliothèques CUDA incluses).",
                "Tarjetas NVIDIA: la más rápida, descarga pesada (bibliotecas CUDA incluidas).",
            ),
            "metal" => pick(
                "Apple chips (M1 and later).",
                "Puces Apple (M1 et suivantes).",
                "Chips de Apple (M1 y posteriores).",
            ),
            "rocm" | "hip" => pick(
                "AMD cards that support ROCm.",
                "Cartes AMD compatibles ROCm.",
                "Tarjetas AMD compatibles con ROCm.",
            ),
            "sycl" | "openvino" => pick("Intel GPUs.", "Processeurs graphiques Intel.", "GPU de Intel."),
            _ => return None,
        }
        .to_owned(),
    )
}

/// Oldest driver of each CUDA major version (Linux and Windows driver numbers are close enough).
fn cuda_min_driver(version: &[u32]) -> u32 {
    match version.first() {
        Some(13..) => 580,
        Some(12) => 525,
        Some(11) => 450,
        _ => u32::MAX,
    }
}

fn driver_major(driver: &str) -> Option<u32> {
    driver.trim().split('.').next()?.parse().ok()
}

/// The variants of `release` for `platform`, recommended first. Empty if it has none.
pub(crate) fn plans(release: &Release, platform: Platform, hw: &Hardware) -> Vec<Plan> {
    let parsed: Vec<(AssetName, &Asset)> =
        release.assets.iter().filter_map(|a| Some((parse_asset(&a.name)?, a))).collect();
    let mut plans: Vec<Plan> = parsed
        .iter()
        .filter(|(n, _)| !n.cudart && n.os == platform.os && n.arch == platform.arch)
        .map(|(name, asset)| {
            let mut assets = vec![(*asset).clone()];
            if backend_of(&name.variant) == "cuda" {
                assets.extend(
                    parsed
                        .iter()
                        .filter(|(n, _)| n.cudart && n.os == name.os && n.arch == name.arch && n.variant == name.variant)
                        .map(|(_, a)| (*a).clone()),
                );
            }
            plan(&release.tag_name, &name.variant, assets)
        })
        .collect();

    rank(&mut plans, hw);
    plans
}

/// Marks the variant to install here and puts it first.
pub(crate) fn rank(plans: &mut [Plan], hw: &Hardware) {
    if let Some((index, note)) = recommend(plans, hw) {
        plans[index].variant.recommended = true;
        plans[index].variant.note = Some(note);
    }
    plans.sort_by_key(|p| {
        let order = match p.variant.backend.as_str() {
            "cuda" => 1,
            "metal" => 1,
            "vulkan" => 2,
            "cpu" => 3,
            _ => 4,
        };
        (!p.variant.recommended, order, Reverse(version_of(&p.variant.id)), p.variant.id.clone())
    });
}

/// Which variant to install, and why (in the current language).
fn recommend(plans: &[Plan], hw: &Hardware) -> Option<(usize, String)> {
    let find = |backend: &str| plans.iter().position(|p| p.variant.backend == backend);
    let fallback = |reason: String| {
        find("vulkan").map(|i| (i, reason.clone())).or_else(|| {
            find("cpu").map(|i| {
                let only = tr!(
                    "The only build available for this machine.",
                    "Seule version disponible pour cette machine.",
                    "La única versión disponible para este equipo.",
                );
                (i, only)
            })
        })
    };

    if let Some(i) = find("metal") {
        return Some((i, tr!("Uses the Apple GPU.", "Utilise la puce graphique Apple.", "Usa la GPU de Apple.")));
    }
    let Some(gpu) = hw.main_gpu() else {
        return find("cpu").map(|i| {
            let reason = tr!(
                "No dedicated graphics card found: models will run on the CPU.",
                "Aucune carte graphique dédiée détectée : les modèles tourneront sur le processeur.",
                "No se detectó ninguna tarjeta gráfica dedicada: los modelos se ejecutarán en la CPU.",
            );
            (i, reason)
        });
    };
    match gpu.vendor {
        Vendor::Nvidia => {
            let driver = gpu.driver.as_deref().and_then(driver_major);
            let mut cuda: Vec<(usize, Vec<u32>)> = plans
                .iter()
                .enumerate()
                .filter(|(_, p)| p.variant.backend == "cuda")
                .map(|(i, p)| (i, version_of(&p.variant.id)))
                .collect();
            cuda.sort_by_key(|(_, v)| Reverse(v.clone()));
            if cuda.is_empty() {
                return fallback(tr!(
                    "No CUDA build for this machine: Vulkan works with NVIDIA cards.",
                    "Pas de version CUDA pour cette machine : Vulkan fonctionne avec les cartes NVIDIA.",
                    "No hay versión CUDA para este equipo: Vulkan funciona con las tarjetas NVIDIA.",
                ));
            }
            let supported = driver.and_then(|d| cuda.iter().find(|(_, v)| cuda_min_driver(v) <= d));
            let (name, driver_version) = (&gpu.name, gpu.driver.as_deref().unwrap_or_default());
            match (supported, driver) {
                (Some((i, _)), Some(_)) => Some((
                    *i,
                    tr!(
                        "The fastest for {name} (driver {driver_version}).",
                        "Le plus rapide pour {name} (pilote {driver_version}).",
                        "La más rápida para {name} (controlador {driver_version}).",
                    ),
                )),
                (None, Some(_)) => fallback(tr!(
                    "NVIDIA driver {driver_version} is too old for CUDA: Vulkan works with it.",
                    "Pilote NVIDIA {driver_version} trop ancien pour CUDA : Vulkan fonctionne avec lui.",
                    "El controlador NVIDIA {driver_version} es demasiado antiguo para CUDA: Vulkan funciona con él.",
                )),
                (_, None) => fallback(tr!(
                    "Unknown NVIDIA driver version: Vulkan is the safest choice.",
                    "Version du pilote NVIDIA inconnue : Vulkan est le choix le plus sûr.",
                    "Versión del controlador NVIDIA desconocida: Vulkan es la opción más segura.",
                )),
            }
        }
        _ => {
            let name = &gpu.name;
            fallback(tr!(
                "Recommended for {name}: Vulkan works with AMD and Intel drivers.",
                "Recommandé pour {name} : Vulkan fonctionne avec les pilotes AMD et Intel.",
                "Recomendada para {name}: Vulkan funciona con los controladores de AMD e Intel.",
            ))
        }
    }
}

/// The newest release that has binaries for `platform`. A release whose archives
/// are still being uploaded has fewer of them than the previous one: skip it.
pub(crate) fn pick_release(releases: &[Release], platform: Platform) -> Option<&Release> {
    let count = |r: &Release| {
        r.assets
            .iter()
            .filter_map(|a| parse_asset(&a.name))
            .filter(|n| n.os == platform.os && n.arch == platform.arch)
            .count()
    };
    let candidates: Vec<(&Release, usize)> = releases
        .iter()
        .filter(|r| !r.draft && is_tag(&r.tag_name))
        .map(|r| (r, count(r)))
        .filter(|(_, n)| *n > 0)
        .collect();
    candidates
        .iter()
        .enumerate()
        .find(|(i, (_, n))| candidates.get(i + 1).is_none_or(|(_, next)| n >= next))
        .map(|(_, (r, _))| *r)
}

pub(crate) fn builds(release: &Release, plans: &[Plan]) -> Builds {
    Builds {
        tag: release.tag_name.clone(),
        published_at: release.published_at.clone(),
        variants: plans.iter().map(|p| p.variant.clone()).collect(),
    }
}

/// Human label of an installed variant id (for the status line).
pub(crate) fn variant_label(variant: &str) -> String {
    label(variant)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{gpu, machine};

    const NAMES: &[&str] = &[
        "cudart-llama-b13549-bin-ubuntu-cuda-12.8-x64.tar.gz",
        "cudart-llama-b13549-bin-ubuntu-cuda-13.5-x64.tar.gz",
        "cudart-llama-bin-win-cuda-12.4-x64.zip",
        "cudart-llama-bin-win-cuda-13.5-arm64.zip",
        "cudart-llama-bin-win-cuda-13.5-x64.zip",
        "llama-b13549-bin-android-arm64.tar.gz",
        "llama-b13549-bin-linux-arm64-snapdragon.tar.gz",
        "llama-b13549-bin-macos-arm64.tar.gz",
        "llama-b13549-bin-ubuntu-26.04-s390x.tar.gz",
        "llama-b13549-bin-ubuntu-arm64.tar.gz",
        "llama-b13549-bin-ubuntu-cuda-12.8-x64.tar.gz",
        "llama-b13549-bin-ubuntu-cuda-13.5-x64.tar.gz",
        "llama-b13549-bin-ubuntu-openvino-2026.5.1-x64.tar.gz",
        "llama-b13549-bin-ubuntu-sycl-fp16-x64.tar.gz",
        "llama-b13549-bin-ubuntu-vulkan-x64.tar.gz",
        "llama-b13549-bin-ubuntu-x64.tar.gz",
        "llama-b13549-bin-win-cpu-arm64.zip",
        "llama-b13549-bin-win-cpu-x64.zip",
        "llama-b13549-bin-win-cuda-12.4-x64.zip",
        "llama-b13549-bin-win-cuda-13.5-x64.zip",
        "llama-b13549-bin-win-opencl-adreno-arm64.zip",
        "llama-b13549-bin-win-rocm-10.0-x64.zip",
        "llama-b13549-bin-win-sycl-x64.zip",
        "llama-b13549-bin-win-vulkan-arm64.zip",
        "llama-b13549-bin-win-vulkan-x64.zip",
        "llama-b13549-ui.tar.gz",
        "llama-b13549-xcframework.zip",
    ];

    fn release(tag: &str, names: &[&str]) -> Release {
        Release {
            tag_name: tag.into(),
            published_at: Some("2026-12-20T17:21:14Z".into()),
            draft: false,
            assets: names
                .iter()
                .map(|n| Asset {
                    name: n.replace("b13549", tag),
                    size: if n.contains("cuda") { 200 } else { 30 },
                    browser_download_url: format!("https://example.invalid/{n}"),
                    digest: Some("sha256:00".into()),
                })
                .collect(),
        }
    }

    fn parsed(name: &str) -> (bool, String, String, String) {
        let n = parse_asset(name).unwrap();
        (n.cudart, n.os, n.variant, n.arch)
    }

    #[test]
    fn parses_asset_names_of_the_three_systems() {
        let t = |c, o: &str, v: &str, a: &str| (c, o.to_owned(), v.to_owned(), a.to_owned());
        assert_eq!(parsed("llama-b13549-bin-win-vulkan-x64.zip"), t(false, "win", "vulkan", "x64"));
        assert_eq!(parsed("llama-b13549-bin-win-cuda-13.5-x64.zip"), t(false, "win", "cuda-13.5", "x64"));
        assert_eq!(parsed("llama-b13549-bin-win-cpu-x64.zip"), t(false, "win", "cpu", "x64"));
        assert_eq!(parsed("cudart-llama-bin-win-cuda-13.5-x64.zip"), t(true, "win", "cuda-13.5", "x64"));
        assert_eq!(parsed("llama-b13549-bin-ubuntu-x64.tar.gz"), t(false, "ubuntu", "cpu", "x64"));
        assert_eq!(parsed("llama-b13549-bin-ubuntu-vulkan-x64.tar.gz"), t(false, "ubuntu", "vulkan", "x64"));
        assert_eq!(
            parsed("cudart-llama-b13549-bin-ubuntu-cuda-12.8-x64.tar.gz"),
            t(true, "ubuntu", "cuda-12.8", "x64")
        );
        assert_eq!(parsed("llama-b13549-bin-ubuntu-26.04-s390x.tar.gz"), t(false, "ubuntu", "cpu", "s390x"));
        assert_eq!(parsed("llama-b13549-bin-ubuntu-sycl-fp16-x64.tar.gz"), t(false, "ubuntu", "sycl-fp16", "x64"));
        assert_eq!(parsed("llama-b13549-bin-macos-arm64.tar.gz"), t(false, "macos", "metal", "arm64"));
        assert_eq!(parse_asset("llama-b13549-ui.tar.gz"), None);
        assert_eq!(parse_asset("llama-b13549-xcframework.zip"), None);
        assert_eq!(parse_asset("llama-b13549-bin-win-cpu-x64.7z"), None);
        assert_eq!(parse_asset("other-b1-bin-win-cpu-x64.zip"), None);
    }

    #[test]
    fn variants_per_platform_include_the_cuda_runtime() {
        let hw = machine(None);
        let rel = release("b13549", NAMES);
        let win = plans(&rel, platform("windows", "x86_64").unwrap(), &hw);
        let ids: Vec<&str> = win.iter().map(|p| p.variant.id.as_str()).collect();
        assert_eq!(ids, ["cpu", "cuda-13.5", "cuda-12.4", "vulkan", "rocm-10.0", "sycl"]);
        let cuda = win.iter().find(|p| p.variant.id == "cuda-13.5").unwrap();
        assert_eq!(cuda.assets.len(), 2);
        assert_eq!(cuda.variant.size, 400);
        assert!(cuda.assets[1].name.starts_with("cudart-"));
        assert_eq!(cuda.variant.label, "NVIDIA CUDA 13.5");

        let linux = plans(&rel, platform("linux", "x86_64").unwrap(), &hw);
        let ids: Vec<&str> = linux.iter().map(|p| p.variant.id.as_str()).collect();
        assert_eq!(ids, ["cpu", "cuda-13.5", "cuda-12.8", "vulkan", "openvino-2026.5.1", "sycl-fp16"]);
        assert_eq!(linux.iter().find(|p| p.variant.id == "cuda-12.8").unwrap().assets.len(), 2);

        let mac = plans(&rel, platform("macos", "aarch64").unwrap(), &hw);
        assert_eq!(mac.len(), 1);
        assert_eq!(mac[0].variant.id, "metal");
        assert!(mac[0].variant.recommended);
        assert!(platform("freebsd", "x86_64").is_none());
    }

    fn recommended(hw: &Hardware, os: &str, arch: &str) -> String {
        let rel = release("b13549", NAMES);
        let all = plans(&rel, platform(os, arch).unwrap(), hw);
        assert_eq!(all.iter().filter(|p| p.variant.recommended).count(), 1);
        assert!(all[0].variant.recommended, "recommended first");
        all[0].variant.id.clone()
    }

    #[test]
    fn recommendation_follows_the_hardware() {
        let nvidia_new = machine(Some(gpu(Vendor::Nvidia, Some("621.47"))));
        assert_eq!(recommended(&nvidia_new, "windows", "x86_64"), "cuda-13.5");
        let nvidia_old = machine(Some(gpu(Vendor::Nvidia, Some("551.86"))));
        assert_eq!(recommended(&nvidia_old, "windows", "x86_64"), "cuda-12.4");
        let nvidia_ancient = machine(Some(gpu(Vendor::Nvidia, Some("472.12"))));
        assert_eq!(recommended(&nvidia_ancient, "windows", "x86_64"), "vulkan");
        let nvidia_unknown = machine(Some(gpu(Vendor::Nvidia, None)));
        assert_eq!(recommended(&nvidia_unknown, "linux", "x86_64"), "vulkan");
        let nvidia_linux = machine(Some(gpu(Vendor::Nvidia, Some("580.95.05"))));
        assert_eq!(recommended(&nvidia_linux, "linux", "x86_64"), "cuda-13.5");
        let amd = machine(Some(gpu(Vendor::Amd, Some("25.10"))));
        assert_eq!(recommended(&amd, "windows", "x86_64"), "vulkan");
        let intel = machine(Some(gpu(Vendor::Intel, None)));
        assert_eq!(recommended(&intel, "linux", "x86_64"), "vulkan");
        let none = machine(None);
        assert_eq!(recommended(&none, "windows", "x86_64"), "cpu");
        let mut integrated = machine(Some(gpu(Vendor::Amd, None)));
        integrated.gpus[0].integrated = true;
        assert_eq!(recommended(&integrated, "windows", "x86_64"), "cpu");
        let apple = machine(Some(gpu(Vendor::Apple, None)));
        assert_eq!(recommended(&apple, "macos", "aarch64"), "metal");
        // Windows on ARM has no CUDA x64 build: falls back to Vulkan.
        assert_eq!(recommended(&nvidia_new, "windows", "aarch64"), "vulkan");
    }

    #[test]
    fn labels_and_notes_follow_the_language() {
        use djinio_i18n::{Lang, with_lang};

        assert_eq!(label("cpu"), "CPU");
        assert_eq!(with_lang(Lang::Fr, || label("cpu")), "Processeur (CPU)");
        assert_eq!(with_lang(Lang::Es, || label("cpu")), "Procesador (CPU)");

        let rel = release("b13549", NAMES);
        let windows = platform("windows", "x86_64").unwrap();
        let note = |lang| with_lang(lang, || plans(&rel, windows, &machine(None))[0].variant.note.clone());
        assert_eq!(note(Lang::En).as_deref(), Some("No dedicated graphics card found: models will run on the CPU."));
        assert_eq!(
            note(Lang::Es).as_deref(),
            Some("No se detectó ninguna tarjeta gráfica dedicada: los modelos se ejecutarán en la CPU.")
        );
    }

    #[test]
    fn picks_the_newest_complete_release() {
        let p = platform("windows", "x86_64").unwrap();
        let empty = Release { tag_name: "v1.2.0".into(), published_at: None, draft: false, assets: vec![] };
        let uploading = release("b13550", &NAMES[..20]);
        let complete = release("b13549", NAMES);
        let older = release("b13548", NAMES);
        let releases = [empty.clone(), uploading, complete, older];
        assert_eq!(pick_release(&releases, p).unwrap().tag_name, "b13549");
        let releases = [empty, release("b13551", NAMES), release("b13550", NAMES)];
        assert_eq!(pick_release(&releases, p).unwrap().tag_name, "b13551");
        assert!(pick_release(&[], p).is_none());
        assert_eq!(tag_number("b13549"), Some(13549));
    }
}
