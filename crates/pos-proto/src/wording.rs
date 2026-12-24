// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The `wording` node: HQ's corrections to the till's and the console's words
//! ([ADR-0273](../../../docs/adr/0273-a-language-may-ship-ai-drafted-and-hq-corrects-its-wording.md)).
//!
//! A value is `{ "<language>": { "<message key>": "<text>" } }`. A text replaces the shipped
//! catalogue's message for that key in that language, and deleting it restores the catalogue.
//!
//! This module holds the shape every reader agrees on: what a language tag, a key and a text may
//! be ([`check_texts`], the cloud's strict check at write), how a reader drops what it cannot use
//! ([`PublishedWording`], lenient, as the edge reads it), and how the values of several scopes
//! become the one a store runs ([`merge`]). Whether a key exists, and whether a text keeps its
//! English message's arguments, need the front ends' catalogues: the cloud checks them at write
//! with [`icu_arguments`], and each front end again when it reads.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// Texts by language, then by message key.
pub type Texts = BTreeMap<String, BTreeMap<String, String>>;

/// The most languages one value holds.
pub const MAX_LANGUAGES: usize = 8;

/// The most texts one written value holds, in all its languages together.
pub const MAX_TEXTS: usize = 400;

/// The longest text, in characters.
pub const MAX_TEXT_CHARS: usize = 300;

/// The longest message key, in characters.
pub const MAX_KEY_CHARS: usize = 128;

/// The `wording` node as a store's configuration carries it.
///
/// Read leniently: a language, a key or a text that is not one a value may hold is dropped, and
/// the rest is kept, so one bad entry never hides the others or the catalogue.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct PublishedWording {
    /// The till's texts, by language and key.
    #[serde(
        default,
        deserialize_with = "lenient_texts",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub till: Texts,
    /// The console's texts, by language and key. Written at the tenant only.
    #[serde(
        default,
        deserialize_with = "lenient_texts",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub console: Texts,
    /// The languages HQ marked reviewed, whose AI-draft label the pickers no longer show.
    #[serde(
        default,
        deserialize_with = "lenient_languages",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub reviewed_languages: Vec<String>,
}

impl PublishedWording {
    /// The node's key in a store's configuration document.
    pub const NODE: &'static str = "wording";
}

/// Why a value is not one a wording setting takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WordingRefusal {
    /// Not an object of languages to objects of keys to texts, or a list of distinct language
    /// tags; or a language, key or text that is not one a value may hold.
    NotWording,
    /// More languages or texts than a value holds.
    OverLimit,
}

/// Whether `tag` is a language a value may name: two or three lowercase ASCII letters.
#[must_use]
pub fn is_language(tag: &str) -> bool {
    (2..=3).contains(&tag.len()) && tag.bytes().all(|byte| byte.is_ascii_lowercase())
}

/// Whether `key` is shaped like a message key: a letter, then letters, digits, `_`, `-` and single
/// dots, at most [`MAX_KEY_CHARS`]. Whether the catalogue has it is the caller's check.
#[must_use]
pub fn is_key(key: &str) -> bool {
    key.len() <= MAX_KEY_CHARS
        && key.starts_with(|first: char| first.is_ascii_alphabetic())
        && !key.ends_with('.')
        && !key.contains("..")
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// Whether `text` is one a value may hold: 1 to [`MAX_TEXT_CHARS`] characters, no `<`, `>` or
/// control character (so it is never markup nor an ICU rich-text tag), and a sound ICU message.
#[must_use]
pub fn is_text(text: &str) -> bool {
    let count = text.chars().count();
    (1..=MAX_TEXT_CHARS).contains(&count)
        && !text.chars().any(|c| c == '<' || c == '>' || c.is_control())
        && icu_arguments(text).is_some()
}

/// The strict check of a texts value, as the cloud applies it at write: every language, key and
/// text sound, at most [`MAX_LANGUAGES`] languages and [`MAX_TEXTS`] texts.
///
/// # Errors
///
/// [`WordingRefusal`] naming what is wrong.
pub fn check_texts(value: &serde_json::Value) -> Result<Texts, WordingRefusal> {
    let texts: Texts =
        serde_json::from_value(value.clone()).map_err(|_| WordingRefusal::NotWording)?;
    let sound = texts.iter().all(|(language, keyed)| {
        is_language(language) && keyed.iter().all(|(key, text)| is_key(key) && is_text(text))
    });
    if !sound {
        return Err(WordingRefusal::NotWording);
    }
    let count: usize = texts.values().map(BTreeMap::len).sum();
    if texts.len() > MAX_LANGUAGES || count > MAX_TEXTS {
        return Err(WordingRefusal::OverLimit);
    }
    Ok(texts)
}

/// The strict check of a language list: distinct language tags, at most `max`.
///
/// # Errors
///
/// [`WordingRefusal`] naming what is wrong.
pub fn check_languages(value: &serde_json::Value, max: usize) -> Result<(), WordingRefusal> {
    let list: Vec<String> =
        serde_json::from_value(value.clone()).map_err(|_| WordingRefusal::NotWording)?;
    let distinct = list.iter().enumerate().all(|(index, tag)| {
        is_language(tag) && !list.iter().take(index).any(|earlier| earlier == tag)
    });
    if !distinct {
        return Err(WordingRefusal::NotWording);
    }
    (list.len() <= max)
        .then_some(())
        .ok_or(WordingRefusal::OverLimit)
}

/// The sound part of a texts value: every entry a value may hold, the rest dropped.
#[must_use]
pub fn sound_texts(value: &serde_json::Value) -> Texts {
    let Some(languages) = value.as_object() else {
        return Texts::new();
    };
    languages
        .iter()
        .filter(|(language, _)| is_language(language))
        .filter_map(|(language, keyed)| {
            let keyed: BTreeMap<String, String> = keyed
                .as_object()?
                .iter()
                .filter_map(|(key, text)| {
                    let text = text.as_str()?;
                    (is_key(key) && is_text(text)).then(|| (key.clone(), text.to_owned()))
                })
                .collect();
            (!keyed.is_empty()).then(|| (language.clone(), keyed))
        })
        .collect()
}

/// The texts a store runs from the values that reach it, broadest first: for each language and
/// key, the text of the last value that sets it (ADR-0273 decision 2). Each value is read as
/// [`sound_texts`] reads it.
#[must_use]
pub fn merge<'a>(broadest_first: impl IntoIterator<Item = &'a serde_json::Value>) -> Texts {
    let mut merged = Texts::new();
    for value in broadest_first {
        for (language, keyed) in sound_texts(value) {
            merged.entry(language).or_default().extend(keyed);
        }
    }
    merged
}

/// The argument names an ICU message uses, the arguments inside plural and select branches
/// among them, or `None` when it is not a sound ICU message.
///
/// The subset of ICU the catalogues use: `{name}`, `{name, type}`, `{name, type, style}`, and
/// `plural`, `selectordinal` and `select` with their branches; an apostrophe quotes the
/// characters that would otherwise open or close an argument, and `''` is an apostrophe.
#[must_use]
pub fn icu_arguments(text: &str) -> Option<BTreeSet<String>> {
    let chars: Vec<char> = text.chars().collect();
    let mut reader = Reader {
        chars: &chars,
        at: 0,
        arguments: BTreeSet::new(),
    };
    reader.message(false, false)?;
    (reader.at == chars.len()).then_some(reader.arguments)
}

/// A cursor over an ICU message.
struct Reader<'a> {
    chars: &'a [char],
    at: usize,
    arguments: BTreeSet<String>,
}

impl Reader<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn peek_next(&self) -> Option<char> {
        self.chars.get(self.at + 1).copied()
    }

    fn spaces(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.at += 1;
        }
    }

    fn word(&mut self) -> Option<String> {
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_alphanumeric() || c == '_') {
            self.at += 1;
        }
        if self.at > start {
            Some(self.chars.get(start..self.at)?.iter().collect())
        } else {
            None
        }
    }

    /// A message, up to the end of the text, or up to (not past) the `}` that closes a branch.
    fn message(&mut self, nested: bool, in_plural: bool) -> Option<()> {
        while let Some(c) = self.peek() {
            match c {
                '\'' => self.quote(in_plural),
                '{' => {
                    self.at += 1;
                    self.argument()?;
                }
                '}' => return nested.then_some(()),
                _ => self.at += 1,
            }
        }
        (!nested).then_some(())
    }

    /// An apostrophe: `''`, a quoted run, or a literal apostrophe.
    fn quote(&mut self, in_plural: bool) {
        let next = self.peek_next();
        if next == Some('\'') {
            self.at += 2;
            return;
        }
        let opens = matches!(next, Some('{' | '}' | '|')) || (in_plural && next == Some('#'));
        self.at += 1;
        if !opens {
            return;
        }
        while let Some(c) = self.peek() {
            self.at += 1;
            if c == '\'' {
                if self.peek() == Some('\'') {
                    self.at += 1;
                } else {
                    return;
                }
            }
        }
    }

    /// An argument, after its `{`, through its `}`.
    fn argument(&mut self) -> Option<()> {
        self.spaces();
        let name = self.word()?;
        self.arguments.insert(name);
        self.spaces();
        match self.peek()? {
            '}' => {
                self.at += 1;
                Some(())
            }
            ',' => {
                self.at += 1;
                self.spaces();
                let kind = self.word()?;
                self.spaces();
                match self.peek()? {
                    '}' => {
                        self.at += 1;
                        Some(())
                    }
                    ',' => {
                        self.at += 1;
                        match kind.as_str() {
                            "plural" | "selectordinal" => self.branches(true),
                            "select" => self.branches(false),
                            _ => self.style(),
                        }
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// A number, date or time style, through the argument's `}`.
    fn style(&mut self) -> Option<()> {
        let mut depth = 0_usize;
        while let Some(c) = self.peek() {
            self.at += 1;
            match c {
                '{' => depth += 1,
                '}' if depth == 0 => return Some(()),
                '}' => depth -= 1,
                _ => {}
            }
        }
        None
    }

    /// A plural's or select's branches, through the argument's `}`. At least one branch.
    fn branches(&mut self, plural: bool) -> Option<()> {
        let mut any = false;
        loop {
            self.spaces();
            if self.peek()? == '}' {
                self.at += 1;
                return any.then_some(());
            }
            let start = self.at;
            while self
                .peek()
                .is_some_and(|c| !c.is_whitespace() && c != '{' && c != '}')
            {
                self.at += 1;
            }
            if self.at == start {
                return None;
            }
            let selector: String = self.chars.get(start..self.at)?.iter().collect();
            if plural && selector.starts_with("offset:") {
                continue;
            }
            self.spaces();
            if self.peek()? != '{' {
                return None;
            }
            self.at += 1;
            self.message(true, plural)?;
            self.at += 1;
            any = true;
        }
    }
}

/// Reads a texts value as [`sound_texts`] does; anything else reads as none.
fn lenient_texts<'de, D>(deserializer: D) -> Result<Texts, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(sound_texts(&serde_json::Value::deserialize(deserializer)?))
}

/// Reads a language list, keeping each distinct sound tag; anything else reads as none.
fn lenient_languages<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    let mut kept: Vec<String> = Vec::new();
    for tag in value.as_array().into_iter().flatten() {
        if let Some(tag) = tag.as_str()
            && is_language(tag)
            && !kept.iter().any(|held| held == tag)
        {
            kept.push(tag.to_owned());
        }
    }
    Ok(kept)
}

#[cfg(test)]
mod tests;
