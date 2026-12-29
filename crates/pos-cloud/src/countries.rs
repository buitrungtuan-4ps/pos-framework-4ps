// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The country modules this cloud binary was built with (ADR-0027, Track M4).
//!
//! A country is a Cargo feature, not a runtime plug-in ([ADR-0027](../../../docs/adr/0027-country-modules.md)):
//! the registry is built from the enabled `country-*` features by the
//! [`country_registry!`](pos_country::country_registry) macro, so the list of countries and the
//! manifest cannot drift. Unlike a single-cell edge, the cloud serves a fleet across countries, so it
//! enables the reference module by default and a fork adds one line here and in `[features]`.
//!
//! The console reads this at start-up to surface countries, currencies and the locale catalogue as
//! **read-only master data** (ADR-0074) — the currency picker and the translation grid's column set.
//! Fiscalization and per-store defaults are not decided here; this is only "what the platform can
//! serve".

use pos_country::CountryRegistry;

/// The registry of country modules compiled into this binary.
///
/// Each arm is guarded by the feature that pulls its crate in. A build with no `country-*` feature
/// yields an empty registry, which is valid: the console simply has no countries to offer until one is
/// enabled.
#[must_use]
pub fn registry() -> CountryRegistry {
    pos_country::country_registry! {
        #[cfg(feature = "country-zz")] pos_country_zz::Zz,
        #[cfg(feature = "country-vn")] pos_country_vn::Vietnam,
        #[cfg(feature = "country-jp")] pos_country_jp::Japan,
        #[cfg(feature = "country-in")] pos_country_in::India,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use pos_country::StarterName;
    use pos_proto::SalesChannel;
    use pos_proto::reason_codes::ReasonAction;

    use super::registry;

    /// The channels the console writes a class's rate on.
    const CHANNELS: [SalesChannel; 5] = [
        SalesChannel::DineIn,
        SalesChannel::Takeaway,
        SalesChannel::Delivery,
        SalesChannel::Qr,
        SalesChannel::Api,
    ];

    fn named(country: &str, name: &StarterName) {
        let mut languages = BTreeSet::from(["en"]);
        assert!(
            !name.en.trim().is_empty(),
            "{country}: a name has no English"
        );
        for (language, text) in name.translations {
            assert!(languages.insert(language), "{country}: {language} twice");
            assert!(
                !text.trim().is_empty(),
                "{country}: {} in {language}",
                name.en
            );
        }
    }

    #[test]
    fn every_starter_takes_its_rates_from_its_pack_and_names_acts_that_exist() {
        // ADR-0375 decision 3: a starter class is one the pack's own rate table charges, at that
        // rate on every channel, so the console never offers a rate the pack does not state.
        for module in registry().modules() {
            let country = module.display_name();
            let table = module.locale_pack().tax_rate_table;
            let starter = module.starter();
            for class in &starter.tax_classes {
                named(country, &class.name);
                assert!(
                    table.rows().iter().any(|row| CHANNELS
                        .iter()
                        .all(|channel| table.rate_for(row.tax_class_id, *channel)
                            == Some(class.rate))),
                    "{country}: {} is at {}, which no class of the pack is charged on every channel",
                    class.name.en,
                    class.rate
                );
            }
            let mut codes = BTreeSet::new();
            for reason in &starter.reason_codes {
                named(country, &reason.name);
                assert!(
                    codes.insert(reason.code),
                    "{country}: {} twice",
                    reason.code
                );
                assert!(!reason.applies_to.is_empty(), "{country}: {}", reason.code);
                assert!(
                    !reason.applies_to.contains(&ReasonAction::Unspecified),
                    "{country}: {} names no act",
                    reason.code
                );
            }
            starter
                .stations
                .iter()
                .for_each(|name| named(country, name));
        }
    }
}
