//! Image models. One is a team of three: its own file draws, but a text encoder reads the
//! description and a decoder turns the result into pixels, and most repositories ship the
//! first alone. [`Family`] says which two go with a model, and the settings it was made for:
//! those of the recipes and guides of stable-diffusion.cpp, which runs them.
//!
//! What a file's header calls its architecture can't tell the families apart: Krea 2 and
//! Qwen Image 2.1 both borrow the name of Qwen Image. Names do: the file's, then its
//! repository's, then the original model's.

use djinio_hardware::{Device, Hardware};

use crate::{Fit, ModelKind, ModelSummary, Verdict, naming::squash};

const GIB: u64 = 1 << 30;
/// What stable-diffusion.cpp keeps for computing, next to the piece at work.
const COMPUTE: u64 = 2 * GIB;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartRole {
    /// Reads the description. An ordinary chat model, that can also be talked to.
    Encoder,
    /// Turns what the model drew into pixels.
    Decoder,
}

/// A piece that goes with image models: one file, at a fixed revision of its repository.
#[derive(Debug, PartialEq, Eq)]
pub struct Part {
    pub role: PartRole,
    pub name: &'static str,
    pub repo: &'static str,
    pub revision: &'static str,
    pub path: &'static str,
    /// What tells it from the other files of its repository.
    pub label: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

/// What lets a text encoder look at the pictures to change: a file of its own repository, that
/// goes with it from then on.
#[derive(Debug, PartialEq, Eq)]
pub struct Eyes {
    pub path: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

/// Models that take the same pieces and settings.
#[derive(Debug, PartialEq)]
pub struct Family {
    pub id: &'static str,
    pub name: &'static str,
    pub encoder: &'static Part,
    pub decoder: &'static Part,
    pub steps: u32,
    /// How closely it follows the description; 1 for the models that were taught to do without.
    pub guidance: f32,
    pub flow_shift: Option<f32>,
    /// The noise left at each step, for a model made for these ones only.
    pub sigmas: &'static [f32],
    /// Widths and heights are multiples of this.
    pub multiple: u32,
    /// Whether they can also start from pictures, and change them as the description says: the
    /// guidance for that.
    pub edits: Option<f32>,
    /// What the encoder needs for that. `None`: nothing, it only reads the description.
    pub eyes: Option<&'static Eyes>,
}

const fn encoder(name: &'static str, repo: &'static str, revision: &'static str, file: [&'static str; 2], size: u64) -> Part {
    let [path, sha256] = file;
    Part { role: PartRole::Encoder, name, repo, revision, path, label: "Q4_K_M", size, sha256 }
}

const fn decoder(name: &'static str, repo: &'static str, revision: &'static str, file: [&'static str; 2], size: u64) -> Part {
    let [path, sha256] = file;
    Part { role: PartRole::Decoder, name, repo, revision, path, label: "vae", size, sha256 }
}

static QWEN3_VL_8B: Part = encoder(
    "Qwen3-VL 8B",
    "Qwen/Qwen3-VL-8B-Instruct-GGUF",
    "f982a07559d4a2f6c8744d840bf6fccab30eea96",
    ["Qwen3VL-8B-Instruct-Q4_K_M.gguf", "67d1659bfe71b89d50b45a4ad1a9e5b997e5bb16ce5da66a6a6167abd569e9e2"],
    5_027_784_800,
);
static QWEN3_VL_8B_EYES: Eyes = Eyes {
    path: "mmproj-Qwen3VL-8B-Instruct-F16.gguf",
    size: 1_159_029_824,
    sha256: "ca524100ebf825c9a870db1c580d03879e0da0ab2541697e2458e64891cf9d38",
};
static QWEN3_VL_4B: Part = encoder(
    "Qwen3-VL 4B",
    "Qwen/Qwen3-VL-4B-Instruct-GGUF",
    "1cd86afb9a95c410a6038ab3b40d8b578c892266",
    ["Qwen3VL-4B-Instruct-Q4_K_M.gguf", "66358cb18bb6b3b1b6675aa412c7a88ef01d228f481184d13668e5201c730a0a"],
    2_497_281_664,
);
static QWEN25_VL_7B: Part = encoder(
    "Qwen2.5-VL 7B",
    "unsloth/Qwen2.5-VL-7B-Instruct-GGUF",
    "68bb8bc4b7df5289c143aaec0ab477a7d4051aab",
    ["Qwen2.5-VL-7B-Instruct-Q4_K_M.gguf", "d16776dcd9a28d42758c2958ed3a752aabf20a305252cd64ff2be72b4a78c503"],
    4_683_072_384,
);
static QWEN3_4B_2507: Part = encoder(
    "Qwen3 4B (2507)",
    "unsloth/Qwen3-4B-Instruct-2507-GGUF",
    "a06e946bb6b655725eafa393f4a9745d460374c9",
    ["Qwen3-4B-Instruct-2507-Q4_K_M.gguf", "3605803b982cb64aead44f6c1b2ae36e3acdb41d8e46c8a94c6533bc4c67e597"],
    2_497_281_120,
);
static QWEN3_4B: Part = encoder(
    "Qwen3 4B",
    "unsloth/Qwen3-4B-GGUF",
    "22c9fc8a8c7700b76a1789366280a6a5a1ad1120",
    ["Qwen3-4B-Q4_K_M.gguf", "f6f851777709861056efcdad3af01da38b31223a3ba26e61a4f8bf3a2195813a"],
    2_497_281_312,
);
static QWEN3_8B: Part = encoder(
    "Qwen3 8B",
    "unsloth/Qwen3-8B-GGUF",
    "a6adef130ffb23ddaf1a62fec9dced968c9bc482",
    ["Qwen3-8B-Q4_K_M.gguf", "120307ba529eb2439d6c430d94104dabd578497bc7bfe7e322b5d9933b449bd4"],
    5_027_784_512,
);

static QWEN_IMAGE_21_VAE: Part = decoder(
    "Qwen Image 2.1 VAE",
    "Comfy-Org/Qwen-Image-2.1",
    "aacf31a6d48e707f352ecba714cee0680da3479b",
    [
        "vae/qwen_image_2.1_vae_bf16.safetensors",
        "bb21f7473051e1ac368515dd3f2e15cd44d7a11748ee8823e1ddca3e4876b7c9",
    ],
    675_509_688,
);
static QWEN_IMAGE_VAE: Part = decoder(
    "Qwen Image VAE",
    "Comfy-Org/Qwen-Image",
    "1f12b17be14c89b026c51a91d67c32f84bb047bc",
    [
        "split_files/vae/qwen_image_vae.safetensors",
        "a70580f0213e67967ee9c95f05bb400e8fb08307e017a924bf3441223e023d1f",
    ],
    253_806_246,
);
static WAN_VAE: Part = decoder(
    "Wan 2.1 VAE",
    "Comfy-Org/Wan-2.1",
    "d6258323e18f14c60d37899da97ca555f3118259",
    [
        "split_files/vae/wan_2.1_vae.safetensors",
        "2fc39d31359a4b0a64f55876d8ff7fa8d780956ae2cb13463b0223e15148976b",
    ],
    253_815_318,
);
static FLUX_VAE: Part = decoder(
    "FLUX VAE",
    "Comfy-Org/Z-Image-Turbo",
    "6fc90a3b1b653e935a0d175e260736de25b84df5",
    ["split_files/vae/ae.safetensors", "afc8e28272cd15db3919bacdb6918ce9c1ed22e96cb12c4d5ed0fba823529e38"],
    335_304_388,
);
static FLUX2_VAE: Part = decoder(
    "FLUX.2 VAE",
    "Comfy-Org/Flux-2-Klein-4B",
    "5b3abca5c0dc1ecd4eaf3340868d09063fc1c965",
    ["split_files/vae/flux2-vae.safetensors", "868fe7b343cc8f3a19dbcfcafbc3d5f888802be3f89bd81b65b3621a066ce8f3"],
    336_211_292,
);

/// The noise schedule Qwen Image 2.1 Turbo was taught.
const TURBO_21: [f32; 9] = [1.0, 0.978453, 0.95418, 0.926626, 0.89508, 0.845148, 0.704534, 0.414568, 0.0];

const fn family(
    id: &'static str,
    name: &'static str,
    [encoder, decoder]: [&'static Part; 2],
    steps: u32,
    guidance: f32,
    multiple: u32,
) -> Family {
    Family { id, name, encoder, decoder, steps, guidance, flow_shift: None, sigmas: &[], multiple, edits: None, eyes: None }
}

/// The same weights draw and change pictures.
const fn edits(family: Family) -> Family {
    Family { edits: Some(family.guidance), ..family }
}

const QWEN_21: Family = Family {
    eyes: Some(&QWEN3_VL_8B_EYES),
    // Tried on six edits, with one of those reworked versions: at 1 it botches what it adds; at
    // 5, "make it night" often drowns the subject in the dark. At 2.5 both hold better.
    edits: Some(2.5),
    // Its authors run it at 1, but the versions reworked by others then lose the subject and the
    // words: they ask for 5 or 6. The engine's own page runs the original at 6.
    ..family("qwen-image-21", "Qwen Image 2.1", [&QWEN3_VL_8B, &QWEN_IMAGE_21_VAE], 20, 5.0, 32)
};

static FAMILIES: [Family; 14] = [
    QWEN_21,
    Family {
        id: "qwen-image-21-turbo",
        name: "Qwen Image 2.1 Turbo",
        steps: 8,
        guidance: 1.0,
        edits: Some(1.0),
        sigmas: &TURBO_21,
        ..QWEN_21
    },
    Family { flow_shift: Some(3.0), ..family("qwen-image", "Qwen Image", [&QWEN25_VL_7B, &QWEN_IMAGE_VAE], 20, 4.0, 16) },
    family("z-image", "Z-Image", [&QWEN3_4B_2507, &FLUX_VAE], 20, 4.0, 16),
    family("z-image-turbo", "Z-Image Turbo", [&QWEN3_4B_2507, &FLUX_VAE], 9, 1.0, 16),
    edits(family("flux2-klein-4b", "FLUX.2 klein 4B", [&QWEN3_4B, &FLUX2_VAE], 4, 1.0, 16)),
    edits(family("flux2-klein-base-4b", "FLUX.2 klein base 4B", [&QWEN3_4B, &FLUX2_VAE], 20, 4.0, 16)),
    edits(family("flux2-klein-9b", "FLUX.2 klein 9B", [&QWEN3_8B, &FLUX2_VAE], 4, 1.0, 16)),
    edits(family("flux2-klein-base-9b", "FLUX.2 klein base 9B", [&QWEN3_8B, &FLUX2_VAE], 20, 4.0, 16)),
    edits(family("flux3-klein", "FLUX.3 Image klein", [&QWEN3_VL_4B, &FLUX2_VAE], 16, 1.0, 16)),
    edits(family("flux3-klein-base", "FLUX.3 Image klein base", [&QWEN3_VL_4B, &FLUX2_VAE], 20, 4.0, 16)),
    family("krea2-turbo", "Krea 2 Turbo", [&QWEN3_VL_4B, &WAN_VAE], 8, 1.0, 16),
    family("krea2-raw", "Krea 2 Raw", [&QWEN3_VL_4B, &WAN_VAE], 20, 3.5, 16),
    // Told apart from Qwen Image by its year only: the same pieces and settings.
    Family {
        flow_shift: Some(3.0),
        ..family("qwen-image-2512", "Qwen Image 2512", [&QWEN25_VL_7B, &QWEN_IMAGE_VAE], 20, 4.0, 16)
    },
];

/// In the name of a file or a repository, what makes it something else than a model that draws
/// from a description: one that only starts from a picture, or a piece of one.
const NOT_FOR_US: [&str; 13] = [
    "edit", "kontext", "fill", "layered", "inpaint", "control", "lora", "textencoder", "upsampler", "vae", "mmproj",
    "upscal", "refiner",
];

/// The architectures of the text encoders: some repositories name them after the image model.
const ENCODERS: [&str; 9] = ["qwen2", "qwen3", "mistral", "ministral", "gemma", "llama", "t5", "clip", "bert"];

fn by_id(id: &str) -> Option<&'static Family> {
    FAMILIES.iter().find(|family| family.id == id)
}

impl Family {
    /// The family of a model file, by its path in its repository, then by the repository and by
    /// the original model. `None`: a family Djinio doesn't know how to run.
    pub fn of(path: &str, repo: &str, base_model: Option<&str>) -> Option<&'static Self> {
        // The owner's name says nothing: "Krea-fans/Z-Image".
        let repo = repo.rsplit('/').next().unwrap_or(repo);
        let (path, repo) = (squash(path.trim_end_matches(".gguf")), squash(repo));
        let base = squash(base_model.and_then(|base| base.rsplit('/').next()).unwrap_or_default());
        let named = |word: &str| path.contains(word) || repo.contains(word);
        if NOT_FOR_US.iter().any(|word| named(word)) || names_an_encoder(&path) {
            return None;
        }
        [&path, &repo, &base].into_iter().find_map(|name| {
            let has = |word: &str| name.contains(word) || named(word);
            let id = if name.contains("qwenimage21") {
                if has("turbo") { "qwen-image-21-turbo" } else { "qwen-image-21" }
            } else if name.contains("qwenimage2512") {
                "qwen-image-2512"
            } else if name.contains("qwenimage") {
                "qwen-image"
            } else if name.contains("zimage") {
                if has("turbo") { "z-image-turbo" } else { "z-image" }
            } else if name.contains("flux2klein") {
                match (has("9b"), has("4b"), has("base")) {
                    (true, _, false) => "flux2-klein-9b",
                    (true, _, true) => "flux2-klein-base-9b",
                    (_, true, false) => "flux2-klein-4b",
                    (_, true, true) => "flux2-klein-base-4b",
                    _ => return None,
                }
            } else if name.contains("flux3imageklein") {
                if has("base") { "flux3-klein-base" } else { "flux3-klein" }
            } else if name.contains("krea2") {
                if has("turbo") { "krea2-turbo" } else { "krea2-raw" }
            } else {
                return None;
            };
            by_id(id)
        })
    }

    /// The family of a model of the hub, from what a search tells of it.
    pub fn of_model(model: &ModelSummary) -> Option<&'static Self> {
        if model.kind != ModelKind::Image || is_encoder(model.architecture.as_deref()) {
            return None;
        }
        Self::of("", &model.id, model.base_model.as_deref())
    }

    pub fn parts(&self) -> [&'static Part; 2] {
        [self.encoder, self.decoder]
    }

    /// `length` as this family takes it: a multiple of what it was made for.
    pub fn side(&self, length: u32) -> u32 {
        (length.clamp(256, 2048) + self.multiple / 2) / self.multiple * self.multiple
    }
}

/// Whether the header of a file is a text encoder's, whatever its repository is called.
pub fn is_encoder(architecture: Option<&str>) -> bool {
    architecture.is_some_and(|name| {
        let name = name.to_ascii_lowercase();
        ENCODERS.iter().any(|encoder| name.starts_with(encoder))
    })
}

/// `Qwen3VL-8B-Instruct-Q4_K_M`, next to the model in some repositories.
fn names_an_encoder(path: &str) -> bool {
    ["qwen3vl", "qwen25vl", "qwen34b", "qwen38b", "t5xxl", "clipl", "clipg", "instruct"].iter().any(|name| path.contains(name))
}

/// Whether an image model runs here. The pieces work one after the other: the largest must
/// fit, with room to compute, and the others wait in RAM or on the disk.
pub fn estimate_picture(hw: &Hardware, model: u64, family: &Family, device: Device) -> Fit {
    let pieces = [model, family.encoder.size, family.decoder.size];
    let largest = pieces.into_iter().max().unwrap_or(model);
    let needed = largest + COMPUTE;
    let (usable_gpu, usable_ram) = (hw.usable_gpu_memory(), hw.usable_ram());
    let unified = hw.main_gpu().is_some_and(|gpu| gpu.unified);
    let share = (usable_gpu.saturating_sub(COMPUTE) as f64 / largest.max(1) as f64).clamp(0.0, 1.0) as f32;
    let fit = |verdict, gpu_share| Fit {
        verdict,
        needed,
        weights: pieces.into_iter().sum(),
        kv_cache: 0,
        gpu_share,
        gpu_layers: None,
        usable_gpu,
        usable_ram,
    };
    let on_cpu = || fit(if needed <= usable_ram { Verdict::Cpu } else { Verdict::TooBig }, 0.0);
    match device {
        Device::Cpu => on_cpu(),
        Device::Gpu if usable_gpu == 0 => fit(Verdict::NoGpu, 0.0),
        _ if usable_gpu > 0 && needed <= usable_gpu => fit(Verdict::Gpu, 1.0),
        Device::Auto if usable_gpu == 0 || unified => on_cpu(),
        // The part that doesn't fit is read from the RAM at each step.
        _ if usable_gpu >= 2 * COMPUTE && needed <= usable_gpu + usable_ram => fit(Verdict::Hybrid, share),
        Device::Gpu => fit(Verdict::TooBig, share),
        Device::Auto => on_cpu(),
    }
}

#[cfg(test)]
mod tests {
    use djinio_hardware::{Cpu, Gpu, Vendor};

    use super::*;

    fn id(path: &str, repo: &str, base: Option<&str>) -> Option<&'static str> {
        Family::of(path, repo, base).map(|family| family.id)
    }

    /// Names of the most downloaded repositories, December 2026.
    #[test]
    fn names_tell_the_family() {
        for (path, repo, base, family) in [
            ("qwen-image-2.1-turbo-Q4_K_M.gguf", "unsloth/Qwen-Image-2.1-Turbo-GGUF", None, Some("qwen-image-21-turbo")),
            (
                "qwen-image-2.1-step90000-Q8_0.gguf",
                "chatrlabs/Qwen-Image-2.1-Uncensored-Omni-Quantized",
                Some("Qwen/Qwen-Image-2.1"),
                Some("qwen-image-21"),
            ),
            ("qwen_image_2.1-Q2_K.gguf", "leejet/Qwen-Image-2.1-GGUF", None, Some("qwen-image-21")),
            ("Qwen_Image-Q2_K.gguf", "QuantStack/Qwen-Image-GGUF", None, Some("qwen-image")),
            ("qwen-image-2512-Q4_0.gguf", "unsloth/Qwen-Image-2512-GGUF", None, Some("qwen-image-2512")),
            ("z_image_turbo-Q4_0.gguf", "leejet/Z-Image-Turbo-GGUF", None, Some("z-image-turbo")),
            ("gguf/z-anime-base-q8_0.gguf", "SeeSee21/Z-Anime", Some("Tongyi-MAI/Z-Image"), Some("z-image")),
            ("flux-2-klein-4b-Q4_0.gguf", "leejet/FLUX.2-klein-4B-GGUF", None, Some("flux2-klein-4b")),
            ("flux-2-klein-base-9b-F16.gguf", "unsloth/FLUX.2-klein-base-9B-GGUF", None, Some("flux2-klein-base-9b")),
            ("Flux2-Klein-9B-True-v2-Q4_K.gguf", "wikeeyang/Flux2-Klein-9B-True-V2", None, Some("flux2-klein-9b")),
            ("BASE/flux3_image_klein-Q4_0.gguf", "realrebelai/FLUX-3-Image-Klein_GGUFs", None, Some("flux3-klein-base")),
            ("flux-3-image-klein-Q4_K_M.gguf", "unsloth/flux-3-image-klein-GGUF", None, Some("flux3-klein")),
            ("krea2_turbo-Q2_K.gguf", "vantagewithai/Krea-2-Turbo-GGUF", None, Some("krea2-turbo")),
            // They start from a picture, or are only a piece.
            ("qwen-image-edit-2511-Q2_K.gguf", "unsloth/Qwen-Image-Edit-2511-GGUF", None, None),
            ("flux1-kontext-dev-Q2_K.gguf", "QuantStack/FLUX.1-Kontext-dev-GGUF", None, None),
            (
                "flux2-klein-9b-uncensored-q4_k_m.gguf",
                "ponpoke/flux2-klein-9b-uncensored-text-encoder",
                Some("black-forest-labs/FLUX.2-klein-9B"),
                None,
            ),
            ("Qwen3-VL-8B-Instruct-Q4_K_M.gguf", "someone/Qwen-Image-2.1-GGUF", None, None),
            // Families that need more than Djinio brings.
            ("MOSS-Image-SFT-Q8_0.gguf", "unsloth/MOSS-Image-SFT-GGUF", None, None),
            ("minimax_h3_image_pruned-Q2_K.gguf", "unsloth/MiniMax-H3-Image-GGUF", None, None),
            ("Chroma1-HD/Chroma1-HD-Q8_0.gguf", "silveroxides/Chroma-GGUF", Some("lodestones/Chroma"), None),
        ] {
            assert_eq!(id(path, repo, base), family, "{repo} {path}");
        }
    }

    #[test]
    fn an_encoder_named_after_the_image_model_is_not_one() {
        let model = |architecture: &str| ModelSummary {
            kind: ModelKind::Image,
            id: "AtomicChat/Qwen-Image-2.1-Turbo-Uncensored-GGUF".into(),
            architecture: Some(architecture.into()),
            ..crate::search::tests::summary()
        };
        assert!(Family::of_model(&model("qwen3vl")).is_none());
        assert_eq!(Family::of_model(&model("qwen_image")).unwrap().id, "qwen-image-21-turbo");
    }

    #[test]
    fn the_table_is_sound() {
        for family in &FAMILIES {
            assert_eq!(FAMILIES.iter().filter(|other| other.id == family.id).count(), 1, "{}", family.id);
            assert_eq!((family.encoder.role, family.decoder.role), (PartRole::Encoder, PartRole::Decoder));
            assert!(family.sigmas.is_empty() || family.sigmas.len() == family.steps as usize + 1);
            for part in family.parts() {
                assert!(part.size > 100_000_000 && part.sha256.len() == 64 && part.revision.len() == 40, "{}", part.name);
            }
            assert_eq!(family.side(1000) % family.multiple, 0);
            assert!(family.eyes.is_none_or(|eyes| family.edits.is_some() && eyes.sha256.len() == 64), "{}", family.id);
        }
        let edits: Vec<_> = FAMILIES.iter().filter(|family| family.edits.is_some()).map(|family| family.id).collect();
        assert_eq!(edits.len(), 8);
        assert!(edits.iter().all(|id| id.contains("klein") || id.starts_with("qwen-image-21")));
        assert_eq!((FAMILIES[0].side(1000), FAMILIES[0].side(10), FAMILIES[0].side(9000)), (992, 256, 2048));
    }

    fn machine(vram: u64, ram: u64) -> Hardware {
        Hardware {
            os: "windows".into(),
            arch: "x86_64".into(),
            cpu: Cpu { name: "cpu".into(), cores: 8, threads: 16, avx2: true, avx512: false },
            ram_total: ram * GIB,
            ram_available: ram * GIB,
            gpus: (vram > 0)
                .then(|| Gpu {
                    name: "gpu".into(),
                    vendor: Vendor::Nvidia,
                    memory_total: vram * GIB,
                    memory_free: Some(vram * GIB),
                    driver: None,
                    integrated: false,
                    unified: false,
                })
                .into_iter()
                .collect(),
        }
    }

    #[test]
    fn the_largest_piece_decides() {
        let family = by_id("qwen-image-21").unwrap();
        let verdict = |vram, ram, model: u64, device| estimate_picture(&machine(vram, ram), model * GIB, family, device).verdict;
        assert_eq!(verdict(16, 32, 7, Device::Auto), Verdict::Gpu, "13 GB of pieces, one at a time");
        assert_eq!(verdict(8, 32, 7, Device::Auto), Verdict::Hybrid);
        assert_eq!(verdict(2, 32, 7, Device::Auto), Verdict::Cpu, "too small a card to help");
        assert_eq!(verdict(0, 32, 7, Device::Auto), Verdict::Cpu);
        assert_eq!(verdict(16, 32, 7, Device::Cpu), Verdict::Cpu);
        assert_eq!(verdict(0, 8, 14, Device::Auto), Verdict::TooBig);
        assert_eq!(verdict(0, 32, 7, Device::Gpu), Verdict::NoGpu);
    }
}
