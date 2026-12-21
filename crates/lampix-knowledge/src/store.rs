//! The files on disk, in the app's `knowledge` folder:
//!
//! - `versions-<version>.json`: the versions file, exactly as downloaded and verified;
//! - `installed.json`: which one is in use, with its SHA-256 and sources;
//! - `catalog.json`: the last catalog downloaded.
//!
//! Every file is written next to its final name and renamed over it, so a crash or a
//! full disk leaves the previous file whole. `installed.json` changes last: until it
//! does, the previous versions file stays the one in use.

use std::{
    fs,
    io::Write as _,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    Error, Installed, Manifest, Result, SourceInfo,
    catalog::{self, Cached},
    fetch::sha256_hex,
    io_err,
    manifest::is_version,
    versions::{self, Index},
};

const INSTALLED: &str = "installed.json";
const CATALOG: &str = "catalog.json";
const TMP: &str = ".tmp";

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstalledFile {
    version: String,
    #[serde(default)]
    generated_at: String,
    /// `versions-<version>.json`, in the same folder.
    file: String,
    sha256: String,
    #[serde(default)]
    sources: Vec<SourceInfo>,
    #[serde(default)]
    installed_at: u64,
}

fn versions_name(version: &str) -> String {
    format!("versions-{version}.json")
}

/// The versions file in use, checked again: a file damaged on disk is not used.
pub(crate) fn load_installed(dir: &Path) -> Result<Option<(Installed, Index)>> {
    let pointer = dir.join(INSTALLED);
    let text = match fs::read(&pointer) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io_err(&pointer)(error)),
    };
    let invalid = |reason: String| Error::Invalid { what: "versions", reason };
    let record: InstalledFile = serde_json::from_slice(&text).map_err(|e| invalid(e.to_string()))?;
    if !is_version(&record.version) || record.file != versions_name(&record.version) {
        return Err(invalid(format!("unexpected file name {:?}", record.file)));
    }
    let path = dir.join(&record.file);
    let bytes = fs::read(&path).map_err(io_err(&path))?;
    if !sha256_hex(&bytes).eq_ignore_ascii_case(&record.sha256) {
        return Err(Error::Integrity { what: "versions" });
    }
    let data = Index::new(versions::parse(&bytes)?);
    let info = Installed {
        version: record.version,
        generated_at: record.generated_at,
        installed_at: record.installed_at,
        size: bytes.len() as u64,
        products: data.len(),
        sources: record.sources,
    };
    Ok(Some((info, data)))
}

/// Writes a verified versions file and makes it the one in use.
pub(crate) fn put_versions(dir: &Path, manifest: &Manifest, bytes: &[u8], products: usize) -> Result<Installed> {
    fs::create_dir_all(dir).map_err(io_err(dir))?;
    let file = versions_name(&manifest.version);
    write_atomic(&dir.join(&file), bytes)?;
    let record = InstalledFile {
        version: manifest.version.clone(),
        generated_at: manifest.generated_at.clone(),
        file,
        sha256: sha256_hex(bytes),
        sources: manifest.sources.clone(),
        installed_at: lampix_core::now_ms(),
    };
    let text = serde_json::to_vec_pretty(&record).expect("plain data serializes");
    write_atomic(&dir.join(INSTALLED), &text)?;
    Ok(Installed {
        version: record.version,
        generated_at: record.generated_at,
        installed_at: record.installed_at,
        size: bytes.len() as u64,
        products,
        sources: record.sources,
    })
}

/// Removes the versions file: the pointer first, so nothing points to a missing file.
pub(crate) fn remove_versions(dir: &Path) -> Result<()> {
    let pointer = dir.join(INSTALLED);
    match fs::remove_file(&pointer) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(io_err(&pointer)(error)),
    }
    clean(dir, None);
    Ok(())
}

/// Deletes versions files other than `keep`'s and unfinished writes. Only the
/// names this module writes are touched. Failures wait for the next start.
pub(crate) fn clean(dir: &Path, keep: Option<&str>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let keep = keep.map(versions_name);
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let ours = name.starts_with("versions-") && (name.ends_with(".json") || name.ends_with(".json.tmp"))
            || name == format!("{INSTALLED}{TMP}")
            || name == format!("{CATALOG}{TMP}");
        if ours && keep.as_deref() != Some(name.as_str()) && let Err(error) = fs::remove_file(entry.path()) {
            eprintln!("lampix: couldn't remove {}: {error}", entry.path().display());
        }
    }
}

/// The catalog downloaded last, if any.
pub(crate) fn load_catalog(dir: &Path) -> Result<Option<Cached>> {
    let path = dir.join(CATALOG);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io_err(&path)(error)),
    };
    let catalog = catalog::parse(&bytes)?;
    Ok(Some(Cached { sha256: sha256_hex(&bytes), catalog: catalog.into() }))
}

pub(crate) fn put_catalog(dir: &Path, bytes: &[u8]) -> Result<()> {
    fs::create_dir_all(dir).map_err(io_err(dir))?;
    write_atomic(&dir.join(CATALOG), bytes)
}

/// Writes `<path>.tmp`, flushes it to the disk, then renames it over `path`.
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(TMP);
    let tmp = PathBuf::from(tmp);
    let written = (|| {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    written.map_err(|error| {
        let _ = fs::remove_file(&tmp);
        io_err(path)(error)
    })
}
