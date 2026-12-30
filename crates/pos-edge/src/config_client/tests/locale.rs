// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Currency, time zone, number format, till money and the languages of a published locale.

use pos_proto::SalesChannel;
use pos_proto::ids::{MenuItemId, ModifierGroupId, TaxClassId};
use pos_proto::menu::{MenuBook, MenuCatalog, MenuEntry, MenuModifierGroup};
use pos_proto::money::{CurrencyCode, Money};
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;

use super::super::session_from_config;
use super::item;
use crate::app::EdgeSession;

#[test]
fn the_country_language_is_what_the_locale_node_says_and_nothing_once_it_says_none() {
    let locale = |language: Option<&str>| {
        let mut node = serde_json::json!({
            "currency_code": "VND", "timezone": "Asia/Ho_Chi_Minh", "cutoff_hour": 4,
        });
        if let Some(language) = language {
            node["country_language"] = serde_json::json!(language);
        }
        serde_json::json!({ "locale": node })
    };
    let vietnam = session_from_config(&EdgeSession::bootstrap(), &locale(Some("vi")));
    assert_eq!(vietnam.country_language.as_deref(), Some("vi"));
    // A locale published before the field existed, or for a country the cloud has no pack for.
    assert_eq!(
        session_from_config(&vietnam, &locale(None)).country_language,
        None
    );
    assert_eq!(
        session_from_config(&vietnam, &locale(Some(" "))).country_language,
        None
    );
}

/// The store's tax rounding (ADR-0160) is what its `locale` node's setting says: down where it
/// says down, beside the country's fields or without them, and half-up where it says nothing,
/// says something this release does not know, or the node is gone. A node the setting cannot
/// be read from keeps the mode the store had.
#[test]
fn the_tax_rounding_is_what_the_locale_node_says_and_half_up_otherwise() {
    use pos_proto::locale::TaxRounding;

    let rounding = |base: &EdgeSession, locale: serde_json::Value| {
        session_from_config(base, &serde_json::json!({ "locale": locale })).tax_rounding
    };
    let base = EdgeSession::bootstrap();
    assert_eq!(base.tax_rounding, TaxRounding::HalfUp);

    let japan = serde_json::json!({
        "currency_code": "JPY", "timezone": "Asia/Tokyo", "cutoff_hour": 4,
        "prices_include_tax": true, "tax_rounding": "TAX_ROUNDING_DOWN",
    });
    let down = session_from_config(&base, &serde_json::json!({ "locale": japan }));
    assert_eq!(down.tax_rounding, TaxRounding::Down);
    assert!(
        down.prices_include_tax,
        "the country's fields still apply beside it"
    );
    // The setting alone, which a store has before its locale is first published.
    assert_eq!(
        rounding(
            &base,
            serde_json::json!({ "tax_rounding": "TAX_ROUNDING_DOWN" })
        ),
        TaxRounding::Down
    );

    for half_up in [
        serde_json::json!({ "currency_code": "JPY", "timezone": "Asia/Tokyo", "cutoff_hour": 4 }),
        serde_json::json!({ "tax_rounding": "TAX_ROUNDING_HALF_UP" }),
        serde_json::json!({ "tax_rounding": "TAX_ROUNDING_UNSPECIFIED" }),
        serde_json::json!({ "tax_rounding": "TAX_ROUNDING_HALF_EVEN" }),
    ] {
        assert_eq!(
            rounding(&down, half_up.clone()),
            TaxRounding::HalfUp,
            "{half_up}"
        );
    }
    assert_eq!(
        session_from_config(&down, &serde_json::json!({})).tax_rounding,
        TaxRounding::HalfUp,
        "a document with no locale node carries no setting"
    );
    assert_eq!(
        rounding(&down, serde_json::json!({ "tax_rounding": 5 })),
        TaxRounding::Down,
        "a setting that cannot be read keeps the mode the store had"
    );
}

/// The `qr` guardrails and the `retention` node, read through their types in `pos-proto`, leave
/// the session's value wherever a field is absent or malformed, as their field-by-field
/// reading did before the types; a malformed setting beside the guardrails still does not stop
/// them being read; and a `qr` node that is not an object sets nothing, its setting included.
#[test]
fn a_typed_node_leaves_the_sessions_value_where_its_field_is_absent_or_malformed() {
    let mut base = EdgeSession::bootstrap();
    base.qr_staff_confirmation_required = false;
    base.event_log_days = 45;
    for document in [
        serde_json::json!({ "other": true }),
        serde_json::json!({ "qr": {}, "retention": {} }),
        serde_json::json!({
            "qr": { "staff_confirmation_required": "no", "enabled": 1 },
            "retention": { "event_log_days": "90" },
        }),
        serde_json::json!({ "qr": [true], "retention": [90] }),
        serde_json::json!({ "qr": null, "retention": { "event_log_days": 4_000 } }),
        serde_json::json!({ "qr": "on", "retention": { "event_log_days": 90.0 } }),
        // An array is not an object, whatever it holds: serde would read one positionally.
        serde_json::json!({ "qr": ["TABLE_ORDER_JOIN", true] }),
        serde_json::json!({ "qr": ["TABLE_ORDER_JOIN"] }),
    ] {
        let kept = session_from_config(&base, &document);
        assert!(!kept.qr_staff_confirmation_required, "{document}");
        assert_eq!(kept.qr_enabled_published, None, "{document}");
        assert_eq!(kept.qr, base.qr, "{document}");
        assert_eq!(kept.event_log_days, 45, "{document}");
    }

    let beside = session_from_config(
        &base,
        &serde_json::json!({ "qr": {
            "table_order": 7,
            "staff_confirmation_required": true,
            "enabled": false,
        } }),
    );
    assert!(beside.qr_staff_confirmation_required);
    assert_eq!(beside.qr_enabled_published, Some(false));
    assert_eq!(beside.qr, base.qr, "the setting keeps what it had");
}

/// The `locale` node, read through the country's view of it in `pos-proto` (`PublishedLocale`),
/// leaves the session's value where a field is absent or malformed, as the edge's own struct did:
/// whole, and then field by field, with the four fields the node states outright still applied
/// as stated.
#[test]
fn a_typed_locale_node_leaves_the_sessions_value_where_its_field_is_absent_or_malformed() {
    // A node that does not parse as the country's view, whether it lacks a required field,
    // carries only settings, or holds a value of the wrong kind, leaves every field the session
    // has.
    let store = session_from_config(
        &EdgeSession::bootstrap(),
        &serde_json::json!({ "locale": {
            "currency_code": "INR",
            "currency_exponent": 2,
            "timezone": "Asia/Kolkata",
            "cutoff_hour": 6,
            "prices_include_tax": true,
            "cash_rounding_increment": 100,
            "cash_denominations": [1_000, 2_000],
            "cash_count_denominations": [100, 200, 500],
            "default_retention_days": 180,
            "number_format": {
                "decimal_separator": ",",
                "group_separator": " ",
                "digits_per_group": 2,
            },
            "country_language": "hi",
        }}),
    );
    let country = |session: &EdgeSession| {
        (
            session.currency,
            session.currency_exponent,
            session.timezone.iana_name().map(str::to_owned),
            session.cutoff,
            session.prices_include_tax,
            session.cash_rounding_increment,
            session.cash_denominations.clone(),
            session.cash_count_denominations.clone(),
            session.retention_days,
            session.number_format.clone(),
            session.country_language.clone(),
        )
    };
    for document in [
        serde_json::json!({ "locale": { "tax_rounding": "TAX_ROUNDING_DOWN" } }),
        serde_json::json!({ "locale": { "currency_code": "VND", "timezone": "Asia/Ho_Chi_Minh" } }),
        serde_json::json!({ "locale": {
            "currency_code": "VND",
            "timezone": "Asia/Ho_Chi_Minh",
            "cutoff_hour": "4",
        }}),
        serde_json::json!({ "locale": {
            "currency_code": "VND",
            "timezone": "Asia/Ho_Chi_Minh",
            "cutoff_hour": 4,
            "cash_rounding_increment": "1000",
        }}),
        serde_json::json!({ "locale": null }),
    ] {
        assert_eq!(
            country(&session_from_config(&store, &document)),
            country(&store),
            "{document}"
        );
    }

    // A node that parses applies field by field: a field it leaves out, or one that does not
    // narrow to the session's type, leaves the session's value...
    let partial = session_from_config(
        &store,
        &serde_json::json!({ "locale": {
            "currency_code": "dong",
            "timezone": "Mars/Olympus_Mons",
            "cutoff_hour": 24,
            "default_retention_days": 0,
            "number_format": {
                "decimal_separator": "",
                "group_separator": ".",
                "digits_per_group": 3,
            },
        }}),
    );
    assert_eq!(partial.currency, store.currency);
    assert_eq!(partial.currency_exponent, store.currency_exponent);
    assert_eq!(partial.timezone.iana_name(), store.timezone.iana_name());
    assert_eq!(partial.cutoff, store.cutoff);
    assert_eq!(partial.retention_days, store.retention_days);
    assert_eq!(partial.number_format, store.number_format);
    // ...and the four it states outright apply as stated, absent included, as before the type.
    assert!(!partial.prices_include_tax);
    assert_eq!(partial.cash_rounding_increment, None);
    assert!(partial.cash_denominations.is_empty());
    assert_eq!(partial.country_language, None);
}

#[test]
fn a_retention_node_sets_how_long_a_synced_event_is_kept() {
    // Ninety days until a store says otherwise (ADR-0145).
    let base = EdgeSession::bootstrap();
    assert_eq!(base.event_log_days, 90);

    let set = session_from_config(
        &base,
        &serde_json::json!({ "retention": { "event_log_days": 45 } }),
    );
    assert_eq!(set.event_log_days, 45);

    // Outside 30..=3650, or not a number: refused, and the value the store had stays.
    for refused in [
        serde_json::json!(10),
        serde_json::json!(4_000),
        serde_json::json!(-1),
        serde_json::json!("90"),
    ] {
        let kept = session_from_config(
            &set,
            &serde_json::json!({ "retention": { "event_log_days": refused } }),
        );
        assert_eq!(kept.event_log_days, 45, "{refused} must not apply");
    }
    let absent = session_from_config(&set, &serde_json::json!({ "other": true }));
    assert_eq!(absent.event_log_days, 45);
}

#[test]
fn a_locale_document_rebuilds_currency_timezone_and_cutoff() {
    use pos_core::business_date::CutoffHour;

    let document = serde_json::json!({ "locale": {
        "currency_code": "JPY",
        "timezone": "Asia/Tokyo",
        "cutoff_hour": 6,
    }});
    let rebuilt = session_from_config(&EdgeSession::bootstrap(), &document);
    assert_eq!(rebuilt.currency.as_str(), "JPY");
    assert_eq!(rebuilt.timezone.iana_name(), Some("Asia/Tokyo"));
    assert_eq!(rebuilt.cutoff, CutoffHour::new(6).expect("cutoff"));

    // A malformed timezone leaves the base clock unchanged, but the valid currency still applies —
    // the never-blank rule holds per field.
    let base = EdgeSession::bootstrap();
    let bad = session_from_config(
        &base,
        &serde_json::json!({ "locale": {
            "currency_code": "VND",
            "timezone": "Not/AZone",
            "cutoff_hour": 4,
        }}),
    );
    assert_eq!(
        bad.timezone.iana_name(),
        base.timezone.iana_name(),
        "a bad timezone leaves the running clock"
    );
    assert_eq!(
        bad.currency.as_str(),
        "VND",
        "the valid currency still applied"
    );
}

#[test]
fn a_locale_document_carries_how_the_country_writes_a_number() {
    // ADR-0136. Vietnam swaps both marks against the compiled default, so a store that received
    // the node and a store that received nothing are distinguishable — which they are not for
    // Japan or India, whose format *is* the default.
    let vietnam = session_from_config(
        &EdgeSession::bootstrap(),
        &serde_json::json!({ "locale": {
            "currency_code": "VND",
            "timezone": "Asia/Ho_Chi_Minh",
            "cutoff_hour": 4,
            "number_format": {
                "decimal_separator": ",",
                "group_separator": ".",
                "digits_per_group": 3,
            },
        }}),
    );
    assert_eq!(vietnam.number_format.decimal_separator, ',');
    assert_eq!(vietnam.number_format.group_separator, '.');
    assert_eq!(vietnam.number_format.digits_per_group, 3);

    // A cloud that predates the field leaves the store writing numbers the way it already did,
    // rather than blank — the same contract every other optional value on this node keeps.
    let unchanged = session_from_config(
        &vietnam,
        &serde_json::json!({ "locale": {
            "currency_code": "VND",
            "timezone": "Asia/Ho_Chi_Minh",
            "cutoff_hour": 4,
        }}),
    );
    assert_eq!(
        unchanged.number_format.group_separator, '.',
        "an absent format is silence, not an instruction to forget one"
    );
}

/// Every field a published `locale` node carries lands somewhere on the session.
///
/// The edge half of the pair. `pos-cloud` has a test asserting its node parses as
/// `pos_proto::locale::PublishedLocale`, the type this branch reads, states every field the type
/// reads, and sends nothing else but the cloud's own; this asserts that each of those fields
/// actually *does* something here. Each side is checked against real behaviour instead of
/// against nothing: a key the cloud stopped sending fails there, and a field this branch stopped
/// applying fails here. What neither can catch is a field added to the type that this branch
/// never applies and this test never names — which is what the per-field tests above are for.
///
/// Every value below differs from `EdgeSession::bootstrap`, deliberately: a field that silently
/// stopped applying would still match a bootstrap this test had copied.
#[test]
fn every_field_a_locale_node_carries_reaches_the_session() {
    let bootstrap = EdgeSession::bootstrap();
    let store = session_from_config(
        &bootstrap,
        &serde_json::json!({ "locale": {
            "currency_code": "INR",
            "currency_exponent": 2,
            "timezone": "Asia/Kolkata",
            "cutoff_hour": 6,
            "prices_include_tax": true,
            "cash_rounding_increment": 100,
            "cash_denominations": [1_000, 2_000],
            "cash_count_denominations": [100, 200, 500],
            "default_retention_days": 180,
            "number_format": {
                "decimal_separator": ",",
                "group_separator": " ",
                "digits_per_group": 2,
            },
            "country_language": "hi",
        }}),
    );

    assert_ne!(store.currency, bootstrap.currency, "currency_code");
    assert_ne!(
        store.currency_exponent, bootstrap.currency_exponent,
        "currency_exponent"
    );
    assert_ne!(
        store.timezone.iana_name(),
        bootstrap.timezone.iana_name(),
        "timezone"
    );
    assert_ne!(store.cutoff, bootstrap.cutoff, "cutoff_hour");
    assert_ne!(
        store.prices_include_tax, bootstrap.prices_include_tax,
        "prices_include_tax"
    );
    assert_ne!(
        store.cash_rounding_increment, bootstrap.cash_rounding_increment,
        "cash_rounding_increment"
    );
    assert_ne!(
        store.cash_denominations, bootstrap.cash_denominations,
        "cash_denominations"
    );
    assert!(!store.cash_count_denominations.is_empty());
    assert_ne!(
        store.retention_days, bootstrap.retention_days,
        "default_retention_days"
    );
    assert_ne!(
        store.number_format, bootstrap.number_format,
        "number_format"
    );
    assert_ne!(
        store.country_language, bootstrap.country_language,
        "country_language"
    );
}

#[test]
fn a_malformed_number_format_costs_the_format_and_not_the_whole_node() {
    // The reason `PublishedNumberFormat` takes `String` separators and narrows them afterwards,
    // exactly as `currency_code` is a `String` here and a `CurrencyCode` after.
    //
    // A `char` field would fail to deserialize, and serde fails the *whole* struct: a store
    // would lose its currency, its timezone and its cutoff because somebody published a
    // two-character group separator. Keeping the parse permissive means a bad format costs the
    // format alone.
    let store = session_from_config(
        &EdgeSession::bootstrap(),
        &serde_json::json!({ "locale": {
            "currency_code": "VND",
            "timezone": "Asia/Ho_Chi_Minh",
            "cutoff_hour": 4,
            "number_format": {
                "decimal_separator": "",
                "group_separator": "\u{a0}\u{a0}",
                "digits_per_group": 0,
            },
        }}),
    );
    assert_eq!(
        store.currency.as_str(),
        "VND",
        "the rest of the node still applied"
    );
    assert_eq!(
        store.timezone.iana_name(),
        Some("Asia/Ho_Chi_Minh"),
        "including the timezone, which is the one a bad format must not be able to take down"
    );
    assert_eq!(
        store.number_format.group_separator,
        pos_proto::locale::NumberFormat::default().group_separator,
        "and the format itself is the one the store already had"
    );
}

#[test]
fn a_locale_document_carries_the_country_s_till_money() {
    // ADR-0105: cash rounding and the notes a guest carries are country facts, published rather
    // than compiled in. `bill_input` passed a literal `None` for rounding until this arrived.
    let india = session_from_config(
        &EdgeSession::bootstrap(),
        &serde_json::json!({ "locale": {
            "currency_code": "INR",
            "timezone": "Asia/Kolkata",
            "cutoff_hour": 4,
            "prices_include_tax": true,
            "currency_exponent": 2,
            "cash_rounding_increment": 100,
            "cash_denominations": [1_000, 2_000, 5_000, 10_000],
        }}),
    );
    assert_eq!(india.cash_rounding_increment, Some(100), "₹1 in paise");
    assert_eq!(
        india.currency_exponent, 2,
        "a hundred paise to the rupee (ADR-0134) — and not the same fact as the rounding above: \
         the invoice rounds to the whole rupee, a price is still quoted in paise"
    );
    assert_eq!(india.cash_denominations, vec![1_000, 2_000, 5_000, 10_000]);
    assert!(india.prices_include_tax, "MRP is inclusive");

    // Japan publishes no increment at all, and that has to *clear* a previously rounding store
    // rather than leave it — otherwise a box could never stop rounding without a release.
    let japan = session_from_config(
        &india,
        &serde_json::json!({ "locale": {
            "currency_code": "JPY",
            "timezone": "Asia/Tokyo",
            "cutoff_hour": 6,
            "prices_include_tax": true,
            "currency_exponent": 0,
            "cash_denominations": [1_000, 5_000, 10_000],
        }}),
    );
    assert_eq!(
        japan.cash_rounding_increment, None,
        "the 1-yen coin circulates, so there is nothing to round to"
    );
    assert_eq!(japan.cash_denominations, vec![1_000, 5_000, 10_000]);
    assert_eq!(
        japan.currency_exponent, 0,
        "the sen was demonetised in 1953, so a yen has no subunit to print — and this had to \
         come *down* from India's 2, which is what makes it an applied value rather than a \
         default that happens to match"
    );
}

#[test]
fn a_locale_node_published_before_the_till_money_existed_still_applies() {
    // The additive-in-both-directions property: a node written by an older cloud carries none of
    // the three keys, and a newer edge reading it gets the behaviour that node meant — exclusive
    // prices, no rounding, no quick-cash keys.
    let rebuilt = session_from_config(
        &EdgeSession::bootstrap(),
        &serde_json::json!({ "locale": {
            "currency_code": "VND",
            "timezone": "Asia/Ho_Chi_Minh",
            "cutoff_hour": 4,
        }}),
    );
    assert_eq!(rebuilt.currency.as_str(), "VND");
    assert!(!rebuilt.prices_include_tax);
    assert_eq!(rebuilt.cash_rounding_increment, None);
    assert!(rebuilt.cash_denominations.is_empty());
    assert_eq!(
        rebuilt.currency_exponent, 0,
        "a node that does not state an exponent leaves the session's, which here is the \
         bootstrap's đồng — absent must never be read as a published zero (ADR-0134)"
    );
}

#[test]
fn a_rounding_increment_of_zero_is_dropped_rather_than_obeyed() {
    // `round_to_increment` needs a non-zero step, and a negative one is a typo nobody means. The
    // cloud refuses both at the publish; this is the second line, because a store may be reading
    // a node an older or hand-edited publish wrote.
    for bad in [0, -500] {
        let rebuilt = session_from_config(
            &EdgeSession::bootstrap(),
            &serde_json::json!({ "locale": {
                "currency_code": "VND",
                "timezone": "Asia/Ho_Chi_Minh",
                "cutoff_hour": 4,
                "cash_rounding_increment": bad,
            }}),
        );
        assert_eq!(
            rebuilt.cash_rounding_increment, None,
            "{bad} is not an increment"
        );
    }
}

/// A `menu` node whose entry carries per-locale names, plus a `locale` node naming the store's
/// display language.
fn document_with_translated_menu(
    channel: SalesChannel,
    language: Option<&str>,
) -> serde_json::Value {
    use std::collections::BTreeMap;
    let entry = MenuEntry::new(
        item(),
        DisplayName::new("Margherita"),
        Money::new(CurrencyCode::VND, 99_000),
        TaxClassId::new(Ulid::from_u128(1)),
    )
    .with_name_translations(BTreeMap::from([(
        "vi".to_owned(),
        DisplayName::new("Bánh Margherita"),
    )]));
    let book = MenuBook::new().with(channel, MenuCatalog::new().with(entry));
    let mut document =
        serde_json::json!({ "menu": serde_json::to_value(&book).expect("serialize") });
    if let Some(language) = language {
        document["locale"] = serde_json::json!({ "display_language": language });
    }
    document
}

#[test]
fn the_store_language_localizes_the_menu_and_absent_keeps_the_default() {
    let base = EdgeSession::bootstrap();

    // With the store set to Vietnamese, the item's display name is resolved to its `vi` translation
    // at install, so the priced line and receipt read in the store's language.
    let vietnamese = session_from_config(
        &base,
        &document_with_translated_menu(base.sales_channel, Some("vi")),
    );
    assert_eq!(
        vietnamese
            .menu
            .get(item())
            .expect("priced")
            .display_name
            .as_str(),
        "Bánh Margherita",
    );

    // With no display language, the item keeps its default name (never-blank) — today's behaviour.
    let default = session_from_config(
        &base,
        &document_with_translated_menu(base.sales_channel, None),
    );
    assert_eq!(
        default
            .menu
            .get(item())
            .expect("priced")
            .display_name
            .as_str(),
        "Margherita",
    );

    // A language the item is not translated into also falls back to the default name.
    let untranslated = session_from_config(
        &base,
        &document_with_translated_menu(base.sales_channel, Some("ja")),
    );
    assert_eq!(
        untranslated
            .menu
            .get(item())
            .expect("priced")
            .display_name
            .as_str(),
        "Margherita",
    );
}

/// Every channel's price book is installed, each in the store's language, so an order on
/// another channel is priced and named as the store's own channel is (ADR-0066, ADR-0074).
#[test]
fn every_channel_s_book_is_installed_in_the_store_s_language() {
    let base = EdgeSession::bootstrap();
    let rebuilt = session_from_config(
        &base,
        &document_with_translated_menu(SalesChannel::Takeaway, Some("vi")),
    );

    // The book prices takeaway only, so the dining room's catalogue stays as empty as it was.
    assert!(rebuilt.menu.is_empty());
    let takeaway = rebuilt
        .menu_for(SalesChannel::Takeaway)
        .get(item())
        .expect("takeaway prices it");
    assert_eq!(takeaway.display_name.as_str(), "Bánh Margherita");
    assert_eq!(takeaway.unit_price, Money::new(CurrencyCode::VND, 99_000));
    assert_eq!(
        rebuilt
            .menu_entry(item())
            .map(|entry| entry.display_name.as_str()),
        Some("Bánh Margherita"),
        "named from whichever channel carries it"
    );
}

/// Setting a display language must not turn ADR-0127 off.
///
/// The localization above rebuilt the catalog from its items alone, so a store that published a
/// `locale` node got a `menu` node with **no modifier groups on it**. Every item the guest has to
/// be asked about — what size, which base, which sauce — arrived at the till attaching nothing,
/// and the till sold it without asking. The sibling test above could not see it: it asserts on
/// names, and the names were right.
///
/// Vietnamese is not an edge case here. It is the language the fleet trades in.
#[test]
fn the_store_language_does_not_cost_the_menu_its_modifier_groups() {
    let base = EdgeSession::bootstrap();
    let group_id = ModifierGroupId::new(Ulid::from_u128(700));
    let catalog = MenuCatalog::new()
        .with(
            MenuEntry::new(
                item(),
                DisplayName::new("Margherita"),
                Money::new(CurrencyCode::VND, 99_000),
                TaxClassId::new(Ulid::from_u128(1)),
            )
            .with_modifier_groups(vec![group_id]),
        )
        .with_modifier_group(MenuModifierGroup {
            display_name_translations: std::collections::BTreeMap::from([(
                "vi".to_owned(),
                DisplayName::new("Cỡ"),
            )]),
            ..MenuModifierGroup::new(
                group_id,
                DisplayName::new("Size"),
                (1, 1),
                vec![MenuItemId::new(Ulid::from_u128(801))],
            )
        });
    let book = MenuBook::new().with(base.sales_channel, catalog);
    let document = serde_json::json!({
        "menu": serde_json::to_value(&book).expect("serialize"),
        "locale": { "display_language": "vi" },
    });

    let session = session_from_config(&base, &document);
    assert_eq!(
        session.menu.modifier_groups().len(),
        1,
        "a store that set its display language still gets the groups the cloud published"
    );
    let attached = session.menu.groups_for(item());
    assert_eq!(
        attached.len(),
        1,
        "and the item still attaches its group, so the till still asks"
    );
    let size = attached.first().expect("the size group");
    assert_eq!(
        size.display_name.as_str(),
        "Cỡ",
        "the group's own name is resolved by the same pass as the item's"
    );
    assert!(size.required(), "and its rule survives the round trip");
}
