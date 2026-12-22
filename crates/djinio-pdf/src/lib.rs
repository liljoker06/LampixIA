//! PDF documents: the text of their pages, for any model ([`read`]), and what a page looks like,
//! for the models that see when it holds no text, as a scan does ([`picture`]).
//!
//! All of it happens here, in Rust: nothing is sent anywhere, no other program is started, and
//! what a document asks to run (scripts, links, attached files) is never looked at.

mod blocks;
mod layout;
mod read;
mod write;

pub use read::{Page, Picture, picture, read};
pub use write::write;

/// Why a document can't be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// It opens with a password.
    Locked,
    /// Not a PDF, or a broken one.
    Unreadable,
}

/// Whether these bytes start as a PDF does (some have a few stray bytes first).
pub fn is_pdf(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(1_024)].windows(5).any(|window| window == b"%PDF-")
}

/// A document may be broken in ways the reader didn't foresee: that is an error, not a crash.
fn guarded<T>(work: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or(Err(Error::Unreadable))
}
