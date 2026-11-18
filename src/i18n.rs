//! Languages and the message catalog.
//!
//! Every string shown to a person lives in [`Text`]. Each language is one
//! file that defines one `static TEXT: Text`, so a message missing from a
//! language is a compile error. Renderers receive the catalog they draw
//! with; error messages and command-line output use [`t`], the catalog of
//! the language selected for the process.
//!
//! To add a language: add a variant to [`Lang`], extend its `match`es, and
//! copy `i18n/en.rs` to a new file.

mod catalog;
mod en;
mod pt_br;

pub use catalog::Text;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    PtBr,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::En, Lang::PtBr];

    /// The code accepted by `--lang` and `ASSH_LANG`, and stored on disk.
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::PtBr => "pt-BR",
        }
    }

    /// The catalog of this language.
    pub fn text(self) -> &'static Text {
        match self {
            Lang::En => &en::TEXT,
            Lang::PtBr => &pt_br::TEXT,
        }
    }

    /// The language after this one, wrapping around.
    pub fn next(self) -> Lang {
        let index = Lang::ALL.iter().position(|l| *l == self).unwrap_or(0);
        Lang::ALL[(index + 1) % Lang::ALL.len()]
    }

    /// Reads a language code or a POSIX locale name such as `pt_BR.UTF-8`.
    /// Only the language part decides; an unknown language is `None`.
    pub fn parse(value: &str) -> Option<Lang> {
        let language = value
            .split(['_', '-', '.', '@'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        match language.as_str() {
            "en" => Some(Lang::En),
            "pt" => Some(Lang::PtBr),
            _ => None,
        }
    }
}

/// `ASSH_LANG`, when it names a supported language.
pub fn explicit_env(get: impl Fn(&str) -> Option<String>) -> Option<Lang> {
    get("ASSH_LANG").as_deref().and_then(Lang::parse)
}

/// The language of the POSIX locale, when it is a supported one.
pub fn locale(get: impl Fn(&str) -> Option<String>) -> Option<Lang> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|name| get(name).filter(|value| !value.is_empty()))
        .as_deref()
        .and_then(Lang::parse)
}

#[cfg(not(test))]
mod current {
    use super::Lang;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static INDEX: AtomicUsize = AtomicUsize::new(0);

    pub fn set(lang: Lang) {
        let index = Lang::ALL.iter().position(|l| *l == lang).unwrap_or(0);
        INDEX.store(index, Ordering::Relaxed);
    }
    pub fn get() -> Lang {
        Lang::ALL[INDEX.load(Ordering::Relaxed)]
    }
}

/// Unit tests share one process, so the selected language is per thread
/// there: a test that switches language cannot change what another reads.
#[cfg(test)]
mod current {
    use super::Lang;
    use std::cell::Cell;

    thread_local! {
        static CURRENT: Cell<Lang> = const { Cell::new(Lang::En) };
    }

    pub fn set(lang: Lang) {
        CURRENT.set(lang);
    }
    pub fn get() -> Lang {
        CURRENT.get()
    }
}

/// Selects the language of error messages and command-line output.
pub fn set(lang: Lang) {
    current::set(lang);
}

/// The language selected for the process; English until [`set`] is called.
pub fn current() -> Lang {
    current::get()
}

/// The catalog of the selected language.
pub fn t() -> &'static Text {
    current().text()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            vars.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_string())
        }
    }

    #[test]
    fn codes_and_locale_names_are_recognised() {
        for (value, expected) in [
            ("en", Some(Lang::En)),
            ("EN", Some(Lang::En)),
            ("en_US.UTF-8", Some(Lang::En)),
            ("pt", Some(Lang::PtBr)),
            ("pt-BR", Some(Lang::PtBr)),
            ("pt_BR.UTF-8", Some(Lang::PtBr)),
            ("pt_PT@euro", Some(Lang::PtBr)),
            ("C", None),
            ("POSIX", None),
            ("de_DE.UTF-8", None),
            ("", None),
        ] {
            assert_eq!(Lang::parse(value), expected, "{value:?}");
        }
    }

    #[test]
    fn explicit_variable_must_name_a_supported_language() {
        assert_eq!(
            explicit_env(env(&[("ASSH_LANG", "pt-BR")])),
            Some(Lang::PtBr)
        );
        assert_eq!(explicit_env(env(&[("ASSH_LANG", "xx")])), None);
        assert_eq!(explicit_env(env(&[("LANG", "pt_BR.UTF-8")])), None);
    }

    #[test]
    fn every_language_parses_its_own_code_and_owns_its_catalog() {
        for lang in Lang::ALL {
            assert_eq!(Lang::parse(lang.code()), Some(lang));
            assert_eq!(lang.text().lang, lang);
        }
    }

    #[test]
    fn cycling_visits_every_language() {
        let mut lang = Lang::En;
        let mut seen = vec![];
        for _ in Lang::ALL {
            seen.push(lang);
            lang = lang.next();
        }
        assert_eq!(lang, Lang::En);
        assert_eq!(seen, Lang::ALL);
    }

    #[test]
    fn locale_variables_follow_posix_precedence() {
        assert_eq!(
            locale(env(&[
                ("LC_ALL", "pt_BR.UTF-8"),
                ("LC_MESSAGES", "en_US"),
                ("LANG", "en_US")
            ])),
            Some(Lang::PtBr)
        );
        assert_eq!(
            locale(env(&[("LC_MESSAGES", "pt_BR"), ("LANG", "en_US")])),
            Some(Lang::PtBr)
        );
        // An empty variable is unset; the first one that is set decides,
        // even when it names an unsupported language.
        assert_eq!(
            locale(env(&[("LC_ALL", ""), ("LANG", "pt_BR.UTF-8")])),
            Some(Lang::PtBr)
        );
        assert_eq!(locale(env(&[("LC_ALL", "C"), ("LANG", "pt_BR")])), None);
    }

    #[test]
    fn selected_language_defaults_to_english_and_can_change() {
        assert_eq!(current(), Lang::En);
        assert_eq!(t().keys.quit, "quit");
        set(Lang::PtBr);
        assert_eq!(t().keys.quit, "sair");
        set(Lang::En);
    }
}
