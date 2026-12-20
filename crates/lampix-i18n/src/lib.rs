//! The language of the messages LampixIA writes for the user: errors, task
//! steps, runtime notes. English is the default; French and Spanish are offered
//! too.
//!
//! The UI owns the choice (Settings) and passes it on with [`set_lang`]. It only
//! changes what LampixIA itself writes: the model answers in whatever language
//! the user writes in (see the system prompt in `lampix-core`).
//!
//! Each message is written where it is emitted, in the three languages at once,
//! with [`tr!`] (formatted) or [`pick`] (plain `&'static str`):
//!
//! ```
//! let name = "llama.cpp";
//! let message = lampix_i18n::tr!(
//!     "Downloading {name}…",
//!     "Téléchargement de {name}…",
//!     "Descargando {name}…",
//! );
//! assert_eq!(message, "Downloading llama.cpp…");
//! ```

use std::cell::Cell;
use std::sync::atomic::{AtomicU8, Ordering};

/// A language LampixIA speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Lang {
    #[default]
    En,
    Fr,
    Es,
}

impl Lang {
    pub const ALL: [Lang; 3] = [Lang::En, Lang::Fr, Lang::Es];

    /// The code the UI uses: "en", "fr" or "es".
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Fr => "fr",
            Lang::Es => "es",
        }
    }

    /// Reads a code such as "fr" or "fr-FR"; `None` for any other language.
    pub fn from_code(code: &str) -> Option<Lang> {
        let primary = code.split(['-', '_']).next()?.trim().to_ascii_lowercase();
        match primary.as_str() {
            "en" => Some(Lang::En),
            "fr" => Some(Lang::Fr),
            "es" => Some(Lang::Es),
            _ => None,
        }
    }

    fn from_u8(n: u8) -> Lang {
        match n {
            1 => Lang::Fr,
            2 => Lang::Es,
            _ => Lang::En,
        }
    }

    fn to_u8(self) -> u8 {
        match self {
            Lang::En => 0,
            Lang::Fr => 1,
            Lang::Es => 2,
        }
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

thread_local! {
    static OVERRIDE: Cell<Option<Lang>> = const { Cell::new(None) };
}

/// The language messages are written in right now.
pub fn lang() -> Lang {
    OVERRIDE
        .with(Cell::get)
        .unwrap_or_else(|| Lang::from_u8(CURRENT.load(Ordering::Relaxed)))
}

/// Sets the language for the whole process: the app calls it when the user picks one.
pub fn set_lang(lang: Lang) {
    CURRENT.store(lang.to_u8(), Ordering::Relaxed);
}

/// Runs `f` with messages in `lang` on the current thread only, leaving the
/// process-wide language alone, so tests that check a translation can run in
/// parallel with the others.
pub fn with_lang<R>(lang: Lang, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Lang>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OVERRIDE.with(|o| o.set(self.0));
        }
    }
    let _restore = Restore(OVERRIDE.with(|o| o.replace(Some(lang))));
    f()
}

/// Picks the translation for the current language among three values.
pub fn pick<T>(en: T, fr: T, es: T) -> T {
    match lang() {
        Lang::En => en,
        Lang::Fr => fr,
        Lang::Es => es,
    }
}

/// Formats the message in the current language: `tr!(en, fr, es)` with the
/// three format strings, which can capture variables (`"{name}"`), or
/// `tr!(en, fr, es; args…)` with positional arguments that every string must use.
#[macro_export]
macro_rules! tr {
    ($en:literal, $fr:literal, $es:literal $(,)?) => {
        match $crate::lang() {
            $crate::Lang::En => ::std::format!($en),
            $crate::Lang::Fr => ::std::format!($fr),
            $crate::Lang::Es => ::std::format!($es),
        }
    };
    ($en:literal, $fr:literal, $es:literal; $($arg:tt)+) => {
        match $crate::lang() {
            $crate::Lang::En => ::std::format!($en, $($arg)+),
            $crate::Lang::Fr => ::std::format!($fr, $($arg)+),
            $crate::Lang::Es => ::std::format!($es, $($arg)+),
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_codes_with_or_without_region() {
        assert_eq!(Lang::from_code("fr"), Some(Lang::Fr));
        assert_eq!(Lang::from_code("es-ES"), Some(Lang::Es));
        assert_eq!(Lang::from_code("EN_us"), Some(Lang::En));
        assert_eq!(Lang::from_code("de"), None);
        assert_eq!(Lang::from_code(""), None);
        for lang in Lang::ALL {
            assert_eq!(Lang::from_code(lang.code()), Some(lang));
            assert_eq!(Lang::from_u8(lang.to_u8()), lang);
        }
    }

    #[test]
    fn english_by_default() {
        assert_eq!(lang(), Lang::En);
        assert_eq!(pick("a", "b", "c"), "a");
    }

    #[test]
    fn override_is_scoped_to_the_closure() {
        let name = "Qwen";
        let fr = with_lang(Lang::Fr, || tr!("{name} loaded", "{name} chargé", "{name} cargado"));
        assert_eq!(fr, "Qwen chargé");
        let es = with_lang(Lang::Es, || tr!("{} of {}", "{} sur {}", "{} de {}"; 1, 2));
        assert_eq!(es, "1 de 2");
        assert_eq!(lang(), Lang::En);
    }

    #[test]
    fn override_is_restored_after_a_panic() {
        let result = std::panic::catch_unwind(|| with_lang(Lang::Es, || panic!("boom")));
        assert!(result.is_err());
        assert_eq!(lang(), Lang::En);
    }
}
