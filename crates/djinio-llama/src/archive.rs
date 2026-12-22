//! Safe extraction of the llama.cpp archives (.zip on Windows, .tar.gz elsewhere).
//! An entry that would land outside the destination is an error, not a skip:
//! such an archive is not one llama.cpp published.

use std::{
    fs::{self, File},
    io::{self, BufReader},
    path::{Component, Path, PathBuf},
};

use djinio_core::Cancel;

use djinio_i18n::tr;

use crate::{Error, Result, creating, io_err, reading};

pub(crate) fn extract(archive: &Path, dest: &Path, cancel: &Cancel) -> Result<()> {
    fs::create_dir_all(dest).map_err(io_err(creating(dest)))?;
    let name = archive.file_name().unwrap_or_default().to_string_lossy();
    if name.ends_with(".zip") {
        extract_zip(archive, dest, cancel)
    } else if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        extract_tar_gz(archive, dest, cancel)
    } else {
        Err(Error::Archive(tr!("unknown format: {name}", "format inconnu : {name}", "formato desconocido: {name}")))
    }
}

fn extract_zip(archive: &Path, dest: &Path, cancel: &Cancel) -> Result<()> {
    let file = File::open(archive).map_err(io_err(opening()))?;
    let mut zip = zip::ZipArchive::new(BufReader::new(file)).map_err(|e| Error::Archive(e.to_string()))?;
    for index in 0..zip.len() {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let mut entry = zip.by_index(index).map_err(|e| Error::Archive(e.to_string()))?;
        let Some(relative) = entry.enclosed_name() else {
            return Err(Error::Archive(refused_path(&format!("{:?}", entry.name()))));
        };
        if entry.is_symlink() {
            let link = relative.display();
            return Err(Error::Archive(tr!(
                "symbolic link refused: {link}",
                "lien symbolique refusé : {link}",
                "enlace simbólico rechazado: {link}",
            )));
        }
        let target = dest.join(&relative);
        if entry.is_dir() {
            fs::create_dir_all(&target).map_err(io_err(creating(&target)))?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(io_err(creating(parent)))?;
        }
        let mut out = File::create(&target).map_err(io_err(crate::writing(&target.display().to_string())))?;
        io::copy(&mut entry, &mut out).map_err(io_err(extracting(&relative)))?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&target, fs::Permissions::from_mode(mode & 0o777));
        }
    }
    Ok(())
}

fn extract_tar_gz(archive: &Path, dest: &Path, cancel: &Cancel) -> Result<()> {
    let file = File::open(archive).map_err(io_err(opening()))?;
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(BufReader::new(file)));
    tar.set_overwrite(true);
    let entries = tar.entries().map_err(|e| Error::Archive(e.to_string()))?;
    for entry in entries {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let mut entry = entry.map_err(|e| Error::Archive(e.to_string()))?;
        let path = entry.path().map_err(|e| Error::Archive(e.to_string()))?.into_owned();
        if !is_enclosed(&path) {
            return Err(Error::Archive(refused_path(&path.display().to_string())));
        }
        // `unpack_in` also refuses to write through a symlink that leaves `dest`.
        let inside = entry.unpack_in(dest).map_err(io_err(extracting(&path)))?;
        if !inside {
            return Err(Error::Archive(refused_path(&path.display().to_string())));
        }
    }
    Ok(())
}

fn opening() -> String {
    tr!("opening the archive", "ouverture de l'archive", "al abrir el archivo comprimido")
}

fn extracting(path: &Path) -> String {
    let path = path.display();
    tr!("extracting {path}", "extraction de {path}", "al extraer {path}")
}

fn refused_path(path: &str) -> String {
    tr!(
        "path refused in the archive: {path}",
        "chemin refusé dans l'archive : {path}",
        "ruta rechazada en el archivo comprimido: {path}",
    )
}

fn is_enclosed(path: &Path) -> bool {
    path.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

/// The folder holding the archive's files: its single top folder if it has one
/// (`llama-b13549/…` in the Linux and macOS archives), else `dir` itself.
pub(crate) fn content_root(dir: &Path) -> Result<PathBuf> {
    let entries: Vec<_> = fs::read_dir(dir)
        .map_err(io_err(reading(dir)))?
        .collect::<io::Result<_>>()
        .map_err(io_err(reading(dir)))?;
    match entries.as_slice() {
        [only] if only.file_type().is_ok_and(|t| t.is_dir()) => Ok(only.path()),
        _ => Ok(dir.to_path_buf()),
    }
}

/// Moves everything in `from` into `into` (same volume), replacing files.
pub(crate) fn merge_into(from: &Path, into: &Path) -> Result<()> {
    fs::create_dir_all(into).map_err(io_err(creating(into)))?;
    for entry in fs::read_dir(from).map_err(io_err(reading(from)))? {
        let entry = entry.map_err(io_err(reading(from)))?;
        let target = into.join(entry.file_name());
        let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
        if is_dir && target.is_dir() {
            merge_into(&entry.path(), &target)?;
            continue;
        }
        if target.is_dir() {
            let path = target.display();
            fs::remove_dir_all(&target).map_err(io_err(tr!(
                "replacing {path}",
                "remplacement de {path}",
                "al reemplazar {path}",
            )))?;
        }
        let path = target.display();
        fs::rename(entry.path(), &target).map_err(io_err(tr!(
            "moving to {path}",
            "déplacement vers {path}",
            "al mover a {path}",
        )))?;
    }
    Ok(())
}

/// First file named `name` under `dir`, shallowest first.
pub(crate) fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    let mut queue = vec![dir.to_path_buf()];
    while !queue.is_empty() {
        let mut next = Vec::new();
        for folder in queue {
            let Ok(entries) = fs::read_dir(&folder) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                match entry.file_type() {
                    Ok(t) if t.is_dir() => next.push(path),
                    Ok(_) if entry.file_name() == name => return Some(path),
                    _ => {}
                }
            }
        }
        next.sort();
        queue = next;
    }
    None
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::testutil::temp_dir;

    fn write_zip(path: &Path, files: &[(&str, &[u8])]) {
        let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        for (name, data) in files {
            zip.start_file(*name, options).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }

    /// Writes raw tar headers so a test can include names `tar::Builder` refuses (`../x`).
    fn write_tar_gz(path: &Path, files: &[(&str, &[u8])]) {
        let mut raw = Vec::new();
        for (name, data) in files {
            let mut header = [0u8; 512];
            header[..name.len()].copy_from_slice(name.as_bytes());
            header[100..107].copy_from_slice(b"0000644");
            header[108..115].copy_from_slice(b"0000000");
            header[116..123].copy_from_slice(b"0000000");
            header[124..135].copy_from_slice(format!("{:011o}", data.len()).as_bytes());
            header[136..147].copy_from_slice(b"00000000000");
            header[156] = b'0';
            header[257..263].copy_from_slice(b"ustar\0");
            header[263..265].copy_from_slice(b"00");
            header[148..156].copy_from_slice(b"        ");
            let sum: u32 = header.iter().map(|b| u32::from(*b)).sum();
            header[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
            raw.extend_from_slice(&header);
            raw.extend_from_slice(data);
            raw.resize(raw.len().div_ceil(512) * 512, 0);
        }
        raw.extend_from_slice(&[0u8; 1024]);
        let mut gz = flate2::write::GzEncoder::new(File::create(path).unwrap(), flate2::Compression::fast());
        gz.write_all(&raw).unwrap();
        gz.finish().unwrap();
    }

    #[test]
    fn extracts_zip_and_tar_and_finds_the_top_folder() {
        let dir = temp_dir("archive-ok");
        let zip = dir.join("flat.zip");
        write_zip(&zip, &[("llama-server.exe", b"exe"), ("ggml.dll", b"dll")]);
        let out = dir.join("zip");
        extract(&zip, &out, &Cancel::default()).unwrap();
        assert_eq!(fs::read(out.join("llama-server.exe")).unwrap(), b"exe");
        assert_eq!(content_root(&out).unwrap(), out);

        let tgz = dir.join("nested.tar.gz");
        write_tar_gz(&tgz, &[("llama-b1/llama-server", b"bin"), ("llama-b1/libggml.so", b"so")]);
        let out = dir.join("tar");
        extract(&tgz, &out, &Cancel::default()).unwrap();
        let root = content_root(&out).unwrap();
        assert_eq!(root, out.join("llama-b1"));
        assert_eq!(find_file(&out, "llama-server"), Some(out.join("llama-b1").join("llama-server")));

        let merged = dir.join("merged");
        merge_into(&root, &merged).unwrap();
        assert_eq!(fs::read(merged.join("libggml.so")).unwrap(), b"so");
    }

    #[test]
    fn rejects_entries_outside_the_destination() {
        let dir = temp_dir("archive-evil");
        let zip = dir.join("evil.zip");
        write_zip(&zip, &[("ok.txt", b"ok"), ("../evil.txt", b"evil")]);
        let out = dir.join("zip");
        let error = extract(&zip, &out, &Cancel::default()).unwrap_err();
        assert!(matches!(error, Error::Archive(_)), "{error}");
        assert!(!dir.join("evil.txt").exists());

        let tgz = dir.join("evil.tar.gz");
        write_tar_gz(&tgz, &[("../evil.txt", b"evil")]);
        let out = dir.join("tar");
        let error = extract(&tgz, &out, &Cancel::default()).unwrap_err();
        assert!(matches!(error, Error::Archive(_)), "{error}");
        assert!(!dir.join("evil.txt").exists());
    }

    #[test]
    fn extraction_stops_when_cancelled() {
        let dir = temp_dir("archive-cancel");
        let zip = dir.join("a.zip");
        write_zip(&zip, &[("a", b"a")]);
        let cancel = Cancel::default();
        cancel.cancel();
        assert!(matches!(extract(&zip, &dir.join("out"), &cancel), Err(Error::Cancelled)));
    }
}
