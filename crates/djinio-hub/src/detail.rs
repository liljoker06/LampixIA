use std::collections::BTreeMap;

use reqwest::header::RANGE;
use serde::{Deserialize, Serialize};

use crate::{
    Error, GgufMeta, HF_BASE, ModelSummary, Result, authorize, check_with,
    naming::{quant_label, split_part, strip_split_suffix},
    parse_metadata,
    search::{ApiModel, ApiSibling},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteFile {
    /// Path in the repository.
    pub path: String,
    pub size: u64,
    pub sha256: Option<String>,
}

/// One quantization of a model; split GGUFs have several files, loaded from the first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Variant {
    pub quant: String,
    pub files: Vec<RemoteFile>,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDetail {
    pub summary: ModelSummary,
    /// Smallest first.
    pub variants: Vec<Variant>,
    /// Shape of the model, read from the first GGUF header (`None` if unreadable).
    pub meta: Option<GgufMeta>,
    /// The file that lets the model look at pictures, next to its weights ("mmproj").
    pub projector: Option<RemoteFile>,
}

/// Download URL of a file in a Hugging Face repository.
pub fn file_url(repo: &str, path: &str) -> String {
    file_url_at(repo, "main", path)
}

/// The same at a given revision: the file as it was then, whatever its repository becomes.
pub fn file_url_at(repo: &str, revision: &str, path: &str) -> String {
    let mut url = reqwest::Url::parse(HF_BASE).expect("valid base URL");
    url.path_segments_mut()
        .expect("base URL has a path")
        .extend(repo.split('/'))
        .extend(["resolve", revision])
        .extend(path.split('/'));
    url.into()
}

/// A model page: its quantized variants and the shape read from a GGUF header.
/// `token` (optional) opens gated and private repositories; it is sent to
/// huggingface.co only.
pub async fn model_detail(client: &reqwest::Client, repo: &str, token: Option<&str>) -> Result<ModelDetail> {
    let mut url = reqwest::Url::parse(HF_BASE).expect("valid base URL");
    url.path_segments_mut().expect("base URL has a path").extend(["api", "models"]).extend(repo.split('/'));
    let url = url.to_string();
    let params = [
        ("blobs", "true"),
        ("expand[]", "siblings"),
        ("expand[]", "gguf"),
        ("expand[]", "downloads"),
        ("expand[]", "likes"),
        ("expand[]", "lastModified"),
        ("expand[]", "createdAt"),
        ("expand[]", "cardData"),
        ("expand[]", "pipeline_tag"),
        ("expand[]", "gated"),
    ];
    let response = authorize(client.get(&url), &url, token).query(&params).send().await?;
    let with_token = crate::token_for(&url, token).is_some();
    let mut model: ApiModel = check_with(response, Some(repo), with_token).await?.json().await?;
    let siblings = std::mem::take(&mut model.siblings);
    let summary = model.into_summary();
    let variants = group_variants(&siblings);
    let projector = pick_projector(&siblings);

    // Every quantization shares the same shape: read the smallest header that
    // describes a model (a repo may also hold adapters with a model-like name).
    // A gated repository still shows its page: only the header stays unknown.
    let mut meta = None;
    for file in variants.iter().filter_map(|v| v.files.first()).take(3) {
        match fetch_meta(client, repo, &file.path, token).await {
            Ok(m) if m.block_count.is_some() && m.kind.as_deref() != Some("adapter") && !is_drafter(&m) => {
                meta = Some(m);
                break;
            }
            // Every file of the repo answers the same: no use asking again.
            Err(Error::Gated { .. } | Error::InvalidToken) => break,
            _ => {}
        }
    }
    Ok(ModelDetail { summary, variants, meta, projector })
}

/// Reads the GGUF header with a range request: half a megabyte instead of gigabytes.
async fn fetch_meta(client: &reqwest::Client, repo: &str, path: &str, token: Option<&str>) -> Result<GgufMeta> {
    const HEAD: usize = 512 * 1024;
    let url = file_url(repo, path);
    let with_token = crate::token_for(&url, token).is_some();
    let response =
        authorize(client.get(&url), &url, token).header(RANGE, format!("bytes=0-{}", HEAD - 1)).send().await?;
    let mut response = check_with(response, Some(repo), with_token).await?;
    let mut bytes = Vec::with_capacity(HEAD);
    // A server that ignores the range sends the whole file: stop reading early.
    while bytes.len() < HEAD
        && let Some(chunk) = response.chunk().await?
    {
        bytes.extend_from_slice(&chunk);
    }
    parse_metadata(&bytes).map_err(Error::Gguf)
}

/// Files that ship next to the model but are not a model to load.
fn is_auxiliary(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let file = lower.rsplit('/').next().unwrap_or(&lower);
    is_drafter_file(path) || ["mmproj", "imatrix", "lora", "adapter"].iter().any(|w| file.contains(w))
}

/// The projector to download, when the repository has some: they differ by their precision
/// only. Q8 sees as well as the full one at half the size; F16 is what most have.
fn pick_projector(siblings: &[ApiSibling]) -> Option<RemoteFile> {
    const PREFERRED: [&str; 3] = ["q8_0", "f16", "bf16"];
    let rank = |path: &str| {
        let label = quant_label(path.rsplit('/').next().unwrap_or(path)).to_ascii_lowercase();
        PREFERRED.iter().position(|quant| *quant == label).unwrap_or(PREFERRED.len())
    };
    siblings
        .iter()
        .filter(|s| {
            let file = s.rfilename.rsplit('/').next().unwrap_or(&s.rfilename).to_ascii_lowercase();
            file.contains("mmproj") && file.ends_with(".gguf")
        })
        .min_by_key(|s| (rank(&s.rfilename), s.size))
        .map(remote_file)
}

fn remote_file(sibling: &ApiSibling) -> RemoteFile {
    RemoteFile {
        path: sibling.rfilename.clone(),
        size: sibling.size.unwrap_or(0),
        sha256: sibling.lfs.as_ref().and_then(|lfs| lfs.sha256.clone()),
    }
}

/// The small "drafter" models of speculative decoding (draft, MTP, DFlash, EAGLE…):
/// shipped next to the model, they are not a model to chat with.
pub(crate) fn is_drafter_file(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let file = lower.rsplit('/').next().unwrap_or(&lower);
    let mut tokens = file.trim_end_matches(".gguf").split(['-', '_', '.']);
    lower.split('/').next() == Some("mtp")
        || ["draft", "dflash", "dspark", "eagle", "medusa"].iter().any(|w| file.contains(w))
        || tokens.any(|t| t == "mtp")
}

/// Architectures of speculative-decoding drafters: their header says nothing about the model.
fn is_drafter(meta: &GgufMeta) -> bool {
    meta.architecture.as_deref().is_some_and(|a| {
        let a = a.to_ascii_lowercase();
        ["dflash", "dspark", "eagle", "medusa", "mtp"].iter().any(|d| a.starts_with(d))
    })
}

/// Groups GGUF files into variants: split parts join their first part.
pub(crate) fn group_variants(siblings: &[ApiSibling]) -> Vec<Variant> {
    let mut groups: BTreeMap<String, Vec<RemoteFile>> = BTreeMap::new();
    for s in siblings.iter().filter(|s| s.rfilename.ends_with(".gguf") && !is_auxiliary(&s.rfilename)) {
        let stem = s.rfilename.trim_end_matches(".gguf");
        groups.entry(strip_split_suffix(stem).to_owned()).or_default().push(remote_file(s));
    }

    let mut variants: Vec<Variant> = groups
        .into_iter()
        .map(|(key, mut files)| {
            files.sort_by_key(|f| split_part(f.path.trim_end_matches(".gguf")).unwrap_or(0));
            let file_name = key.rsplit('/').next().unwrap_or(&key);
            Variant {
                quant: quant_label(&format!("{file_name}.gguf")),
                size: files.iter().map(|f| f.size).sum(),
                files,
            }
        })
        .collect();

    // Two groups with the same label (several models in one repo): use their
    // file name, or their full path if the names also collide.
    for strip_dirs in [true, false] {
        let mut seen = BTreeMap::new();
        for v in &variants {
            *seen.entry(v.quant.clone()).or_insert(0) += 1;
        }
        for v in &mut variants {
            if seen[&v.quant] > 1 {
                let path = &v.files[0].path;
                let name = if strip_dirs { path.rsplit('/').next().unwrap_or(path) } else { path };
                v.quant = strip_split_suffix(name.trim_end_matches(".gguf")).to_owned();
            }
        }
    }
    variants.sort_by_key(|v| v.size);
    variants
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sibling(path: &str, size: u64) -> ApiSibling {
        ApiSibling { rfilename: path.into(), size: Some(size), lfs: None }
    }

    #[test]
    fn groups_split_files_and_skips_auxiliary_ones() {
        let files = [
            sibling("README.md", 1),
            sibling("Q8_0/Qwen-Q8_0-00002-of-00002.gguf", 20),
            sibling("Q8_0/Qwen-Q8_0-00001-of-00002.gguf", 30),
            sibling("Qwen-Q4_K_M.gguf", 25),
            sibling("mmproj-F16.gguf", 2),
            sibling("MTP/mtp-Qwen-Q8_0.gguf", 3),
            sibling("MTP/dflash-Qwen-Q4_K_M.gguf", 1),
            sibling("Qwen-Repair-LoRA.gguf", 1),
            sibling("DeepSeek-V4.1-Flash-DSpark.gguf", 8),
            sibling("Qwen-mtp-Q8_0.gguf", 3),
        ];
        let variants = group_variants(&files);
        let summary: Vec<_> = variants.iter().map(|v| (v.quant.as_str(), v.size, v.files.len())).collect();
        assert_eq!(summary, [("Q4_K_M", 25, 1), ("Q8_0", 50, 2)]);
        assert!(variants[1].files[0].path.contains("00001-of"));
    }

    #[test]
    fn picks_the_file_that_lets_the_model_see() {
        let pick = |names: &[&str]| {
            let files: Vec<_> = names.iter().map(|name| sibling(name, 5)).collect();
            pick_projector(&files).map(|file| file.path)
        };
        assert_eq!(pick(&["mmproj-BF16.gguf", "mmproj-F16.gguf", "mmproj-F32.gguf", "a-Q8_0.gguf"]).unwrap(), "mmproj-F16.gguf");
        assert_eq!(pick(&["m/Qwen.mmproj-f16.gguf", "m/Qwen.mmproj-Q8_0.gguf"]).unwrap(), "m/Qwen.mmproj-Q8_0.gguf");
        assert_eq!(pick(&["mmproj-model.gguf"]).unwrap(), "mmproj-model.gguf");
        assert_eq!(pick(&["mmproj-Muse-30B-BF16.gguf", "mmproj-Muse-30B-Q4_K_M.gguf"]).unwrap(), "mmproj-Muse-30B-BF16.gguf");
        assert_eq!(pick(&["a-Q8_0.gguf", "mmproj.md"]), None);
    }

    #[test]
    fn drafter_headers_do_not_describe_the_model() {
        let meta = |arch: &str| GgufMeta { architecture: Some(arch.into()), ..GgufMeta::default() };
        assert!(is_drafter(&meta("dflash")));
        assert!(is_drafter(&meta("eagle3")));
        assert!(!is_drafter(&meta("qwen3moe")));
        assert!(!is_drafter(&GgufMeta::default()));
    }

    #[test]
    fn disambiguates_identical_labels() {
        let files = [sibling("a-7b-Q4_K_M.gguf", 1), sibling("b-7b-Q4_K_M.gguf", 2)];
        let labels: Vec<_> = group_variants(&files).into_iter().map(|v| v.quant).collect();
        assert_eq!(labels, ["a-7b-Q4_K_M", "b-7b-Q4_K_M"]);

        let same_names = [sibling("x/m-Q4_K_M.gguf", 1), sibling("y/m-Q4_K_M.gguf", 2)];
        let labels: Vec<_> = group_variants(&same_names).into_iter().map(|v| v.quant).collect();
        assert_eq!(labels, ["x/m-Q4_K_M", "y/m-Q4_K_M"]);
    }

    #[test]
    fn builds_encoded_file_urls() {
        assert_eq!(
            file_url("org/repo", "Q8_0/model Q8.gguf"),
            "https://huggingface.co/org/repo/resolve/main/Q8_0/model%20Q8.gguf"
        );
    }
}
