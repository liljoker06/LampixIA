//! The engine that writes down what is said: whisper.cpp, and the Whisper models Djinio offers.

use std::path::Path;

use djinio_core::RuntimeId;
use djinio_i18n::tr;

use crate::{
    InstalledBuild, LocalModel,
    pinned::{About, Archive},
};

pub(crate) const NAME: &str = "whisper.cpp";

pub(crate) static ABOUT: About = About {
    runtime: RuntimeId::WhisperCpp,
    name: NAME,
    server: "whisper-server",
    website: "https://github.com/ggml-org/whisper.cpp",
    downloads: "https://github.com/ggml-org/whisper.cpp/releases/download",
    // Version 1.9.6, under the name its files are published with.
    tag: "b5907",
    published_at: "2026-11-20T15:48:53Z",
    archives: &ARCHIVES,
    words: || {
        (
            tr!("whisper.cpp (built-in)", "whisper.cpp (intégré)", "whisper.cpp (integrado)"),
            tr!(
                "Writes down what you dictate. Djinio installs it when you turn on voice dictation.",
                "Écrit ce que vous dictez. Djinio l'installe quand vous activez la dictée vocale.",
                "Escribe lo que dictas. Djinio lo instala cuando activas el dictado por voz.",
            ),
        )
    },
    elsewhere: homebrew,
};

/// None for macOS, where it comes from Homebrew.
const ARCHIVES: [Archive; 5] = [
    (
        "win",
        "x64",
        "cpu",
        "whisper-bin-x64.zip",
        9_168_428,
        "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b",
    ),
    (
        "win",
        "x64",
        "cuda-12.4",
        "whisper-bin-win-cuda-12.4.0-x64.zip",
        735_571_214,
        "34f872ce724ca1ff0a4afca481853e5ee74250f8cb22153e499f953562846039",
    ),
    (
        "win",
        "arm64",
        "cpu",
        "whisper-bin-win-cpu-arm64.zip",
        4_379_517,
        "4e522946827dcbc517d3cd7ee8d6cfe760e8143076924ac8513622694aa3ccfd",
    ),
    (
        "ubuntu",
        "x64",
        "cpu",
        "whisper-bin-ubuntu-x64.tar.gz",
        10_413_708,
        "a6199027fe5b4239c84171d2bca4c0ff44ec86a515494d5a39b237b212d429bd",
    ),
    (
        "ubuntu",
        "arm64",
        "cpu",
        "whisper-bin-ubuntu-arm64.tar.gz",
        4_623_550,
        "da2e86ac058e1db0281167355428665b82c0d92e4506d186a3894bec55ceefef",
    ),
];

/// What `brew install whisper-cpp` put on a Mac: with Metal, for the Apple chips.
fn homebrew() -> Option<InstalledBuild> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let server = ["/opt/homebrew/bin/whisper-server", "/usr/local/bin/whisper-server"]
        .into_iter()
        .map(Path::new)
        .find(|path| path.is_file())?;
    Some(InstalledBuild {
        tag: "Homebrew".into(),
        variant: "metal".into(),
        backend: "metal".into(),
        dir: server.parent()?.to_owned(),
        server: server.to_owned(),
    })
}

/// A file at a fixed revision of a repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinnedFile {
    pub repo: &'static str,
    pub revision: &'static str,
    pub path: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

/// A Whisper model: it understands a hundred languages, more or less well with its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoiceModel {
    pub id: &'static str,
    pub name: &'static str,
    /// What tells it from the other files of its repository.
    pub label: &'static str,
    pub file: PinnedFile,
    /// Kept beside it: tells a voice from noise, before Whisper hears it. Over silence, Whisper
    /// makes things up.
    pub detector: PinnedFile,
}

const REPO: &str = "ggerganov/whisper.cpp";
const REVISION: &str = "5359861c739e955e79d9a303bcbc70fb988958b1";

/// From the lightest to the most accurate.
pub static VOICE_MODELS: [VoiceModel; 3] = [
    VoiceModel {
        id: "base",
        name: "Whisper base",
        label: "base-q5_1",
        file: PinnedFile {
            repo: REPO,
            revision: REVISION,
            path: "ggml-base-q5_1.bin",
            size: 59_707_625,
            sha256: "422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898",
        },
        detector: VOICE_DETECTOR,
    },
    VoiceModel {
        id: "small",
        name: "Whisper small",
        label: "small-q5_1",
        file: PinnedFile {
            repo: REPO,
            revision: REVISION,
            path: "ggml-small-q5_1.bin",
            size: 190_085_487,
            sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
        },
        detector: VOICE_DETECTOR,
    },
    VoiceModel {
        id: "large-v3-turbo",
        name: "Whisper large v3 turbo",
        label: "large-v3-turbo-q5_0",
        file: PinnedFile {
            repo: REPO,
            revision: REVISION,
            path: "ggml-large-v3-turbo-q5_0.bin",
            size: 574_041_195,
            sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
        },
        detector: VOICE_DETECTOR,
    },
];

pub(crate) const VOICE_DETECTOR: PinnedFile = PinnedFile {
    repo: "ggml-org/whisper-vad",
    revision: "9ffd54a1e1ee413ddf265af9913beaf518d1639b",
    path: "ggml-silero-v6.2.0.bin",
    size: 885_098,
    sha256: "2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987",
};

impl VoiceModel {
    pub fn get(id: &str) -> Option<&'static Self> {
        VOICE_MODELS.iter().find(|model| model.id == id)
    }

    /// Everything there is to download.
    pub fn size(&self) -> u64 {
        self.file.size + self.detector.size
    }

    /// This model among the installed ones.
    pub fn find<'a>(&self, models: &'a [LocalModel]) -> Option<&'a LocalModel> {
        models.iter().find(|model| model.repo == self.file.repo && model.quant == self.label)
    }
}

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
        let first = |os, arch, hw: &_| offered(&ABOUT, os, arch, hw).into_iter().next().map(|(id, _)| id);
        let nvidia = machine(Some(gpu(Vendor::Nvidia, Some("621.47"))));
        assert_eq!(first("windows", "x86_64", &nvidia).as_deref(), Some("cuda-12.4"));
        let old_driver = machine(Some(gpu(Vendor::Nvidia, Some("472.12"))));
        let (amd, bare) = (machine(Some(gpu(Vendor::Amd, None))), machine(None));
        assert_eq!(first("windows", "x86_64", &old_driver).as_deref(), Some("cpu"));
        assert_eq!(first("windows", "x86_64", &amd).as_deref(), Some("cpu"));
        assert_eq!(first("linux", "x86_64", &nvidia).as_deref(), Some("cpu"));
        assert_eq!(first("linux", "aarch64", &bare).as_deref(), Some("cpu"));
        assert_eq!(first("macos", "aarch64", &bare), None);
    }
}
