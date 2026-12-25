// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! One word per concept on every screen, and one spelling style per language (run by
//! `cargo xtask i18n`; docs/glossary.md, Screen words).
//!
//! The words are data: `packages/shared/i18n/terms.json`, the terms register. Every catalogue of
//! the till (`ui/`), the console (`dashboard/`) and the guest page (`guest/`) fails when a text:
//!
//! - holds a phrase a term forbids in its language ("Hết hàng" for a dish that has run out), read as
//!   [`super::i18n_names`] reads a text: lower case, code and simple placeholders taken out, a phrase
//!   in Latin script matched as whole words and one in Japanese anywhere;
//! - is a key a term names for its front end and does not read exactly the term's word (the till's
//!   nav overflow is «Khác», never «Thêm» or «Menu»);
//! - breaks a spelling rule: in Vietnamese the tone mark of an open `oa`, `oe` or `uy` goes on the
//!   first vowel («hóa», not «hoá»), checked by pattern rather than word by word.
//!
//! A term naming a key that a front end's catalogue lacks is a finding too, so the register cannot
//! go stale when a key is renamed.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::Error;
use super::i18n_names::{is_word_char, readable};
use crate::Finding;

const RULE: &str = "i18n";

/// The register.
pub const TERMS: &str = "packages/shared/i18n/terms.json";

/// The terms register: the owner's words and each language's spelling rules.
#[derive(Debug, Deserialize)]
pub struct Register {
    terms: Vec<Term>,
    #[serde(default)]
    spelling: Vec<Spelling>,
}

/// One concept and its word in each language.
#[derive(Debug, Deserialize)]
struct Term {
    meaning: String,
    words: BTreeMap<String, String>,
    #[serde(default)]
    forbidden: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    keys: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    key_words: BTreeMap<String, String>,
}

/// Where a language puts a tone mark: on `glide` in an open syllable of `glide` and a vowel.
#[derive(Debug, Deserialize)]
struct Spelling {
    language: String,
    glide: char,
    marked: String,
    #[serde(default)]
    not_after: String,
    example: String,
}

impl Term {
    /// The exact text a key this term names must hold in `language`.
    fn key_word(&self, language: &str) -> Option<&String> {
        self.key_words
            .get(language)
            .or_else(|| self.words.get(language))
    }
}

/// Reads the register.
///
/// # Errors
///
/// When the text is not the register's shape.
pub fn parse(text: &str) -> Result<Register, Error> {
    Ok(serde_json::from_str(text)?)
}

/// Whether `phrase` is matched as whole words: it is in Latin script, which separates its words.
fn whole_words(phrase: &str) -> bool {
    !phrase.chars().any(|c| c >= '\u{3000}')
}

/// Whether the read text `text` holds `phrase` (already lower case).
fn holds(text: &str, phrase: &str) -> bool {
    let whole = whole_words(phrase);
    text.match_indices(phrase).any(|(at, found)| {
        !whole
            || (!text[..at].chars().next_back().is_some_and(is_word_char)
                && !text[at + found.len()..]
                    .chars()
                    .next()
                    .is_some_and(is_word_char))
    })
}

/// The words of `text` that put a tone mark where `rule` says it does not go.
fn misspelt(text: &str, rule: &Spelling) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut found = Vec::new();
    for (at, pair) in chars.windows(2).enumerate() {
        let open = !chars.get(at + 2).is_some_and(|c| c.is_alphabetic());
        let after_exception = at
            .checked_sub(1)
            .and_then(|before| chars.get(before))
            .is_some_and(|c| rule.not_after.contains(*c));
        if pair[0] == rule.glide && rule.marked.contains(pair[1]) && open && !after_exception {
            let start = chars[..at]
                .iter()
                .rposition(|c| !c.is_alphabetic())
                .map_or(0, |space| space + 1);
            found.push(chars[start..at + 2].iter().collect());
        }
    }
    found
}

/// The findings for one catalogue of `front_end`: `entries` are its keys and texts.
#[must_use]
pub fn findings(
    register: &Register,
    front_end: &str,
    file: &str,
    language: &str,
    entries: &[(String, String)],
) -> Vec<Finding> {
    let mut findings = Vec::new();
    let texts: BTreeMap<&str, &str> = entries
        .iter()
        .map(|(key, text)| (key.as_str(), text.as_str()))
        .collect();
    for term in &register.terms {
        let canonical = term.words.get(language).map_or("", String::as_str);
        for phrase in term.forbidden.get(language).into_iter().flatten() {
            let phrase = phrase.to_lowercase();
            for (key, text) in entries {
                if holds(&readable(text), &phrase) {
                    findings.push(
                        Finding::new(file, RULE, format!("`{key}` says \u{201c}{phrase}\u{201d}, which the terms register forbids for \u{201c}{}\u{201d}", term.meaning))
                            .with_hint(format!("write \u{201c}{canonical}\u{201d} ({TERMS}; docs/glossary.md, Screen words)")),
                    );
                }
            }
        }
        let Some(word) = term.key_word(language) else {
            continue;
        };
        for key in term.keys.get(front_end).into_iter().flatten() {
            match texts.get(key.as_str()) {
                None => findings.push(
                    Finding::new(file, RULE, format!("has no `{key}`, which the terms register names for \u{201c}{}\u{201d}", term.meaning))
                        .with_hint(format!("a renamed key is renamed in {TERMS} too")),
                ),
                Some(text) if *text != word => findings.push(
                    Finding::new(file, RULE, format!("`{key}` reads \u{201c}{text}\u{201d}, but the terms register's word for \u{201c}{}\u{201d} is \u{201c}{word}\u{201d}", term.meaning))
                        .with_hint(format!("write \u{201c}{word}\u{201d}, or change the word in {TERMS} once the owner has chosen it")),
                ),
                Some(_) => {}
            }
        }
    }
    for rule in register
        .spelling
        .iter()
        .filter(|rule| rule.language == language)
    {
        for (key, text) in entries {
            for word in misspelt(&readable(text), rule) {
                findings.push(
                    Finding::new(
                        file,
                        RULE,
                        format!("`{key}` writes \u{201c}{word}\u{201d} in the old tone-mark style"),
                    )
                    .with_hint(format!(
                        "put the mark on \u{201c}{}\u{201d} in an open syllable: {} ({TERMS})",
                        rule.glide, rule.example
                    )),
                );
            }
        }
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::{Register, findings, parse};

    const REGISTER: &str = r#"{
      "terms": [
        { "concept": "sold_out", "meaning": "A dish that has run out",
          "words": { "en": "Sold out", "vi": "Hết món", "ja": "品切れ" },
          "forbidden": { "en": ["out of stock"], "vi": ["hết hàng"], "ja": ["売り切れ"] } },
        { "concept": "menu", "meaning": "The list of dishes", "words": { "vi": "Thực đơn" },
          "forbidden": { "vi": ["menu"] } },
        { "concept": "nav_overflow", "meaning": "The nav overflow",
          "words": { "en": "More", "vi": "Khác" }, "keys": { "ui": ["nav.menu"] } },
        { "concept": "sent", "meaning": "Sent", "words": { "vi": "Gửi bếp → Đã gửi bếp" },
          "keys": { "ui": ["order.fired"] }, "key_words": { "vi": "Đã gửi bếp" } }
      ],
      "spelling": [
        { "language": "vi", "glide": "o", "marked": "áàảãạéèẻẽẹ", "example": "hóa" },
        { "language": "vi", "glide": "u", "marked": "ýỳỷỹỵ", "not_after": "q", "example": "thủy" }
      ]
    }"#;

    fn register() -> Register {
        match parse(REGISTER) {
            Ok(register) => register,
            Err(error) => panic!("the test register parses: {error}"),
        }
    }

    fn messages(front_end: &str, language: &str, entries: &[(&str, &str)]) -> Vec<String> {
        let entries: Vec<(String, String)> = entries
            .iter()
            .map(|(key, text)| ((*key).to_owned(), (*text).to_owned()))
            .collect();
        findings(&register(), front_end, "x.json", language, &entries)
            .into_iter()
            .map(|finding| finding.message)
            .collect()
    }

    #[test]
    fn the_registers_words_pass() {
        let ok = [
            ("a", "Hết món"),
            ("b", "Thực đơn trong {menu}"),
            ("nav.menu", "Khác"),
            ("order.fired", "Đã gửi bếp"),
            (
                "c",
                "In hóa đơn, xóa, khóa, thủy, tùy chọn, quý khách, hoàn tất, toàn bộ",
            ),
        ];
        assert_eq!(messages("ui", "vi", &ok), Vec::<String>::new());
        assert_eq!(
            messages("ui", "en", &[("nav.menu", "More"), ("a", "Sold out")]),
            Vec::<String>::new()
        );
        assert_eq!(
            messages("guest", "ja", &[("a", "品切れ")]),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_forbidden_phrase_fails_in_any_case_and_only_as_whole_words() {
        assert_eq!(messages("dashboard", "vi", &[("a", "Hết hàng")]).len(), 1);
        assert_eq!(
            messages("dashboard", "en", &[("a", "Out of stock")]).len(),
            1
        );
        assert_eq!(
            messages("guest", "ja", &[("a", "ただいま売り切れです")]).len(),
            1
        );
        assert_eq!(
            messages("dashboard", "vi", &[("a", "Menu đã được tải lại")]).len(),
            1
        );
        assert_eq!(messages("dashboard", "vi", &[("a", "Menus")]).len(), 0);
        assert_eq!(
            messages("dashboard", "vi", &[("a", "Mở `menu.json`")]).len(),
            0
        );
    }

    #[test]
    fn a_named_key_reads_the_registers_word_exactly() {
        let wrong = messages(
            "ui",
            "vi",
            &[("nav.menu", "Thêm"), ("order.fired", "Đã báo bếp")],
        );
        assert_eq!(wrong.len(), 2, "{wrong:?}");
        assert!(wrong[0].contains("\u{201c}Khác\u{201d}"), "{wrong:?}");
        assert!(wrong[1].contains("\u{201c}Đã gửi bếp\u{201d}"), "{wrong:?}");
        // Another front end's key of the same name is not the till's nav.
        assert_eq!(
            messages("dashboard", "vi", &[("nav.menu", "Điều hướng")]),
            Vec::<String>::new()
        );
        // A language the term gives no word in is not held.
        assert_eq!(
            messages("ui", "ja", &[("nav.menu", "その他")]),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_key_the_register_names_must_exist() {
        let missing = messages("ui", "en", &[("a", "Sold out")]);
        assert_eq!(missing.len(), 1, "{missing:?}");
        assert!(missing[0].contains("has no `nav.menu`"), "{missing:?}");
    }

    #[test]
    fn the_old_tone_mark_style_fails_by_pattern() {
        let old = messages(
            "guest",
            "vi",
            &[
                ("a", "In hoá đơn"),
                ("b", "Xoá hết"),
                ("c", "Khoẻ"),
                ("d", "Huỷ — tuỳ"),
            ],
        );
        assert_eq!(old.len(), 5, "{old:?}");
        assert!(old[0].contains("\u{201c}hoá\u{201d}"), "{old:?}");
        assert!(old[3].contains("\u{201c}huỷ\u{201d}"), "{old:?}");
        // English and Japanese have no such rule.
        assert_eq!(messages("guest", "en", &[("a", "Hoá")]).len(), 0);
    }
}
