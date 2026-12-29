//! The app's texts in the chosen language.
//!
//! English sentences in the code are the source. Every language, English included, has a file in
//! `locales/` that lists each sentence with the text to show. A sentence a file lacks is shown in
//! English. Logs stay in English: [`english`] turns a shown text back.

use std::{collections::HashMap, fmt::Display, sync::LazyLock, sync::Mutex};

pub(crate) struct Language {
    /// The two letters Windows uses for it, also the name of its file.
    pub(crate) code: &'static str,
    /// Its name in its own words, as shown in Settings.
    pub(crate) name: &'static str,
    file: &'static str,
    /// What the game calls it in the names of its string files.
    game: &'static str,
}

/// English comes first: it is the language used when no other fits. To add a language, add its
/// file and one line here.
pub(crate) const LANGUAGES: &[Language] = &[
    Language {
        code: "en",
        name: "English",
        file: include_str!("../locales/en.json"),
        game: "english",
    },
    Language {
        code: "ko",
        name: "한국어",
        file: include_str!("../locales/ko.json"),
        game: "korean",
    },
];

static TABLES: LazyLock<Vec<HashMap<String, String>>> = LazyLock::new(|| {
    LANGUAGES
        .iter()
        .map(|language| serde_json::from_str(language.file).unwrap_or_default())
        .collect()
});

/// Translated texts that are on screen or were, with their English, for the log.
static SHOWN: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Mutex::default);
const REMEMBERED: usize = 2000;

/// The language whose code starts `locale` (such as `ko-KR`), or English.
pub(crate) fn matching(locale: Option<&str>) -> &'static str {
    let wanted = locale
        .and_then(|locale| locale.split(['-', '_', '.']).next())
        .unwrap_or_default();
    LANGUAGES
        .iter()
        .find(|language| language.code.eq_ignore_ascii_case(wanted))
        .unwrap_or(&LANGUAGES[0])
        .code
}

/// Uses the chosen language, or the one Windows is set to when nothing was chosen.
pub(crate) fn choose(chosen: Option<&str>, windows: Option<&str>) {
    let code = matching(chosen.or(windows));
    let index = LANGUAGES
        .iter()
        .position(|language| language.code == code)
        .unwrap_or(0);
    chosen::set(index);
    sesp_service::set_string_language(LANGUAGES[index].game);
    // The controls that come with the toolkit have their own few texts.
    gpui_component::set_locale(code);
}

pub(crate) fn current() -> &'static str {
    LANGUAGES[chosen::get()].code
}

fn lookup(english: &str) -> Option<&'static str> {
    TABLES[chosen::get()].get(english).map(String::as_str)
}

fn remember(shown: &str, english: &str) {
    if shown != english
        && let Ok(mut all) = SHOWN.lock()
    {
        if all.len() >= REMEMBERED {
            all.clear();
        }
        all.insert(shown.to_owned(), english.to_owned());
    }
}

/// The text to show for an English sentence in the code.
pub(crate) fn text(english: &'static str) -> &'static str {
    let shown = lookup(english).unwrap_or(english);
    remember(shown, english);
    shown
}

/// A sentence from the plugin engine, translated when a language file lists all of it.
pub(crate) fn reason(error: impl Display) -> String {
    let english = error.to_string();
    let shown = lookup(&english).unwrap_or(&english).to_owned();
    remember(&shown, &english);
    shown
}

/// The name of a field in the chosen language. The screens print the code beside it.
pub(crate) fn field_name(record: [u8; 4], subrecord: [u8; 4]) -> String {
    reason(sesp_service::labels::field_name(record, subrecord))
}

/// The name of a record type in the chosen language.
pub(crate) fn record_name(signature: [u8; 4]) -> String {
    reason(sesp_service::labels::record_name(signature))
}

/// Puts values in the `{name}` places of a sentence. A value is never searched for places itself.
fn fill(template: &str, values: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let value = rest.find('}').and_then(|end| {
            values
                .iter()
                .find(|(name, _)| *name == &rest[1..end])
                .map(|(_, value)| (end, value))
        });
        match value {
            Some((end, value)) => {
                out.push_str(&value.to_string());
                rest = &rest[end + 1..];
            }
            None => {
                out.push('{');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// [`text`] for a sentence with `{name}` places.
pub(crate) fn filled(english: &'static str, values: &[(&str, &dyn Display)]) -> String {
    let shown = fill(lookup(english).unwrap_or(english), values);
    if chosen::get() != 0 {
        // A value may be a translated text itself, so the log gets its English.
        let originals: Vec<(&str, String)> = values
            .iter()
            .map(|(name, value)| (*name, self::english(&value.to_string())))
            .collect();
        let originals: Vec<(&str, &dyn Display)> = originals
            .iter()
            .map(|(name, value)| (*name, value as &dyn Display))
            .collect();
        remember(&shown, &fill(english, &originals));
    }
    shown
}

/// The English of a text that was shown, or the text itself.
pub(crate) fn english(shown: &str) -> String {
    SHOWN
        .lock()
        .ok()
        .and_then(|all| all.get(shown).cloned())
        .unwrap_or_else(|| shown.to_owned())
}

/// `tr!("Save")` or `tr!("Saved {name}", name = plugin)`.
macro_rules! tr {
    ($english:literal) => {
        $crate::language::text($english)
    };
    ($english:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::language::filled($english, &[$((stringify!($name), &$value as &dyn std::fmt::Display)),+])
    };
}
pub(crate) use tr;

/// Marks a sentence kept in a constant, which is translated with [`text`] where it is shown.
macro_rules! mark {
    ($english:literal) => {
        $english
    };
}
pub(crate) use mark;

#[cfg(not(test))]
mod chosen {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CHOSEN: AtomicUsize = AtomicUsize::new(0);
    pub(super) fn get() -> usize {
        CHOSEN.load(Ordering::Relaxed)
    }
    pub(super) fn set(index: usize) {
        CHOSEN.store(index, Ordering::Relaxed);
    }
}

// Each test has its own language, so tests running side by side do not disturb each other.
#[cfg(test)]
mod chosen {
    use std::cell::Cell;
    thread_local!(static CHOSEN: Cell<usize> = const { Cell::new(0) });
    pub(super) fn get() -> usize {
        CHOSEN.get()
    }
    pub(super) fn set(index: usize) {
        CHOSEN.set(index);
    }
}

#[cfg(test)]
mod tests;
