//! The curated catalog: open-weight GGUF models the project recommends, with the
//! shape and files the hub needs to say whether they run here, without asking
//! Hugging Face.

use std::sync::Arc;

use lampix_hub::{GgufMeta, ModelSummary, Variant};
use serde::{Deserialize, Serialize};

use crate::{Error, Result, manifest::check_schema};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    pub schema: u32,
    #[serde(default)]
    pub generated_at: String,
    pub models: Vec<CatalogModel>,
}

impl Catalog {
    /// The entry for a repository, in any case.
    pub fn model(&self, repo: &str) -> Option<&CatalogModel> {
        self.models.iter().find(|m| m.id.eq_ignore_ascii_case(repo))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogModel {
    /// The Hugging Face repository, such as "unsloth/Qwen3-8B-GGUF".
    pub id: String,
    #[serde(default)]
    pub family: Option<String>,
    pub summary: ModelSummary,
    /// Smallest first, as the hub lists them.
    #[serde(default)]
    pub variants: Vec<Variant>,
    #[serde(default)]
    pub meta: Option<GgufMeta>,
    #[serde(default)]
    pub capabilities: Capabilities,
    /// "general", "coding"…
    #[serde(default)]
    pub uses: Vec<String>,
    /// Why it is in the catalog, in a sentence (English).
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub license: Option<CatalogLicense>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Capabilities {
    /// Calls tools: needed for web search and the file tools.
    pub tools: bool,
    pub vision: bool,
    pub reasoning: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogLicense {
    /// SPDX-like id, such as "apache-2.0".
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    /// An open license (OSI-approved or equivalent); `false` for restricted ones.
    #[serde(default)]
    pub open: bool,
}

/// The catalog kept on disk, and the SHA-256 of its file (to skip downloading the same one).
pub(crate) struct Cached {
    pub sha256: String,
    pub catalog: Arc<Catalog>,
}

/// Reads a catalog, schema first. Entries that aren't a model (no id) are dropped.
pub(crate) fn parse(bytes: &[u8]) -> Result<Catalog> {
    let invalid = |reason: String| Error::Invalid { what: "catalog", reason };
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| invalid(e.to_string()))?;
    check_schema(&value, "catalog")?;
    let mut catalog: Catalog = serde_json::from_value(value).map_err(|e| invalid(e.to_string()))?;
    catalog.models.retain(|m| !m.id.trim().is_empty());
    Ok(catalog)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil;

    #[test]
    fn reads_the_contract() {
        let catalog = parse(testutil::catalog_json().as_bytes()).unwrap();
        let qwen = catalog.model("UNSLOTH/qwen3-8b-gguf").unwrap();
        assert_eq!(qwen.summary.name, "Qwen3-8B-GGUF");
        assert_eq!(qwen.variants[0].quant, "Q4_K_M");
        assert_eq!(qwen.variants[0].files[0].sha256.as_deref(), Some("ab".repeat(32).as_str()));
        assert_eq!(qwen.meta.as_ref().unwrap().block_count, Some(36));
        assert!(qwen.capabilities.tools && qwen.capabilities.reasoning && !qwen.capabilities.vision);
        assert_eq!(qwen.uses, ["general", "coding"]);
        assert!(qwen.license.as_ref().unwrap().open);
        // A model listed with only its summary still reads.
        let tiny = catalog.model("org/Tiny-GGUF").unwrap();
        assert!(tiny.variants.is_empty() && tiny.meta.is_none() && !tiny.capabilities.tools);
    }

    #[test]
    fn refuses_other_schemas() {
        assert!(matches!(parse(br#"{"schema": 3, "models": []}"#), Err(Error::Schema { found: 3 })));
        assert!(matches!(parse(b"[]"), Err(Error::Invalid { what: "catalog", .. })));
    }
}
