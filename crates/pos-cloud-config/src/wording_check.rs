// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a write of `wording.till` or `wording.console` is checked against beyond the register's
//! shape: the front end's English catalogue and the keys that are never overridden
//! ([ADR-0273](../../../docs/adr/0273-a-language-may-ship-ai-drafted-and-hq-corrects-its-wording.md)
//! decisions 4 and 5).
//!
//! The catalogues and the rules are the front ends' own files, embedded at build time, as the
//! console's catalogue already is for confirmation notices; so a key renamed in a front end is one
//! the cloud stops taking in the same release.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::settings::SettingRefusal;

/// The till's English catalogue.
const TILL_EN: &str = include_str!("../../../ui/src/i18n/en.json");

/// The console's English catalogue.
const CONSOLE_EN: &str = include_str!("../../../dashboard/src/i18n/en.json");

/// The rules both front ends and the cloud share.
const RULES: &str = include_str!("../../../packages/shared/i18n/wording-rules.json");

/// The wording setting of the till.
pub const TILL_KEY: &str = "wording.till";

/// The wording setting of the console.
pub const CONSOLE_KEY: &str = "wording.console";

/// An English catalogue: message by key.
type Catalogue = BTreeMap<String, String>;

fn parsed(text: &str) -> Catalogue {
    serde_json::from_str(text).unwrap_or_default()
}

fn till() -> &'static Catalogue {
    static TILL: OnceLock<Catalogue> = OnceLock::new();
    TILL.get_or_init(|| parsed(TILL_EN))
}

fn console() -> &'static Catalogue {
    static CONSOLE: OnceLock<Catalogue> = OnceLock::new();
    CONSOLE.get_or_init(|| parsed(CONSOLE_EN))
}

fn fixed_patterns() -> &'static Vec<String> {
    static FIXED: OnceLock<Vec<String>> = OnceLock::new();
    FIXED.get_or_init(|| {
        serde_json::from_str::<serde_json::Value>(RULES)
            .ok()
            .and_then(|rules| serde_json::from_value(rules["fixed"].clone()).ok())
            .unwrap_or_default()
    })
}

/// Whether `key` matches `pattern`, where `*` matches any run of characters.
#[must_use]
pub fn matches(pattern: &str, key: &str) -> bool {
    let mut parts = pattern.split('*');
    let Some(first) = parts.next() else {
        return pattern == key;
    };
    let Some(mut rest) = key.strip_prefix(first) else {
        return false;
    };
    let parts: Vec<&str> = parts.collect();
    let Some((last, middle)) = parts.split_last() else {
        return rest.is_empty();
    };
    for part in middle {
        match rest.find(part) {
            Some(at) => rest = rest.get(at + part.len()..).unwrap_or_default(),
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// Whether `key` is never overridden (ADR-0273 decision 5).
#[must_use]
pub fn is_fixed(key: &str) -> bool {
    fixed_patterns().iter().any(|pattern| matches(pattern, key))
}

/// The refusal a write of `value` to `setting_key` answers, or `None` to write it. Only the two
/// wording settings are checked here, after the register has taken the value's shape.
#[must_use]
pub fn refusal(setting_key: &str, value: &serde_json::Value) -> Option<SettingRefusal> {
    let catalogue = match setting_key {
        TILL_KEY => till(),
        CONSOLE_KEY => console(),
        _ => return None,
    };
    refusal_against(setting_key, value, catalogue)
}

/// [`refusal`] against `catalogue`, which a test passes its own of.
fn refusal_against(
    setting_key: &str,
    value: &serde_json::Value,
    catalogue: &Catalogue,
) -> Option<SettingRefusal> {
    let texts = pos_proto::wording::check_texts(value).ok()?;
    for (language, keyed) in &texts {
        for (key, text) in keyed {
            let Some(english) = catalogue.get(key) else {
                return Some(SettingRefusal::UnknownMessageKey {
                    setting_key: setting_key.to_owned(),
                    language: language.clone(),
                    key: key.clone(),
                });
            };
            if is_fixed(key) {
                return Some(SettingRefusal::MessageKeyFixed {
                    setting_key: setting_key.to_owned(),
                    key: key.clone(),
                });
            }
            let wanted = pos_proto::wording::icu_arguments(english).unwrap_or_default();
            if pos_proto::wording::icu_arguments(text).as_ref() != Some(&wanted) {
                return Some(SettingRefusal::ArgumentsChanged {
                    setting_key: setting_key.to_owned(),
                    language: language.clone(),
                    key: key.clone(),
                    arguments: wanted.into_iter().collect::<Vec<_>>().join(", "),
                });
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn catalogue() -> Catalogue {
        [
            ("pay.total", "Total {amount}"),
            ("pay.title", "Pay"),
            ("settings.item.shift.drawer.confirm", "I confirm"),
        ]
        .into_iter()
        .map(|(key, text)| (key.to_owned(), text.to_owned()))
        .collect()
    }

    #[test]
    fn a_known_key_with_its_arguments_is_taken() {
        let value = json!({ "ja": { "pay.total": "合計 {amount}", "pay.title": "お会計" } });
        assert_eq!(refusal_against(TILL_KEY, &value, &catalogue()), None);
    }

    #[test]
    fn an_unknown_fixed_or_reworded_key_is_refused() {
        let unknown = json!({ "ja": { "pay.nothing": "x" } });
        assert!(matches!(
            refusal_against(TILL_KEY, &unknown, &catalogue()),
            Some(SettingRefusal::UnknownMessageKey { .. })
        ));
        let fixed = json!({ "ja": { "settings.item.shift.drawer.confirm": "確認" } });
        assert!(matches!(
            refusal_against(TILL_KEY, &fixed, &catalogue()),
            Some(SettingRefusal::MessageKeyFixed { .. })
        ));
        for text in ["合計", "合計 {total}", "合計 {amount} {extra}"] {
            let reworded = json!({ "ja": { "pay.total": text } });
            assert!(
                matches!(
                    refusal_against(TILL_KEY, &reworded, &catalogue()),
                    Some(SettingRefusal::ArgumentsChanged { .. })
                ),
                "{text}"
            );
        }
    }

    #[test]
    fn other_settings_are_not_checked_here() {
        assert_eq!(refusal("shift.blind_close", &json!(true)), None);
    }

    #[test]
    fn patterns_match_any_run() {
        assert!(matches(
            "settings.item.*.confirm",
            "settings.item.shift.drawer.confirm"
        ));
        assert!(!matches(
            "settings.item.*.confirm",
            "settings.item.shift.drawer.title"
        ));
        assert!(matches("language.ai_draft*", "language.ai_draft"));
        assert!(matches("language.ai_draft*", "language.ai_draft_hint"));
        assert!(!matches("language.ai_draft*", "language.name"));
        assert!(matches("a", "a") && !matches("a", "ab"));
    }

    #[test]
    fn the_embedded_files_are_read() {
        assert!(till().len() > 100 && console().len() > 100);
        assert!(is_fixed("settings.item.example.confirm"));
    }
}
