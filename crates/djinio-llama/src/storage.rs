//! The room models take: the space check before a download, the downloads left
//! unfinished, and moving the models folder to another drive.

use std::{
    cmp::Reverse,
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

use djinio_core::{Cancel, Progress};
use djinio_i18n::tr;
use serde::Serialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{
    Error, Library, Result, creating,
    download::{Meter, part_path},
    io_err,
    library::{check_id, manifest_path},
    reading,
};

/// Kept free on the drive after a download or a move, so the system and the other
/// programs keep working (Windows struggles on a full system drive).
pub const RESERVE: u64 = 2 << 30;

/// Suffix of a folder being copied by a move: renamed to its real name once complete.
const MOVING: &str = ".moving";
/// Written in a model's folder when its download starts, removed once `djinio.json` is
/// there: it tells a download of ours from any other folder.
pub(crate) const MARKER: &str = ".djinio-download";
pub(crate) const MARKER_TEXT: &str = "Djinio is downloading a model into this folder.\n";
const CHUNK: usize = 4 << 20;

/// A folder a download left unfinished: no manifest yet, only `.part` files and the
/// files already verified. The download running now, if any, is one of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Unfinished {
    pub id: String,
    /// Bytes on disk.
    pub size: u64,
    /// Last write, in ms.
    pub modified_at: u64,
}

/// What is left to download: the files not there yet, minus what their `.part` holds.
pub(crate) fn left_to_download(targets: &[PathBuf], sizes: &[u64]) -> u64 {
    targets
        .iter()
        .zip(sizes)
        .map(|(target, &size)| {
            if std::fs::metadata(target).is_ok_and(|m| m.is_file() && m.len() == size) {
                return 0;
            }
            let have = std::fs::metadata(part_path(target)).map_or(0, |m| m.len());
            size.saturating_sub(have)
        })
        .sum()
}

/// Fails with `Error::NoSpace` when the drive holding `folder` can't take `bytes` more
/// and still keep `RESERVE` free. A drive that can't be read is no reason to refuse.
pub(crate) fn ensure_space(folder: &Path, bytes: u64) -> Result<()> {
    if bytes == 0 {
        return Ok(());
    }
    verdict(folder, bytes, djinio_hardware::disk_space(folder))
}

fn verdict(folder: &Path, bytes: u64, space: Option<djinio_hardware::DiskSpace>) -> Result<()> {
    match space {
        Some(space) if space.available < bytes.saturating_add(RESERVE) => Err(Error::NoSpace {
            folder: folder.to_path_buf(),
            drive: space.mount,
            needed: bytes,
            available: space.available,
        }),
        _ => Ok(()),
    }
}

impl Library {
    /// The folders of `root` that Djinio made, by name. The user may keep the models
    /// in a folder of theirs: whatever else is in it is never listed, moved or deleted.
    fn own_folders(&self, root: &Path) -> Result<Vec<OsString>> {
        let entries = match std::fs::read_dir(root) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound || !connected(root) => return Ok(Vec::new()),
            Err(e) => return Err(io_err(reading(root))(e)),
        };
        Ok(entries
            .flatten()
            // Not links: what they lead to is elsewhere, and not ours.
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter(|e| self.is_ours(&e.path()))
            .map(|e| e.file_name())
            .collect())
    }

    /// Whether Djinio made this folder: a model, a download it started, or a copy its
    /// move left. Without the marker (downloads started before 0.1.5), the name must be
    /// one it gives, and the folder hold a manifest or a `.gguf.part`, or no file at all.
    pub(crate) fn is_ours(&self, dir: &Path) -> bool {
        if dir.join(MARKER).is_file() || self.load(dir).is_some() {
            return true;
        }
        let Some(name) = dir.file_name().and_then(|name| name.to_str()) else { return false };
        if let Some(name) = name.strip_suffix(MOVING) {
            return named_like_a_model(name);
        }
        named_like_a_model(name) && (manifest_path(dir).is_file() || only_a_download(dir))
    }

    /// Whether `folder` holds anything that isn't a model of Djinio's: the models then
    /// get a folder of their own inside it. What can't be read counts as someone's files.
    pub fn holds_other_files(&self, folder: &Path) -> bool {
        match std::fs::read_dir(folder) {
            Ok(entries) => entries.into_iter().any(|entry| {
                !entry.is_ok_and(|e| e.file_type().is_ok_and(|t| t.is_dir()) && self.is_ours(&e.path()))
            }),
            Err(e) => e.kind() != std::io::ErrorKind::NotFound,
        }
    }

    /// Whether the drive of the models folder is there. A folder that doesn't exist yet
    /// on a drive that does is fine: the first download makes it.
    pub fn connected(&self) -> bool {
        connected(&self.root())
    }

    /// The folders downloads left unfinished, largest first.
    pub fn unfinished(&self) -> Result<Vec<Unfinished>> {
        let root = self.root();
        let mut list: Vec<Unfinished> = self
            .own_folders(&root)?
            .into_iter()
            .filter(|name| self.load(&root.join(name)).is_none())
            .map(|name| {
                let (size, modified_at) = usage(&root.join(&name));
                Unfinished { id: name.to_string_lossy().into_owned(), size, modified_at }
            })
            .collect();
        list.sort_by_key(|u| Reverse(u.size));
        Ok(list)
    }

    /// Moves every model, finished or not, from the models folder to `to`, then keeps
    /// them there. On the same drive the folders are renamed, at once. Otherwise they
    /// are copied first and the originals removed only once every copy is complete, so
    /// a cancel or an error during the copy leaves everything where it was.
    ///
    /// Only what Djinio made moves: other files stay in the old folder. `to` may hold
    /// other files too, not a folder named like a model that moves.
    ///
    /// `moved` is called once the models are in `to`, before any original goes: it notes
    /// the new folder down, so an app closed right then finds them again. If it fails,
    /// everything stays where it was. When the old copies can't all be removed (a model
    /// still loaded…), the models are in `to` all the same: `root()` says where they are,
    /// the error says what is left behind.
    ///
    /// When the drive of the models isn't connected, nothing moves: the models stay on
    /// it, and `to` is where the next ones go.
    pub async fn relocate(
        &self,
        to: &Path,
        moved: OnMoved<'_>,
        progress: ProgressFn<'_>,
        cancel: &Cancel,
    ) -> Result<()> {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let from = self.root();
        let to = std::path::absolute(to).map_err(io_err(reading(to)))?;
        if same_path(&from, &to) {
            return Ok(());
        }
        if inside(&to, &from) {
            let (to, from) = (to.display(), from.display());
            return Err(Error::Invalid(tr!(
                "{to} is inside the current models folder ({from}): choose a folder elsewhere.",
                "{to} est dans le dossier actuel des modèles ({from}) : choisissez un dossier ailleurs.",
                "{to} está dentro de la carpeta actual de modelos ({from}): elige una carpeta en otro sitio.",
            )));
        }
        let mut names = self.own_folders(&from)?;
        names.retain(|name| !is_copy(name));
        if let Some(taken) = names.iter().find(|name| to.join(name).exists()) {
            let (to, taken) = (to.display(), taken.to_string_lossy());
            return Err(Error::Invalid(tr!(
                "{to} already holds a “{taken}” folder: choose an empty folder, or empty this one.",
                "{to} contient déjà un dossier « {taken} » : choisissez un dossier vide, ou videz celui-ci.",
                "{to} ya contiene una carpeta «{taken}»: elige una carpeta vacía o vacía esta.",
            )));
        }
        tokio::fs::create_dir_all(&to).await.map_err(io_err(creating(&to)))?;
        // Copies of a move cut short (the app was closed): incomplete, and in the way.
        for stale in self.own_folders(&to)?.into_iter().filter(|name| is_copy(name)) {
            let _ = std::fs::remove_dir_all(to.join(stale));
        }

        let same_drive = match (djinio_hardware::disk_space(&from), djinio_hardware::disk_space(&to)) {
            (Some(a), Some(b)) => a.mount == b.mount,
            _ => false,
        };
        if same_drive && rename_all(&from, &to, &names)? {
            if let Err(error) = moved(&to) {
                rename_back(&from, &to, &names);
                return Err(error);
            }
            self.set_root(to);
            remove_if_empty(&from);
            return Ok(());
        }

        let total: u64 = names.iter().map(|name| usage(&from.join(name)).0).sum();
        ensure_space(&to, total)?;
        self.copy_over(&from, &to, &names, total, moved, progress, cancel).await
    }

    /// The move to another drive: copies, notes the new folder down, removes the originals.
    #[allow(clippy::too_many_arguments)]
    async fn copy_over(
        &self,
        from: &Path,
        to: &Path,
        names: &[OsString],
        total: u64,
        moved: OnMoved<'_>,
        progress: ProgressFn<'_>,
        cancel: &Cancel,
    ) -> Result<()> {
        let shown = to.display();
        let mut meter = Meter::new(
            progress,
            tr!("Moving the models to {shown}…", "Déplacement des modèles vers {shown}…", "Moviendo los modelos a {shown}…"),
            Some(total),
        );
        meter.emit(true);
        let copies = copy_all(from, to, names, &mut meter, cancel).await?;
        meter.emit(true);
        let named: Vec<PathBuf> = names.iter().map(|name| to.join(name)).collect();
        for (done, (copy, model)) in copies.iter().zip(&named).enumerate() {
            if let Err(error) = std::fs::rename(copy, model) {
                // Every copy goes, renamed or not, or the next try would find them in its way.
                remove_folders(named[..done].iter().chain(&copies[done..]));
                return Err(io_err(creating(model))(error));
            }
        }
        if let Err(error) = moved(to) {
            remove_folders(&named);
            return Err(error);
        }
        self.set_root(to.to_path_buf());

        let mut left = None;
        for name in names {
            if let Err(error) = std::fs::remove_dir_all(from.join(name)) {
                left.get_or_insert(error);
            }
        }
        remove_if_empty(from);
        match left {
            None => Ok(()),
            Some(source) => {
                let (to, from) = (to.display(), from.display());
                Err(Error::Io {
                    context: tr!(
                        "the models are now in {to}, but their old copy in {from} could not all be removed: \
                         delete what is left by hand",
                        "les modèles sont maintenant dans {to}, mais leur ancienne copie dans {from} n'a pas pu être \
                         entièrement supprimée : supprimez ce qui reste à la main",
                        "los modelos ya están en {to}, pero su copia anterior en {from} no se pudo eliminar del todo: \
                         borra a mano lo que quede",
                    ),
                    source,
                })
            }
        }
    }
}

/// A folder name [`Library::id_for`] gives a repository's model: `org--name--quant`.
fn named_like_a_model(name: &str) -> bool {
    check_id(name).is_ok() && name.matches("--").count() >= 2
}

/// A copy a move was making.
fn is_copy(name: &OsStr) -> bool {
    name.to_str().and_then(|name| name.strip_suffix(MOVING)).is_some_and(named_like_a_model)
}

/// Whether a `.gguf.part` is in `dir`, or nothing at all: a download that had hardly started.
fn only_a_download(dir: &Path) -> bool {
    let mut empty = true;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(folder) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else { return false };
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                stack.push(entry.path());
            } else if entry.file_name().to_string_lossy().to_lowercase().ends_with(".gguf.part") {
                return true;
            } else {
                empty = false;
            }
        }
    }
    empty
}

/// Whether the drive that holds `root` is there: its letter on Windows, its mount point
/// where the other systems mount removable drives.
fn connected(root: &Path) -> bool {
    const REMOVABLE: [&str; 4] = ["/media", "/run/media", "/mnt", "/Volumes"];
    let anchor = if cfg!(windows) {
        root.ancestors().last()
    } else if REMOVABLE.iter().any(|mounts| root.starts_with(mounts)) {
        root.parent()
    } else {
        None
    };
    root.exists() || anchor.is_none_or(Path::exists)
}

/// Copies made by a move that failed. Best effort: the next move clears what stays.
fn remove_folders<'a>(folders: impl IntoIterator<Item = &'a PathBuf>) {
    for folder in folders {
        let _ = std::fs::remove_dir_all(folder);
    }
}

fn rename_back(from: &Path, to: &Path, names: &[OsString]) {
    for name in names {
        let _ = std::fs::rename(to.join(name), from.join(name));
    }
}

/// Renames every folder of `names` from `from` into `to`. `false` when the drive turns out
/// to differ (nothing moved then); any other failure moves back what was renamed.
fn rename_all(from: &Path, to: &Path, names: &[OsString]) -> Result<bool> {
    for (done, name) in names.iter().enumerate() {
        if let Err(error) = std::fs::rename(from.join(name), to.join(name)) {
            rename_back(from, to, &names[..done]);
            if error.kind() == std::io::ErrorKind::CrossesDevices {
                return Ok(false);
            }
            return Err(io_err(creating(&to.join(name)))(error));
        }
    }
    Ok(true)
}

/// Copies every folder of `names` into `to` under a `.moving` name. On failure or
/// cancel, the copies made so far are removed.
async fn copy_all(
    from: &Path,
    to: &Path,
    names: &[OsString],
    meter: &mut Meter<'_>,
    cancel: &Cancel,
) -> Result<Vec<PathBuf>> {
    let mut copies = Vec::with_capacity(names.len());
    for name in names {
        let mut copy = name.clone();
        copy.push(MOVING);
        let copy = to.join(copy);
        copies.push(copy.clone());
        if let Err(error) = copy_tree(&from.join(name), &copy, meter, cancel).await {
            remove_folders(&copies);
            return Err(error);
        }
    }
    Ok(copies)
}

async fn copy_tree(src: &Path, dst: &Path, meter: &mut Meter<'_>, cancel: &Cancel) -> Result<()> {
    let mut stack = vec![(src.to_path_buf(), dst.to_path_buf())];
    while let Some((src, dst)) = stack.pop() {
        tokio::fs::create_dir_all(&dst).await.map_err(io_err(creating(&dst)))?;
        let mut entries = tokio::fs::read_dir(&src).await.map_err(io_err(reading(&src)))?;
        while let Some(entry) = entries.next_entry().await.map_err(io_err(reading(&src)))? {
            let kind = entry.file_type().await.map_err(io_err(reading(&entry.path())))?;
            let target = dst.join(entry.file_name());
            if kind.is_dir() {
                stack.push((entry.path(), target));
            } else if entry.path().is_file() {
                // A link to a file too: the user may have linked a model kept elsewhere.
                copy_file(&entry.path(), &target, meter, cancel).await?;
            }
        }
    }
    Ok(())
}

async fn copy_file(src: &Path, dst: &Path, meter: &mut Meter<'_>, cancel: &Cancel) -> Result<()> {
    let mut input = tokio::fs::File::open(src).await.map_err(io_err(reading(src)))?;
    let mut output = tokio::fs::File::create(dst).await.map_err(io_err(creating(dst)))?;
    let mut buffer = vec![0; CHUNK];
    loop {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let n = input.read(&mut buffer).await.map_err(io_err(reading(src)))?;
        if n == 0 {
            break;
        }
        output.write_all(&buffer[..n]).await.map_err(io_err(creating(dst)))?;
        meter.add(n as u64);
    }
    output.flush().await.map_err(io_err(creating(dst)))?;
    // On disk before the original goes.
    output.sync_all().await.map_err(io_err(creating(dst)))
}

/// Bytes and latest write (ms) of `path`, a file or a folder and what it holds.
fn usage(path: &Path) -> (u64, u64) {
    let mut size = 0;
    let mut latest = 0;
    let mut stack = vec![path.to_path_buf()];
    while let Some(path) = stack.pop() {
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        if meta.is_dir() {
            stack.extend(std::fs::read_dir(&path).into_iter().flatten().flatten().map(|e| e.path()));
            continue;
        }
        size += meta.len();
        let written = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_millis() as u64);
        latest = latest.max(written);
    }
    (size, latest)
}

/// The default models folder goes once empty; a folder the user made stays only if it
/// holds something else.
fn remove_if_empty(folder: &Path) {
    let _ = std::fs::remove_dir(folder);
}

/// What a move calls once the models are in their new folder.
pub type OnMoved<'a> = &'a (dyn Fn(&Path) -> Result<()> + Send + Sync);
type ProgressFn<'a> = &'a (dyn Fn(Progress) + Send + Sync);

/// Paths compare case-insensitively on Windows.
fn key(path: &Path) -> String {
    let text = path.to_string_lossy();
    let text = text.trim_end_matches(['/', '\\']);
    if cfg!(windows) { text.replace('/', "\\").to_lowercase() } else { text.to_owned() }
}

/// Whether two paths are written for the same folder (links are not followed).
pub fn same_path(a: &Path, b: &Path) -> bool {
    key(a) == key(b)
}

/// Whether `path` is `folder` or inside it.
fn inside(path: &Path, folder: &Path) -> bool {
    let (path, folder) = (key(path), key(folder));
    path == folder || path.starts_with(&format!("{folder}{}", std::path::MAIN_SEPARATOR))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::temp_dir;

    const NOTED: OnMoved<'static> = &|_| Ok(());

    fn write(path: &Path, bytes: usize) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![7u8; bytes]).unwrap();
    }

    fn manifest(dir: &Path, file: &str) {
        write(&dir.join(file), 10);
        let manifest = serde_json::json!({
            "version": 1, "id": dir.file_name().unwrap().to_string_lossy(), "repo": "org/name", "quant": "Q4_K_M",
            "size": 10, "files": [{ "path": file, "size": 10 }], "installedAt": 1,
        });
        std::fs::write(dir.join("djinio.json"), manifest.to_string()).unwrap();
    }

    #[test]
    fn what_is_left_counts_the_parts_already_there() {
        let dir = temp_dir("left");
        let (a, b, c) = (dir.join("a.gguf"), dir.join("b.gguf"), dir.join("c.gguf"));
        write(&a, 100); // complete
        write(&part_path(&b), 30); // a third downloaded
        let left = left_to_download(&[a, b, c], &[100, 90, 50]);
        assert_eq!(left, 60 + 50);
    }

    #[test]
    fn no_space_says_how_much_is_needed_and_free() {
        let dir = temp_dir("space");
        let drive = |available| Some(djinio_hardware::DiskSpace { mount: "D:\\".into(), total: 1 << 40, available });
        assert!(verdict(&dir, 10 << 30, drive((10 << 30) + RESERVE)).is_ok());
        assert!(verdict(&dir, 10 << 30, None).is_ok(), "an unreadable drive is no reason to refuse");
        match verdict(&dir, 10 << 30, drive(11 << 30)) {
            Err(Error::NoSpace { needed, available, drive, .. }) => {
                assert_eq!((needed, available), (10 << 30, 11 << 30), "the reserve counts too");
                assert_eq!(drive, PathBuf::from("D:\\"));
            }
            other => panic!("expected NoSpace, got {other:?}"),
        }
        assert!(ensure_space(&dir, 0).is_ok(), "nothing left to download");
        assert!(matches!(ensure_space(&dir, u64::MAX / 2), Err(Error::NoSpace { .. })), "on this machine");
        let text = djinio_i18n::with_lang(djinio_i18n::Lang::Fr, || {
            Error::NoSpace { folder: dir.clone(), drive: "C:\\".into(), needed: 19 << 30, available: 1 << 30 }.to_string()
        });
        assert!(text.contains("19,0 Go") && text.contains("1,0 Go") && text.contains("Stockage"), "{text}");
    }

    #[test]
    fn unfinished_downloads_are_listed_largest_first() {
        let data = temp_dir("unfinished");
        let library = Library::new(&data);
        let root = library.root();
        manifest(&root.join("done--Q4"), "m.gguf");
        write(&root.join("org--small--Q4").join("m.gguf.part"), 5);
        write(&root.join("org--big--F16").join("sub").join("m-00001.gguf.part"), 50);
        // The parts of a split model that are complete, before the next one starts.
        write(&root.join("org--split--Q8").join("m-00001.gguf"), 20);
        std::fs::write(root.join("org--split--Q8").join(MARKER), "").unwrap();
        let list = library.unfinished().unwrap();
        let ids: Vec<_> = list.iter().map(|u| (u.id.as_str(), u.size)).collect();
        assert_eq!(ids, [("org--big--F16", 50), ("org--split--Q8", 20), ("org--small--Q4", 5)]);
        assert!(list[0].modified_at > 0);
        assert_eq!(library.list().unwrap().len(), 1);
    }

    #[test]
    fn models_move_with_their_unfinished_downloads() {
        let data = temp_dir("move");
        let library = Library::new(&data);
        let old = library.root();
        manifest(&old.join("done--Q4"), "m.gguf");
        write(&old.join("org--half--Q8").join("m.gguf.part"), 20);
        let clone = library.clone();
        let to = data.join("elsewhere").join("models");
        let cancel = Cancel::default();
        block_on(library.relocate(&to, NOTED, &|_| {}, &cancel)).unwrap();
        assert_eq!(clone.root(), to, "clones follow the move");
        assert_eq!(clone.list().unwrap()[0].id, "done--Q4");
        assert_eq!(clone.unfinished().unwrap()[0].id, "org--half--Q8");
        assert!(!old.exists(), "the emptied default folder goes");
    }

    /// A folder of the user's, with everything that could be mistaken for a model's.
    fn my_files(root: &Path) -> Vec<PathBuf> {
        let files = [
            "notes.txt",
            "Photos/2024/beach.jpg",
            "lmstudio-community/Qwen3-8B-GGUF/Qwen3-8B-Q4_K_M.gguf",
            "models--org--name/blobs/0123abcd",
            "downloads/setup.zip.part",
            "a--b--c/report.docx",
            "backup.moving/save.dat",
        ]
        .map(|file| root.join(file));
        for file in &files {
            write(file, 9);
        }
        std::fs::create_dir_all(root.join("Empty folder")).unwrap();
        files.into()
    }

    #[test]
    fn the_user_s_own_files_are_never_listed_or_deleted() {
        let data = temp_dir("foreign-delete");
        let library = Library::new(&data);
        let root = library.root();
        let mine = my_files(&root);
        manifest(&root.join("org--done--Q4"), "m.gguf");
        write(&root.join("org--half--Q8").join("m.gguf.part"), 20);
        write(&root.join("org--copy--Q8.moving").join("m.gguf"), 7);
        let ids: Vec<_> = library.unfinished().unwrap().into_iter().map(|u| u.id).collect();
        assert_eq!(ids, ["org--half--Q8", "org--copy--Q8.moving"]);
        for id in ["Photos", "lmstudio-community", "models--org--name", "downloads", "a--b--c", "backup.moving"] {
            assert!(matches!(library.delete(id), Err(Error::Invalid(_))), "{id}");
        }
        for id in ["org--half--Q8", "org--copy--Q8.moving", "org--done--Q4", "org--gone--Q4"] {
            library.delete(id).unwrap();
        }
        assert!(mine.iter().all(|file| file.is_file()));
        assert!(library.unfinished().unwrap().is_empty() && library.list().unwrap().is_empty());
        assert!(library.holds_other_files(&root));
    }

    #[test]
    fn a_move_leaves_the_user_s_own_files_alone() {
        // Renamed on the same drive, then copied as to another one.
        for copied in [false, true] {
            let data = temp_dir(if copied { "foreign-copy" } else { "foreign-rename" });
            let (old, to) = (data.join("Documents"), data.join("new"));
            let library = Library::at(old.clone());
            let mine = my_files(&old);
            manifest(&old.join("org--done--Q4"), "m.gguf");
            write(&old.join("org--half--Q8").join("m.gguf.part"), 20);
            let theirs = my_files(&to);
            let cancel = Cancel::default();
            if copied {
                let mut names = library.own_folders(&old).unwrap();
                names.sort();
                assert_eq!(names, ["org--done--Q4", "org--half--Q8"]);
                block_on(library.copy_over(&old, &to, &names, 0, NOTED, &|_| {}, &cancel)).unwrap();
            } else {
                block_on(library.relocate(&to, NOTED, &|_| {}, &cancel)).unwrap();
            }
            assert_eq!(library.root(), to);
            assert_eq!(library.list().unwrap()[0].id, "org--done--Q4");
            assert_eq!(library.unfinished().unwrap()[0].id, "org--half--Q8");
            assert!(!old.join("org--done--Q4").exists() && !old.join("org--half--Q8").exists());
            assert!(mine.iter().chain(&theirs).all(|file| file.is_file()), "copied: {copied}");
            assert!(old.join("Empty folder").is_dir());
        }
    }

    #[test]
    fn a_folder_with_other_files_is_told_apart() {
        let data = temp_dir("other-files");
        let library = Library::new(&data);
        assert!(!library.holds_other_files(&data.join("not-there-yet")));
        let models = data.join("models");
        manifest(&models.join("org--done--Q4"), "m.gguf");
        write(&models.join("org--half--Q8").join("m.gguf.part"), 20);
        assert!(!library.holds_other_files(&models), "only models");
        std::fs::create_dir_all(models.join("Photos")).unwrap();
        assert!(library.holds_other_files(&models));
    }

    #[test]
    fn the_new_folder_is_noted_before_an_original_goes() {
        for copied in [false, true] {
            let data = temp_dir(if copied { "noted-copy" } else { "noted-rename" });
            let library = Library::new(&data);
            let old = library.root();
            manifest(&old.join("org--done--Q4"), "m.gguf");
            let to = data.join("new");
            std::fs::create_dir_all(&to).unwrap();
            let names = [OsString::from("org--done--Q4")];
            let cancel = Cancel::default();
            let run = |moved: OnMoved<'_>| {
                if copied {
                    block_on(library.copy_over(&old, &to, &names, 0, moved, &|_| {}, &cancel))
                } else {
                    block_on(library.relocate(&to, moved, &|_| {}, &cancel))
                }
            };
            // It can't be written down: nothing moved.
            let refused = run(&|_| Err(Error::Invalid("full".into())));
            assert!(matches!(refused, Err(Error::Invalid(_))), "{refused:?}");
            assert_eq!((library.root(), library.list().unwrap().len()), (old.clone(), 1));
            assert!(std::fs::read_dir(&to).unwrap().next().is_none(), "no copy left");
            // Noted while the models are already complete in the new folder.
            run(&|folder| {
                assert!(folder.join("org--done--Q4").join("m.gguf").is_file());
                assert_eq!(old.join("org--done--Q4").exists(), copied, "a copied original is still there");
                Ok(())
            })
            .unwrap();
            assert_eq!((library.root(), library.list().unwrap().len()), (to.clone(), 1));
        }
    }

    #[test]
    fn a_failed_copy_leaves_the_way_clear_for_the_next_try() {
        let data = temp_dir("rename-fails");
        let library = Library::new(&data);
        let old = library.root();
        let to = data.join("new");
        for id in ["org--a--Q4", "org--b--Q4"] {
            manifest(&old.join(id), "m.gguf");
        }
        // Someone else's folder took the second name meanwhile: that rename fails.
        write(&to.join("org--b--Q4").join("mine.txt"), 3);
        let names = [OsString::from("org--a--Q4"), OsString::from("org--b--Q4")];
        let cancel = Cancel::default();
        let result = block_on(library.copy_over(&old, &to, &names, 0, NOTED, &|_| {}, &cancel));
        assert!(matches!(result, Err(Error::Io { .. })), "{result:?}");
        assert_eq!((library.root(), library.list().unwrap().len()), (old.clone(), 2));
        let left: Vec<_> = std::fs::read_dir(&to).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, ["org--b--Q4"], "only what was there");
        assert!(to.join("org--b--Q4").join("mine.txt").is_file());

        // What a move cut short left is cleared by the next one.
        std::fs::remove_dir_all(to.join("org--b--Q4")).unwrap();
        write(&to.join("org--a--Q4.moving").join("m.gguf"), 5);
        block_on(library.relocate(&to, NOTED, &|_| {}, &cancel)).unwrap();
        assert_eq!(library.list().unwrap().len(), 2);
        assert!(library.unfinished().unwrap().is_empty());
        assert!(!to.join("org--a--Q4.moving").exists());
    }

    #[test]
    fn a_drive_that_is_not_there_keeps_its_models() {
        let data = temp_dir("unplugged");
        assert!(Library::new(&data).connected(), "not made yet, on a drive that is there");
        let gone = if cfg!(windows) {
            // A letter no drive has.
            let free = ('A'..='Z').rev().map(|c| PathBuf::from(format!("{c}:\\"))).find(|drive| !drive.exists());
            free.expect("a free drive letter").join("Djinio-models")
        } else {
            PathBuf::from("/media/djinio-test-no-such-drive/Djinio-models")
        };
        let library = Library::at(gone);
        assert!(!library.connected());
        assert!(library.list().unwrap().is_empty() && library.unfinished().unwrap().is_empty());
        let to = data.join("new");
        block_on(library.relocate(&to, NOTED, &|_| {}, &Cancel::default())).unwrap();
        assert_eq!(library.root(), to, "the next models go there");
    }

    #[test]
    fn a_cancelled_copy_keeps_the_original() {
        let data = temp_dir("move-cancel");
        let library = Library::new(&data);
        let old = library.root();
        manifest(&old.join("done--Q4"), "m.gguf");
        let cancel = Cancel::default();
        cancel.cancel();
        let to = data.join("other");
        let result = block_on(library.relocate(&to, NOTED, &|_| {}, &cancel));
        assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");
        assert_eq!(library.root(), old);

        // Cancelled during a copy to another drive: the copies made so far go.
        std::fs::create_dir_all(&to).unwrap();
        let names = vec!["done--Q4".into()];
        let mut meter = Meter::new(&|_| {}, String::new(), None);
        let result = block_on(copy_all(&old, &to, &names, &mut meter, &cancel));
        assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");
        assert!(old.join("done--Q4").join("djinio.json").is_file(), "the original stays");
        assert!(!to.join("done--Q4.moving").exists(), "the partial copy goes");
    }

    #[test]
    fn a_copy_keeps_every_file_and_byte() {
        let data = temp_dir("copy");
        let from = data.join("from");
        manifest(&from.join("done--Q4"), "nested/m.gguf");
        write(&from.join("done--Q4").join("m.gguf.part"), 3);
        let to = data.join("to");
        std::fs::create_dir_all(&to).unwrap();
        let seen = std::sync::Mutex::new(0);
        let progress = |p: Progress| *seen.lock().unwrap() = p.done;
        let (size, _) = usage(&from);
        let mut meter = Meter::new(&progress, String::new(), Some(size));
        let copies = block_on(copy_all(&from, &to, &["done--Q4".into()], &mut meter, &Cancel::default())).unwrap();
        meter.emit(true);
        assert_eq!(copies, [to.join("done--Q4.moving")]);
        assert_eq!(usage(&copies[0]).0, size);
        assert!(copies[0].join("nested").join("m.gguf").is_file());
        assert_eq!(*seen.lock().unwrap(), size);
    }

    #[test]
    fn a_folder_inside_the_library_or_holding_a_model_is_refused() {
        let data = temp_dir("move-refused");
        let library = Library::new(&data);
        let old = library.root();
        manifest(&old.join("done--Q4"), "m.gguf");
        let cancel = Cancel::default();
        let inner = block_on(library.relocate(&old.join("sub"), NOTED, &|_| {}, &cancel));
        assert!(matches!(inner, Err(Error::Invalid(_))));
        let taken = data.join("taken");
        std::fs::create_dir_all(taken.join("done--Q4")).unwrap();
        let clash = block_on(library.relocate(&taken, NOTED, &|_| {}, &cancel));
        assert!(matches!(clash, Err(Error::Invalid(_))));
        assert_eq!(library.root(), old);
        assert!(block_on(library.relocate(&old, NOTED, &|_| {}, &cancel)).is_ok(), "the same folder is a no-op");
    }

    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(future)
    }
}
