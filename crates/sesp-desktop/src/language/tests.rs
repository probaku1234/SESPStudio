use super::*;
use std::{collections::BTreeSet, fs, path::Path};

fn sources(folder: &Path, found: &mut Vec<String>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name.starts_with("tests") {
            continue;
        }
        if path.is_dir() {
            sources(&path, found);
        } else if name.ends_with(".rs") {
            let text = fs::read_to_string(path).unwrap().replace("\r\n", "\n");
            let code = text.split("#[cfg(test)]\nmod tests {").next().unwrap();
            let lines: Vec<&str> = code
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .collect();
            found.push(lines.join("\n"));
        }
    }
}

/// The text of a string literal that starts `rest`, after its opening quote.
fn literal(rest: &str) -> String {
    let mut out = String::new();
    let mut letters = rest.chars().peekable();
    while let Some(letter) = letters.next() {
        match letter {
            '"' => break,
            '\\' => match letters.next().unwrap() {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                '\n' => while letters.next_if(|next| next.is_whitespace()).is_some() {},
                other => out.push(other),
            },
            other => out.push(other),
        }
    }
    out
}

/// Every sentence marked with `tr!` or `mark!` in the app.
fn marked() -> BTreeSet<String> {
    let mut code = Vec::new();
    sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut code,
    );
    let mut found = BTreeSet::new();
    for text in &code {
        for macro_name in ["tr!(", "mark!("] {
            for (at, _) in text.match_indices(macro_name) {
                // Not the end of another name, such as `include_str!`.
                let before = text[..at].chars().next_back();
                if before.is_some_and(|it| it.is_alphanumeric() || it == '_') {
                    continue;
                }
                let rest = text[at + macro_name.len()..].trim_start();
                if let Some(rest) = rest.strip_prefix('"') {
                    found.insert(literal(rest));
                }
            }
        }
    }
    found
}

fn places(text: &str) -> BTreeSet<&str> {
    text.split('{')
        .skip(1)
        .filter_map(|part| part.split_once('}'))
        .map(|(name, _)| name)
        // An English plural ending, which other languages may not have.
        .filter(|name| *name != "plural")
        .collect()
}

#[test]
fn every_language_has_every_sentence_of_the_app_with_the_same_places() {
    let marked = marked();
    assert!(marked.len() > 600, "found only {}", marked.len());
    let all: BTreeSet<&String> = TABLES[0].keys().collect();
    for (language, table) in LANGUAGES.iter().zip(TABLES.iter()) {
        let code = language.code;
        let missing: Vec<_> = marked
            .iter()
            .filter(|it| !table.contains_key(*it))
            .collect();
        assert!(missing.is_empty(), "{code}.json lacks {missing:#?}");
        let keys: BTreeSet<&String> = table.keys().collect();
        let different: Vec<_> = keys.symmetric_difference(&all).collect();
        assert!(
            different.is_empty(),
            "{code}.json and en.json differ: {different:#?}"
        );
        for (english, shown) in table {
            assert_eq!(places(english), places(shown), "{code}: {english}");
            assert!(
                !shown.trim().is_empty() || english.trim().is_empty(),
                "{code}: {english}"
            );
        }
    }
    for (english, shown) in &TABLES[0] {
        assert_eq!(english, shown, "en.json shows the sentence in the code");
    }
}

#[test]
fn a_locale_picks_its_language_and_english_covers_the_rest() {
    assert_eq!(matching(Some("ko-KR")), "ko");
    assert_eq!(matching(Some("KO_kr.UTF-8")), "ko");
    assert_eq!(matching(Some("en-GB")), "en");
    assert_eq!(matching(Some("fr-FR")), "en");
    assert_eq!(matching(None), "en");
    choose(None, Some("ko-KR"));
    assert_eq!(current(), "ko");
    choose(Some("en"), Some("ko-KR"));
    assert_eq!(current(), "en");
    choose(Some("xx"), None);
    assert_eq!(current(), "en");
}

#[test]
fn a_shown_text_is_translated_and_its_english_is_kept_for_the_log() {
    assert_eq!(tr!("Close"), "Close");
    choose(Some("ko"), None);
    assert_eq!(tr!("Close"), "닫기");
    assert_eq!(english("닫기"), "Close");
    let inner = tr!("{count} records", count = 3);
    let outer = tr!("Discard {a}", a = inner);
    assert_eq!(outer, "레코드 3개 버리기");
    assert_eq!(english(&outer), "Discard 3 records");
    assert_eq!(reason("plugin is read-only"), "읽기 전용 플러그인입니다");
    assert_eq!(english("읽기 전용 플러그인입니다"), "plugin is read-only");
    assert_eq!(reason("something new"), "something new");
    assert_eq!(english("never shown"), "never shown");
}

#[test]
fn field_and_record_names_are_translated() {
    assert_eq!(field_name(*b"ARMO", *b"FULL"), "Name");
    assert_eq!(record_name(*b"ARMO"), "Armor");
    choose(Some("ko"), None);
    assert_eq!(field_name(*b"ARMO", *b"FULL"), "이름");
    assert_eq!(record_name(*b"ARMO"), "방어구");
    assert_eq!(field_name(*b"ARMO", *b"ZZZZ"), "ZZZZ");
}

#[test]
fn values_are_placed_once_and_unknown_places_stay() {
    assert_eq!(
        fill("{a} and {b}", &[("a", &"{b}"), ("b", &2)]),
        "{b} and 2"
    );
    assert_eq!(fill("{missing} {", &[("a", &1)]), "{missing} {");
}

/// Buttons and menu items carry no trailing dots. Only work in progress does.
#[test]
fn only_progress_messages_end_with_dots() {
    for (language, table) in LANGUAGES.iter().zip(TABLES.iter()) {
        for (english, shown) in table {
            let first = english.split([' ', '…']).next().unwrap_or_default();
            let progress =
                first.ends_with("ing") || matches!(english.as_str(), "Please wait…" | "CRC32 …");
            let dots = shown.ends_with('…') || shown.ends_with("...");
            assert!(progress || !dots, "{}: {shown}", language.code);
        }
    }
}
