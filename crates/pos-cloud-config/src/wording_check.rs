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
//!
//! [`merged`] is how a wording setting resolves for a store: per language and key across every
//! scope that reaches it, rather than taken whole (decision 2).

use std::collections::BTreeMap;
use std::sync::OnceLock;

use pos_proto::settings::{SettingShape, register};

use crate::settings::{ResolvedSetting, SettingValue, StorePlacement, rank_at};

/// Why a wording text is not one its front end's catalogue takes.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CatalogueRefusal {
    /// The text overrides a key the catalogue does not have (decision 4).
    #[error(
        "`{setting_key}` overrides {key} in {language}, which the catalogue has no message for"
    )]
    UnknownMessageKey {
        /// The setting.
        setting_key: String,
        /// The language.
        language: String,
        /// The key.
        key: String,
    },
    /// The text does not use exactly its English message's arguments (decision 4).
    #[error(
        "`{setting_key}` overrides {key} in {language} without exactly the arguments its English \
         message uses ({arguments})"
    )]
    ArgumentsChanged {
        /// The setting.
        setting_key: String,
        /// The language.
        language: String,
        /// The key.
        key: String,
        /// The English message's arguments, comma-separated.
        arguments: String,
    },
    /// The text overrides a key that is never overridden (decision 5).
    #[error("`{setting_key}` overrides {key}, which cannot be overridden")]
    MessageKeyFixed {
        /// The setting.
        setting_key: String,
        /// The key.
        key: String,
    },
}

impl CatalogueRefusal {
    /// The reason token a `400` names.
    #[must_use]
    pub const fn reason(&self) -> &'static str {
        match self {
            Self::UnknownMessageKey { .. } => "UNKNOWN_MESSAGE_KEY",
            Self::ArgumentsChanged { .. } => "ARGUMENTS_CHANGED",
            Self::MessageKeyFixed { .. } => "MESSAGE_KEY_FIXED",
        }
    }
}

/// `resolved` as a store runs it: a wording setting's texts merged from every value of it that
/// reaches the store at `placement`, broadest first, so for each language and key the most
/// specific scope's text is kept; at one rank the value written later wins and the lower id breaks
/// an exact tie, as for any other setting. Any other setting is returned as it is.
#[must_use]
pub fn merged(
    mut resolved: ResolvedSetting,
    values: &[SettingValue],
    placement: &StorePlacement,
) -> ResolvedSetting {
    let key = format!("{}.{}", resolved.node, resolved.field);
    let is_wording = register()
        .iter()
        .any(|setting| setting.key() == key && setting.shape == SettingShape::Wording);
    if !is_wording {
        return resolved;
    }
    let mut reaching: Vec<(u8, &SettingValue)> = values
        .iter()
        .filter(|value| value.setting_key == key)
        .filter_map(|value| {
            rank_at(placement, value.scope.known(), &value.scope_id).map(|rank| (rank, value))
        })
        .collect();
    reaching.sort_by(|(rank, value), (other_rank, other)| {
        other_rank
            .cmp(rank)
            .then(value.update_time.cmp(&other.update_time))
            .then(other.scope_id.cmp(&value.scope_id))
    });
    let texts = pos_proto::wording::merge(reaching.iter().map(|(_, value)| &value.value));
    if let Ok(value) = serde_json::to_value(texts) {
        resolved.value = value;
    }
    resolved
}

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
pub fn refusal(setting_key: &str, value: &serde_json::Value) -> Option<CatalogueRefusal> {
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
) -> Option<CatalogueRefusal> {
    let texts = pos_proto::wording::check_texts(value).ok()?;
    for (language, keyed) in &texts {
        for (key, text) in keyed {
            let Some(english) = catalogue.get(key) else {
                return Some(CatalogueRefusal::UnknownMessageKey {
                    setting_key: setting_key.to_owned(),
                    language: language.clone(),
                    key: key.clone(),
                });
            };
            if is_fixed(key) {
                return Some(CatalogueRefusal::MessageKeyFixed {
                    setting_key: setting_key.to_owned(),
                    key: key.clone(),
                });
            }
            let wanted = pos_proto::wording::icu_arguments(english).unwrap_or_default();
            if pos_proto::wording::icu_arguments(text).as_ref() != Some(&wanted) {
                return Some(CatalogueRefusal::ArgumentsChanged {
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
            Some(CatalogueRefusal::UnknownMessageKey { .. })
        ));
        let fixed = json!({ "ja": { "settings.item.shift.drawer.confirm": "確認" } });
        assert!(matches!(
            refusal_against(TILL_KEY, &fixed, &catalogue()),
            Some(CatalogueRefusal::MessageKeyFixed { .. })
        ));
        for text in ["合計", "合計 {total}", "合計 {amount} {extra}"] {
            let reworded = json!({ "ja": { "pay.total": text } });
            assert!(
                matches!(
                    refusal_against(TILL_KEY, &reworded, &catalogue()),
                    Some(CatalogueRefusal::ArgumentsChanged { .. })
                ),
                "{text}"
            );
        }
    }

    /// Decision 2: wording is merged per language and key, the narrowest scope winning.
    #[test]
    fn wording_is_merged_per_language_and_key() {
        use pos_proto::settings::SettingScope;
        use pos_proto::wire_enum::Open;

        use crate::settings::resolve_for_store;

        let write = |scope: SettingScope, scope_id: &str, texts: serde_json::Value| SettingValue {
            setting_key: TILL_KEY.to_owned(),
            scope: Open::from_known(scope),
            scope_id: scope_id.to_owned(),
            value: texts,
            update_time: pos_proto::time::Timestamp::from_milliseconds_since_epoch(1)
                .expect("a valid instant"),
            pack_country_code: None,
        };
        let values = [
            write(
                SettingScope::Tenant,
                "tenant",
                json!({ "ja": { "pay.total": "合計", "pay.change": "お釣り" } }),
            ),
            write(
                SettingScope::Store,
                "store",
                json!({ "ja": { "pay.total": "お会計" } }),
            ),
            write(
                SettingScope::Store,
                "another",
                json!({ "ja": { "pay.change": "x" } }),
            ),
        ];
        let placement = StorePlacement {
            tenant_id: "tenant".to_owned(),
            brand_id: None,
            store_group_ids: Vec::new(),
            store_id: "store".to_owned(),
            country_code: None,
        };
        let resolved = resolve_for_store(&values, &placement);
        assert_eq!(resolved.len(), 1);
        assert_eq!(
            resolved.first().map(|setting| &setting.value),
            Some(&json!({ "ja": { "pay.change": "お釣り", "pay.total": "お会計" } }))
        );
        assert_eq!(
            resolved.first().map(|setting| setting.scope),
            Some(SettingScope::Store)
        );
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
