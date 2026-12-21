//! `manifest.json`: what the pipeline published last, and how to check it.

use lampix_i18n::tr;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{Error, Result, SCHEMA};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub schema: u32,
    /// The day the data was built, such as "2026-12-21"; newer versions sort after.
    pub version: String,
    /// RFC 3339.
    #[serde(default)]
    pub generated_at: String,
    #[serde(default)]
    pub files: ManifestFiles,
    #[serde(default)]
    pub sources: Vec<SourceInfo>,
}

/// The files of one publication. A newer pipeline may add others: they are ignored.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestFiles {
    #[serde(default)]
    pub versions: Option<FileEntry>,
    #[serde(default)]
    pub catalog: Option<FileEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    /// Relative to the manifest, such as "versions-2026-12-21.json".
    pub path: String,
    /// Of the file as served, hex.
    pub sha256: String,
    /// Bytes, as served.
    pub size: u64,
}

/// Where the data comes from, credited in Settings with its license.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceInfo {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub license: Option<String>,
    /// How many items (products, models…) come from it.
    #[serde(default)]
    pub items: Option<u64>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

/// Reads a manifest. The schema is checked first, so a newer format says "update
/// Djinio" rather than a parse error.
pub(crate) fn parse(bytes: &[u8]) -> Result<Manifest> {
    let invalid = |reason: String| Error::Invalid { what: "manifest", reason };
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| invalid(e.to_string()))?;
    check_schema(&value, "manifest")?;
    let manifest: Manifest = serde_json::from_value(value).map_err(|e| invalid(e.to_string()))?;
    if !is_version(&manifest.version) {
        let version = &manifest.version;
        return Err(invalid(tr!(
            "unexpected version \"{version}\"",
            "version inattendue « {version} »",
            "versión inesperada «{version}»",
        )));
    }
    for entry in [&manifest.files.versions, &manifest.files.catalog].into_iter().flatten() {
        if !is_sha256(&entry.sha256) {
            let path = &entry.path;
            return Err(invalid(tr!(
                "\"{path}\" has no valid SHA-256",
                "« {path} » n'a pas de SHA-256 valide",
                "«{path}» no tiene un SHA-256 válido",
            )));
        }
    }
    Ok(manifest)
}

/// `schema` must be the one this version reads, in any file the pipeline publishes.
pub(crate) fn check_schema(value: &serde_json::Value, what: &'static str) -> Result<()> {
    match value.get("schema").and_then(serde_json::Value::as_u64) {
        Some(found) if found == u64::from(SCHEMA) => Ok(()),
        Some(found) => Err(Error::Schema { found: u32::try_from(found).unwrap_or(u32::MAX) }),
        None => Err(Error::Invalid {
            what,
            reason: tr!("no \"schema\" field", "pas de champ « schema »", "sin campo «schema»"),
        }),
    }
}

/// The address of a file the manifest lists. The path must stay below the base
/// address: a plain file name, never an absolute address, `..` or a query.
pub(crate) fn file_url(base: &Url, path: &str, what: &'static str) -> Result<Url> {
    let valid = !path.is_empty()
        && path.len() <= 200
        && path.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        });
    let url = valid.then(|| base.join(path).ok()).flatten().filter(|url| url.as_str().starts_with(base.as_str()));
    url.ok_or_else(|| Error::Invalid {
        what,
        reason: tr!(
            "the manifest points to \"{path}\", outside the data folder",
            "le manifeste pointe vers « {path} », hors du dossier des données",
            "el manifiesto apunta a «{path}», fuera de la carpeta de datos",
        ),
    })
}

/// Versions also name local files: letters, digits, dots, dashes and underscores only.
pub(crate) fn is_version(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= 64
        && !version.starts_with('.')
        && version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

fn is_sha256(hex: &str) -> bool {
    let hex = hex.trim();
    hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "aa0a6fd1ad2b2d9d6e04b6c5c1b7d1d9b0b3b4e4b5b6b7b8b9babbbcbdbebfc0";

    fn manifest(schema: u32, version: &str, path: &str) -> String {
        format!(
            r#"{{ "schema": {schema}, "version": "{version}", "generatedAt": "2026-12-21T03:41:12Z",
                 "files": {{ "versions": {{ "path": "{path}", "sha256": "{SHA}", "size": 123 }},
                             "future": {{ "path": "x.bin", "sha256": "{SHA}", "size": 1 }} }},
                 "sources": [ {{ "id": "endoflife", "name": "endoflife.date", "url": "https://endoflife.date",
                                 "license": "MIT", "items": 412, "updatedAt": "2026-12-21T03:00:00Z" }} ],
                 "extra": true }}"#
        )
    }

    #[test]
    fn reads_the_contract_and_ignores_what_it_does_not_know() {
        let m = parse(manifest(1, "2026-12-21", "versions-2026-12-21.json").as_bytes()).unwrap();
        assert_eq!(m.version, "2026-12-21");
        assert_eq!(m.files.versions.as_ref().unwrap().size, 123);
        assert!(m.files.catalog.is_none());
        assert_eq!(m.sources[0].license.as_deref(), Some("MIT"));
        assert_eq!(m.sources[0].items, Some(412));
    }

    #[test]
    fn a_newer_schema_asks_for_an_update() {
        let error = parse(manifest(2, "2026-12-21", "v.json").as_bytes()).unwrap_err();
        assert!(matches!(error, Error::Schema { found: 2 }), "{error:?}");
        assert!(error.to_string().contains("update Djinio"), "{error}");
        assert!(matches!(parse(b"{\"version\": \"x\"}"), Err(Error::Invalid { .. })));
        assert!(matches!(parse(b"not json"), Err(Error::Invalid { .. })));
    }

    #[test]
    fn versions_and_hashes_must_be_well_formed() {
        assert!(parse(manifest(1, "../../etc", "v.json").as_bytes()).is_err());
        let bad_hash = manifest(1, "2026-12-21", "v.json").replace(SHA, "nothex");
        assert!(parse(bad_hash.as_bytes()).is_err());
    }

    #[test]
    fn file_paths_stay_below_the_base_address() {
        let base = Url::parse("https://example.org/LampixIA/data/v1/").unwrap();
        let ok = file_url(&base, "versions-2026-12-21.json", "versions").unwrap();
        assert_eq!(ok.as_str(), "https://example.org/LampixIA/data/v1/versions-2026-12-21.json");
        assert!(file_url(&base, "2026/catalog.json", "catalog").is_ok());
        for bad in ["../secret.json", "/etc/passwd", "https://evil.example/x.json", "a/../../b.json", "x.json?y=1", "", "a//b.json", "%2e%2e/x"] {
            assert!(file_url(&base, bad, "versions").is_err(), "{bad}");
        }
    }
}
