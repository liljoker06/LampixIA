//! The language of the app's own messages, picked in Settings.
//!
//! The UI keeps the choice and sends it at startup and on every change. The
//! backend also saves it, so the messages it writes before the UI is up (the
//! note on an answer cut short by closing the app) are in the right language.
//! The model is not told: it answers in the language the user writes in.

use std::fs;
use std::path::{Path, PathBuf};

use djinio_i18n::Lang;
use tauri::State;

use crate::state::AppState;

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("language")
}

/// Applies the language saved by the last `set_language`, if any.
pub fn restore(data_dir: &Path) {
    if let Some(lang) = fs::read_to_string(file(data_dir)).ok().and_then(|code| Lang::from_code(&code)) {
        djinio_i18n::set_lang(lang);
    }
}

/// Sets the language of backend messages (errors, task steps). Unknown codes
/// fall back to English, the default.
#[tauri::command]
pub fn set_language(state: State<'_, AppState>, lang: String) {
    let lang = Lang::from_code(&lang).unwrap_or_default();
    // On the very first launch the data folder may not exist yet.
    let saved = fs::create_dir_all(&state.data_dir).and_then(|()| fs::write(file(&state.data_dir), lang.code()));
    if let Err(error) = saved {
        eprintln!("djinio: could not save the language: {error}");
    }
    if lang == djinio_i18n::lang() {
        return;
    }
    djinio_i18n::set_lang(lang);
    // Cached llama.cpp builds and model details carry texts written in the previous language.
    state.forget_builds();
    state.forget_details();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreadable_or_missing_file_keeps_the_default() {
        let dir = std::env::temp_dir().join(format!("djinio-language-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        // Nothing saved yet: nothing happens.
        restore(&dir);
        fs::write(file(&dir), "klingon").unwrap();
        restore(&dir);
        assert_eq!(djinio_i18n::lang(), Lang::En);
        fs::remove_dir_all(&dir).unwrap();
    }
}
