// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The cloud's own checks on a `receipt.templates` value
//! ([ADR-0207](../../../docs/adr/0207-a-receipt-is-a-structured-template-per-store-and-channel.md)
//! decision 3), beyond the register's structural one ([`pos_proto::receipt::check_templates`]):
//!
//! - every header and footer key is in the tenant's translation grid with an `en` value, so a
//!   receipt can always print it in English;
//! - no template turns off a section a country's law requires, as each compiled-in country module
//!   states it (`pos_country::CountryModule::receipt_required_sections`). A cell serves one
//!   country (ADR-0011), so the countries compiled into the cloud are the countries of the stores a
//!   value can reach.
//!
//! A `receipt.document_templates` value's keys are held to the same grid
//! ([ADR-0297](../../../docs/adr/0297-a-print-is-bound-to-its-trigger-template-printer-and-copies.md)
//! decision 2).

use pos_proto::WireEnum;
use pos_proto::locale::CountryCode;
use pos_proto::receipt::{
    ReceiptModifierRows, ReceiptSection, ReceiptTemplate, check_document_templates, check_templates,
};
use pos_proto::text::TranslationKey;

use crate::settings::{ResolvedSetting, SettingRefusal};

/// The key of the setting these checks are for.
pub const TEMPLATES_KEY: &str = "receipt.templates";

/// The key of the named templates a print binding points at (ADR-0297 decision 2).
pub const DOCUMENT_TEMPLATES_KEY: &str = "receipt.document_templates";

/// The setting that edits the countries' required sections
/// ([ADR-0298](../../../docs/adr/0298-the-receipts-modifier-rows-and-the-e-invoices-combo-rows-are-settings-until-legal-answers.md)
/// decision 1).
pub const MODIFIER_ROWS_KEY: &str = "receipt.modifier_rows";

/// A country and the optional sections its law requires.
pub type RequiredSections = (CountryCode, Vec<ReceiptSection>);

/// The `receipt.modifier_rows` one store resolves to, from `resolved`: absent, unspecified or
/// unknown reads as [`ReceiptModifierRows::Required`], and so does `OPTIONAL` where a compiled-in
/// country forbids it (`optional_forbidden`), since a forbidden value never applies.
#[must_use]
pub fn resolved_modifier_rows(
    resolved: &[ResolvedSetting],
    optional_forbidden: bool,
) -> ReceiptModifierRows {
    let optional = resolved
        .iter()
        .find(|setting| format!("{}.{}", setting.node, setting.field) == MODIFIER_ROWS_KEY)
        .and_then(|setting| setting.value.as_str())
        .is_some_and(|token| token == ReceiptModifierRows::Optional.as_wire());
    if optional && !optional_forbidden {
        ReceiptModifierRows::Optional
    } else {
        ReceiptModifierRows::Required
    }
}

/// The countries' `required` sections as a write that reaches places resolving to `rows` must
/// keep: the modifiers are waived only where every place resolves to `OPTIONAL`, so one place
/// that still requires them keeps them required for the write. With no place, nothing is waived.
#[must_use]
pub fn required_where(
    required: &[RequiredSections],
    rows: impl IntoIterator<Item = ReceiptModifierRows>,
) -> Vec<RequiredSections> {
    let mut rows = rows.into_iter().peekable();
    let waived = rows.peek().is_some() && rows.all(|rows| rows == ReceiptModifierRows::Optional);
    let applied = if waived {
        ReceiptModifierRows::Optional
    } else {
        ReceiptModifierRows::Required
    };
    required
        .iter()
        .map(|(country, sections)| (*country, applied.required_sections(sections)))
        .collect()
}

/// The first refusal a `receipt.templates` value earns, or `None` when the cloud may write it.
///
/// `has_fallback` answers whether a translation key is in the tenant's grid with a non-empty `en`
/// value. `required` lists each compiled-in country and the sections it requires. A value the
/// register refuses is not this function's to judge, and earns `None` here: the register's own
/// check has refused it already.
#[must_use]
pub fn refusal(
    value: &serde_json::Value,
    has_fallback: impl Fn(&str) -> bool,
    required: &[RequiredSections],
) -> Option<SettingRefusal> {
    let templates = check_templates(value).ok()?;
    let every: Vec<&ReceiptTemplate> = templates
        .base
        .iter()
        .chain(templates.channels.values())
        .collect();
    let keys = every
        .iter()
        .flat_map(|template| template.header_keys.iter().chain(&template.footer_keys));
    if let Some(refused) = unknown_key(TEMPLATES_KEY, keys, &has_fallback) {
        return Some(refused);
    }
    for template in &every {
        for section in template.sections.turned_off() {
            if let Some((country, _)) = required
                .iter()
                .find(|(_, sections)| sections.contains(&section))
            {
                return Some(SettingRefusal::SectionRequired {
                    setting_key: TEMPLATES_KEY.to_owned(),
                    section,
                    country_code: *country,
                });
            }
        }
    }
    None
}

/// The first refusal a `receipt.document_templates` value earns, or `None`: every header and
/// footer key is in the tenant's grid with an `en` value, as `has_fallback` answers. A value the
/// register refuses earns `None` here, as for [`refusal`].
#[must_use]
pub fn document_templates_refusal(
    value: &serde_json::Value,
    has_fallback: impl Fn(&str) -> bool,
) -> Option<SettingRefusal> {
    let named = check_document_templates(value).ok()?;
    unknown_key(
        DOCUMENT_TEMPLATES_KEY,
        named
            .iter()
            .flat_map(|named| named.header_keys.iter().chain(&named.footer_keys)),
        has_fallback,
    )
}

/// The refusal naming the first of `keys` the grid has no `en` value for, written to
/// `setting_key`.
fn unknown_key<'a>(
    setting_key: &str,
    mut keys: impl Iterator<Item = &'a TranslationKey>,
    has_fallback: impl Fn(&str) -> bool,
) -> Option<SettingRefusal> {
    keys.find(|key| !has_fallback(key.as_str()))
        .map(|key| SettingRefusal::UnknownTranslationKey {
            setting_key: setting_key.to_owned(),
            translation_key: key.as_str().to_owned(),
        })
}

#[cfg(test)]
mod tests {
    use pos_proto::locale::CountryCode;
    use pos_proto::receipt::ReceiptSection;
    use serde_json::json;

    use super::{DOCUMENT_TEMPLATES_KEY, TEMPLATES_KEY, document_templates_refusal, refusal};
    use crate::settings::SettingRefusal;

    fn grid(key: &str) -> bool {
        matches!(key, "receipt.footer.thanks" | "receipt.header.welcome")
    }

    fn vietnam() -> Vec<(CountryCode, Vec<ReceiptSection>)> {
        vec![(CountryCode::VN, vec![ReceiptSection::Modifiers])]
    }

    #[test]
    fn keys_in_the_grid_and_optional_sections_off_are_written() {
        let value = json!({
            "base": {
                "header_keys": ["receipt.header.welcome"],
                "footer_keys": ["receipt.footer.thanks"],
                "sections": { "payments": false, "change_line": false, "second_language": false }
            },
            "channels": { "SALES_CHANNEL_TAKEAWAY": { "footer_keys": ["receipt.footer.thanks"] } }
        });
        assert_eq!(refusal(&value, grid, &vietnam()), None);
        assert_eq!(refusal(&json!({}), grid, &vietnam()), None);
    }

    #[test]
    fn a_key_without_an_english_value_is_refused_in_any_template() {
        for value in [
            json!({ "base": { "header_keys": ["receipt.header.missing"] } }),
            json!({ "channels": { "SALES_CHANNEL_QR": { "footer_keys": ["receipt.header.missing"] } } }),
        ] {
            assert_eq!(
                refusal(&value, grid, &vietnam()),
                Some(SettingRefusal::UnknownTranslationKey {
                    setting_key: TEMPLATES_KEY.to_owned(),
                    translation_key: "receipt.header.missing".to_owned(),
                }),
                "{value}"
            );
        }
    }

    /// ADR-0297 decision 2: a named template's keys are held to the same grid.
    #[test]
    fn a_named_templates_key_without_an_english_value_is_refused() {
        let named = |key: &str| {
            json!([{ "template_id": "kitchen_big",
                     "document_kind": "PRINT_DOCUMENT_KIND_KITCHEN_TICKET",
                     "footer_keys": [key] }])
        };
        assert_eq!(
            document_templates_refusal(&named("receipt.footer.thanks"), grid),
            None
        );
        assert_eq!(
            document_templates_refusal(&named("receipt.header.missing"), grid),
            Some(SettingRefusal::UnknownTranslationKey {
                setting_key: DOCUMENT_TEMPLATES_KEY.to_owned(),
                translation_key: "receipt.header.missing".to_owned(),
            })
        );
    }

    /// ADR-0298 decision 1: the modifiers are waived only where every place a write reaches
    /// resolves to `OPTIONAL`; a forbidden `OPTIONAL` reads as `REQUIRED`.
    #[test]
    fn modifier_rows_waive_the_modifiers_only_where_every_place_is_optional() {
        use pos_proto::receipt::ReceiptModifierRows::{Optional, Required};

        use super::{required_where, resolved_modifier_rows};
        use crate::settings::ResolvedSetting;
        use pos_proto::settings::SettingScope;

        let off = json!({ "base": { "sections": { "modifiers": false } } });
        let optional = required_where(&vietnam(), [Optional, Optional]);
        assert_eq!(refusal(&off, grid, &optional), None);
        for mixed in [vec![Optional, Required], vec![Required], Vec::new()] {
            let kept = required_where(&vietnam(), mixed.clone());
            assert!(refusal(&off, grid, &kept).is_some(), "{mixed:?}");
        }

        let held = |token: &str| {
            vec![ResolvedSetting {
                node: "receipt",
                field: "modifier_rows",
                value: json!(token),
                scope: SettingScope::Tenant,
                scope_id: "T".to_owned(),
            }]
        };
        assert_eq!(resolved_modifier_rows(&[], false), Required);
        assert_eq!(
            resolved_modifier_rows(&held("RECEIPT_MODIFIER_ROWS_OPTIONAL"), false),
            Optional
        );
        assert_eq!(
            resolved_modifier_rows(&held("RECEIPT_MODIFIER_ROWS_OPTIONAL"), true),
            Required
        );
        assert_eq!(
            resolved_modifier_rows(&held("RECEIPT_MODIFIER_ROWS_REQUIRED"), false),
            Required
        );
    }

    #[test]
    fn a_section_the_country_requires_cannot_be_turned_off() {
        let value = json!({
            "channels": { "SALES_CHANNEL_DELIVERY": { "sections": { "modifiers": false } } }
        });
        assert_eq!(
            refusal(&value, grid, &vietnam()),
            Some(SettingRefusal::SectionRequired {
                setting_key: TEMPLATES_KEY.to_owned(),
                section: ReceiptSection::Modifiers,
                country_code: CountryCode::VN,
            })
        );
        // A country that requires nothing lets it go.
        assert_eq!(
            refusal(&value, grid, &[(CountryCode::ZZ, Vec::new())]),
            None
        );
        // On is never refused.
        let on = json!({ "base": { "sections": { "modifiers": true } } });
        assert_eq!(refusal(&on, grid, &vietnam()), None);
    }
}
