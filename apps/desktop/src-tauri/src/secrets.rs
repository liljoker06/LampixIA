//! Secrets live in the OS keychain (Windows Credential Manager, macOS Keychain,
//! Secret Service on Linux), never in `state.json` nor in the logs.
//!
//! The keychain calls block (and may wait for the user to unlock it on Linux):
//! call them from a blocking thread.

use keyring::Entry;
use djinio_i18n::tr;

const SERVICE: &str = "com.djinio.desktop";
/// The app's name up to version 0.1.4 (see `legacy.rs`).
const OLD_SERVICE: &str = "io.github.lampixia";
const HUGGING_FACE: &str = "huggingface";

fn entry() -> keyring::Result<Entry> {
    Entry::new(SERVICE, HUGGING_FACE)
}

/// The stored Hugging Face token, if any.
pub fn hf_token() -> keyring::Result<Option<String>> {
    match entry()?.get_password() {
        Ok(token) => Ok(Some(token)),
        Err(keyring::Error::NoEntry) => Ok(take_over()),
        Err(error) => Err(error),
    }
}

/// The token saved under the old name, from now on under the new one. A development build
/// leaves the installed app's token alone.
fn take_over() -> Option<String> {
    if cfg!(debug_assertions) {
        return None;
    }
    let old = Entry::new(OLD_SERVICE, HUGGING_FACE).ok()?;
    let token = old.get_password().ok()?;
    if set_hf_token(&token).is_ok() {
        let _ = old.delete_credential();
    }
    Some(token)
}

pub fn set_hf_token(token: &str) -> keyring::Result<()> {
    entry()?.set_password(token)
}

pub fn clear_hf_token() -> keyring::Result<()> {
    match entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(error),
    }
}

/// The text for a keychain failure, shown as-is in the UI.
pub fn describe(error: &keyring::Error) -> String {
    tr!(
        "The system keychain is unavailable: {error}",
        "Le coffre de mots de passe du système est indisponible : {error}",
        "El almacén de contraseñas del sistema no está disponible: {error}",
    )
}
