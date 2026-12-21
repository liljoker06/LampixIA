//! The engine that makes pictures: stable-diffusion.cpp. The project publishes a build for
//! nearly every change, and its server's options and answers still move: each version of
//! Djinio goes with one of them.

use djinio_core::RuntimeId;
use djinio_i18n::tr;

use crate::pinned::{About, Archive};

pub(crate) const NAME: &str = "stable-diffusion.cpp";

pub(crate) static ABOUT: About = About {
    runtime: RuntimeId::StableDiffusionCpp,
    name: NAME,
    server: "sd-server",
    website: "https://github.com/leejet/stable-diffusion.cpp",
    downloads: "https://github.com/leejet/stable-diffusion.cpp/releases/download",
    tag: "master-1278-f5917dd",
    published_at: "2026-12-20T00:00:00Z",
    archives: &ARCHIVES,
    words: || {
        (
            tr!(
                "stable-diffusion.cpp (built-in)",
                "stable-diffusion.cpp (intégré)",
                "stable-diffusion.cpp (integrado)",
            ),
            tr!(
                "Makes and changes pictures. Djinio installs it with the first image model you download.",
                "Crée et modifie des images. Djinio l'installe avec le premier modèle d'images que vous téléchargez.",
                "Crea y modifica imágenes. Djinio lo instala con el primer modelo de imágenes que descargues.",
            ),
        )
    },
    elsewhere: || None,
};

/// Every build is for x64, but for the Mac's.
const ARCHIVES: [Archive; 9] = [
    (
        "win",
        "x64",
        "cpu",
        "sd-master-f5917dd-bin-win-cpu-x64.zip",
        20_719_875,
        "df424fb3bbbc8424d8d18ee2cc4db5109017bac4919e2da1466709e334a17eef",
    ),
    (
        "win",
        "x64",
        "vulkan",
        "sd-master-f5917dd-bin-win-vulkan-x64.zip",
        32_800_677,
        "0c2b339282763ffcaba16ea177e5176fb6cb11f3370c48610bb255f7c234afc4",
    ),
    (
        "win",
        "x64",
        "cuda-12",
        "sd-master-f5917dd-bin-win-cuda12-x64.zip",
        445_938_425,
        "dc814cb8bdb7e07225e1d354fdcf4dc281617fe4c1f56cad241c31aa18afd420",
    ),
    // The CUDA libraries, next to the build.
    (
        "win",
        "x64",
        "cuda-12",
        "cudart-sd-bin-win-cu12-x64.zip",
        563_452_046,
        "fe20366827d357c00797eebb58244dddab7fd9a348d70090c3871004c320f38d",
    ),
    (
        "win",
        "x64",
        "rocm-10.1.0",
        "sd-master-f5917dd-bin-win-rocm-10.1.0-x64.zip",
        296_787_243,
        "abc3c15324fb72aa5cb2440544f77313d585ac6dbafc80ef2588fbb40c4e6994",
    ),
    (
        "ubuntu",
        "x64",
        "cpu",
        "sd-master-f5917dd-bin-Linux-Ubuntu-24.04-x86_64.zip",
        35_489_846,
        "df7bad29e6522d28463ecc6b01dabc3804d671aeb49cf766984cd7f265059299",
    ),
    (
        "ubuntu",
        "x64",
        "vulkan",
        "sd-master-f5917dd-bin-Linux-Ubuntu-24.04-x86_64-vulkan.zip",
        48_700_400,
        "428d3af2dd36176cfc1201e48bbeda56a3cf86f67bf5a2b02e23abfa270a8974",
    ),
    (
        "ubuntu",
        "x64",
        "rocm-10.1.0",
        "sd-master-f5917dd-bin-Linux-Ubuntu-24.04-x86_64-rocm-10.1.0.zip",
        341_258_485,
        "e55d5c24c52b17867f7fc21da3bdc35adf02f22530f65ed06fdfcd7ea1090431",
    ),
    (
        "macos",
        "arm64",
        "metal",
        "sd-master-f5917dd-bin-Darwin-macOS-26.7.3-arm64.zip",
        48_775_825,
        "05071a13729682d422b4b7db38640715442d67c74b4dce0fd2d3a03729f145a7",
    ),
];

#[cfg(test)]
mod tests {
    use djinio_hardware::Vendor;

    use super::*;
    use crate::{
        pinned::tests::offered,
        testutil::{gpu, machine},
    };

    #[test]
    fn each_machine_gets_the_build_that_suits_it() {
        let ids = |list: Vec<(String, usize)>| list.into_iter().map(|(id, _)| id).collect::<Vec<_>>();
        let offered = |os, arch, hw| offered(&ABOUT, os, arch, hw);
        let nvidia = machine(Some(gpu(Vendor::Nvidia, Some("621.47"))));
        let windows = offered("windows", "x86_64", &nvidia);
        assert_eq!(windows[0], ("cuda-12".to_owned(), 2), "with the CUDA libraries");
        assert_eq!(ids(windows), ["cuda-12", "vulkan", "cpu", "rocm-10.1.0"]);
        // No CUDA build for Linux: Vulkan drives the NVIDIA cards.
        assert_eq!(ids(offered("linux", "x86_64", &nvidia))[0], "vulkan");
        let (bare, apple) = (machine(None), machine(Some(gpu(Vendor::Apple, None))));
        assert_eq!(ids(offered("linux", "x86_64", &bare))[0], "cpu");
        assert_eq!(ids(offered("macos", "aarch64", &apple)), ["metal"]);
        assert!(offered("macos", "x86_64", &nvidia).is_empty());
        assert!(offered("windows", "aarch64", &nvidia).is_empty());
    }
}
