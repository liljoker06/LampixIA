//! The app was called LampixIA up to version 0.1.4, and the system keeps an app's data
//! under its identifier. On its first start, Djinio takes over what the old name left:
//! the conversations, models and runtimes, and the interface's settings.
//!
//! Elsewhere: the Hugging Face token (`secrets.rs`), the names saved in the data
//! (`djinio-core`, `djinio-llama`), the interface's keys (`public/theme.js`) and the
//! installed program itself (`windows/hooks.nsh`).

use std::{fs, io, path::Path};

use tauri::{App, Manager};

const NEW: &str = "com.djinio.desktop";
const OLD: &str = "io.github.lampixia";

/// Moves the old app's folders to the new name. Before the window opens: the web view
/// creates its own folder, and holds it, as soon as it starts.
pub fn take_over(app: &App) {
    // A development build leaves the installed app's data alone.
    let Some(old) = old_identifier(&app.config().identifier, cfg!(debug_assertions)) else { return };
    let paths = app.path();
    // The same folder on macOS and Linux: the second time finds nothing.
    for folder in [paths.app_data_dir(), paths.app_local_data_dir()].into_iter().flatten() {
        let from = folder.with_file_name(&old);
        if from.is_dir()
            && let Err(error) = move_into(&from, &folder)
        {
            // What could not move stays where it was, for the next start.
            eprintln!("djinio: {} not taken over in full: {error}", from.display());
        }
    }
}

/// The identifier the same app had before. Builds made for tests add a suffix to the
/// identifier: they only ever see the data of old builds with the same suffix.
fn old_identifier(identifier: &str, development: bool) -> Option<String> {
    let suffix = identifier.strip_prefix(NEW)?;
    if suffix.is_empty() && development {
        return None;
    }
    Some(format!("{OLD}{suffix}"))
}

/// Moves `from` to `to`. When `to` exists already (an earlier start could not move everything),
/// moves what it lacks and never replaces anything: what stays is the older of two copies.
fn move_into(from: &Path, to: &Path) -> io::Result<()> {
    if !to.exists() && fs::rename(from, to).is_ok() {
        return Ok(());
    }
    fs::create_dir_all(to)?;
    // One entry that can't move (a file still open) doesn't hold back the others.
    let mut failed = None;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        let moved = if !target.exists() {
            fs::rename(entry.path(), &target).or_else(|error| {
                if entry.file_type()?.is_dir() { move_into(&entry.path(), &target) } else { Err(error) }
            })
        } else if entry.file_type()?.is_dir() && target.is_dir() {
            move_into(&entry.path(), &target)
        } else {
            Ok(())
        };
        if let Err(error) = moved {
            failed.get_or_insert(error);
        }
    }
    // Only when nothing is left in it.
    let _ = fs::remove_dir(from);
    failed.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("djinio-legacy-{tag}-{}", djinio_core::new_id()));
        fs::create_dir_all(dir.join("old").join("models").join("a")).unwrap();
        fs::write(dir.join("old").join("state.json"), "conversations").unwrap();
        fs::write(dir.join("old").join("models").join("a").join("a.gguf"), "weights").unwrap();
        dir
    }

    fn read(path: PathBuf) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn only_the_same_app_is_taken_over() {
        assert_eq!(old_identifier("com.djinio.desktop", false).as_deref(), Some("io.github.lampixia"));
        assert_eq!(old_identifier("com.djinio.desktop", true), None, "the installed app's data stays put");
        assert_eq!(old_identifier("com.djinio.desktop.check", true).as_deref(), Some("io.github.lampixia.check"));
        assert_eq!(old_identifier("org.example.app", false), None);
    }

    #[test]
    fn everything_moves_at_the_first_start() {
        let dir = temp("first");
        let (old, new) = (dir.join("old"), dir.join("new"));
        move_into(&old, &new).unwrap();
        assert_eq!(read(new.join("state.json")), "conversations");
        assert_eq!(read(new.join("models").join("a").join("a.gguf")), "weights");
        assert!(!old.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_later_start_brings_what_is_missing_and_replaces_nothing() {
        let dir = temp("later");
        let (old, new) = (dir.join("old"), dir.join("new"));
        fs::create_dir_all(new.join("models").join("b")).unwrap();
        fs::write(new.join("state.json"), "newer").unwrap();
        move_into(&old, &new).unwrap();
        assert_eq!(read(new.join("state.json")), "newer");
        assert_eq!(read(old.join("state.json")), "conversations", "the older copy is kept");
        assert_eq!(read(new.join("models").join("a").join("a.gguf")), "weights");
        assert!(new.join("models").join("b").is_dir() && !old.join("models").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn a_file_in_use_waits_for_the_next_start() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = temp("busy");
        let (old, new) = (dir.join("old"), dir.join("new"));
        // Opened without letting anyone move it, as a running server does with its model.
        let busy = fs::OpenOptions::new().read(true).share_mode(1).open(old.join("models").join("a").join("a.gguf")).unwrap();
        assert!(move_into(&old, &new).is_err());
        assert_eq!(read(new.join("state.json")), "conversations", "the rest moves");
        assert!(old.join("models").join("a").join("a.gguf").is_file());
        drop(busy);
        move_into(&old, &new).unwrap();
        assert_eq!(read(new.join("models").join("a").join("a.gguf")), "weights");
        assert!(!old.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
