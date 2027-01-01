// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The country modules this binary was built with.
//!
//! A country is a Cargo feature, not a runtime plug-in
//! ([ADR-0027](../../../docs/adr/0027-country-modules.md)). Every supported one is enabled by default, and
//! the country published for the store chooses the one that acts
//! ([ADR-0390](../../../docs/adr/0390-a-store-server-carries-every-country-and-its-store-says-which-acts.md)).
//! The registry is built from the enabled
//! features by the [`country_registry!`](pos_country::country_registry) macro, so the list of
//! countries and the manifest cannot drift: adding `country-vn` to the `[features]` table and an arm
//! here is the whole edit.
//!
//! `pos_edge` interrogates this at start-up to log which countries it can serve — the first question
//! when invoices are not issuing ([`docs/architecture.md`](../../../docs/architecture.md) §8) — and to
//! refuse to start if two modules claim one country.

use pos_country::{CountryModule, CountryRegistry, SettingDefaultValue};
use pos_edge_app::app::country::{CountryLaw, StoreCountry};
use pos_proto::locale::{CountryCode, TaxRoundingScope};
use pos_proto::receipt::ReceiptSection;

/// The registry of country modules compiled into this binary.
///
/// Each arm is guarded by the feature that pulls its crate in. A fork's build with no `country-*`
/// feature yields an empty registry, which is valid: no store then has a country's rules, and says so.
#[must_use]
pub fn registry() -> CountryRegistry {
    pos_country::country_registry! {
        #[cfg(feature = "country-zz")] pos_country_zz::Zz,
        #[cfg(feature = "country-vn")] pos_country_vn::Vietnam,
        #[cfg(feature = "country-jp")] pos_country_jp::Japan,
        #[cfg(feature = "country-in")] pos_country_in::India,
    }
}

/// The country a store's `locale` node names, with what its module states, read afresh with each
/// configuration (ADR-0390 decision 2). A country this build does not carry has no law, and says so.
#[must_use]
pub fn store_country(code: CountryCode) -> StoreCountry {
    let registry = registry();
    let module = registry.get(code);
    if module.is_none() {
        tracing::warn!(country = %code, "this store server carries no rules for the store's country, so none are applied; install a release that does");
    }
    StoreCountry {
        code,
        law: module.map(law_of),
    }
}

fn law_of(module: &dyn CountryModule) -> CountryLaw {
    let forbids = |key: &str, value: SettingDefaultValue| {
        module
            .forbidden_settings()
            .iter()
            .any(|forbidden| forbidden.setting_key == key && forbidden.value == value)
    };
    CountryLaw {
        manual_weight_forbidden: forbids("weighing.manual_entry", SettingDefaultValue::Bool(true)),
        invoice_issue_limit: module.einvoice_issue_limit(),
        modifier_rows: module
            .receipt_required_sections()
            .contains(&ReceiptSection::Modifiers)
            .then(|| {
                forbids(
                    "receipt.modifier_rows",
                    SettingDefaultValue::Choice("RECEIPT_MODIFIER_ROWS_OPTIONAL"),
                )
            }),
    }
}

/// How tax rounds in `country` (ADR-0226): once per class where no module of this build says otherwise.
#[must_use]
pub fn tax_rounding_scope(country: CountryCode) -> TaxRoundingScope {
    registry().get(country).map_or(
        TaxRoundingScope::PerClass,
        CountryModule::tax_rounding_scope,
    )
}

/// Whether a buyer's tax code is well formed in `country`: format only, and anything passes where this
/// build has no module to judge it by.
#[must_use]
pub fn is_valid_tax_code(country: Option<StoreCountry>, tax_code: &str) -> bool {
    let registry = registry();
    country
        .and_then(|country| registry.get(country.code))
        .is_none_or(|module| module.is_valid_tax_code(tax_code))
}

/// What a heartbeat says of the store's country (ADR-0390 decision 3), so that HQ is told of a store whose
/// release lacks its rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CountryReport {
    /// The published country, or `None` where the store holds none.
    pub published: Option<CountryCode>,
    /// The countries this release has rules for.
    pub carried: Vec<CountryCode>,
}

impl CountryReport {
    /// The report of a store whose published country is `country`.
    #[must_use]
    pub fn of(country: Option<StoreCountry>) -> Self {
        Self {
            published: country.map(|country| country.code),
            carried: registry().country_codes(),
        }
    }

    /// The heartbeat body's `country` field: `{published, carried}`, `published` `null` where the store
    /// holds none.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        let carried: Vec<&str> = self.carried.iter().map(CountryCode::as_str).collect();
        serde_json::json!({
            "published": self.published.as_ref().map(CountryCode::as_str),
            "carried": carried,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{CountryCode, CountryReport};
    use crate::heartbeat_client::{HeartbeatReport, insert_delivery_fields};

    /// The body says the published country and those carried, `null` for none, and nothing when the source
    /// did not look (ADR-0390).
    #[test]
    fn the_heartbeat_body_carries_the_country_or_nothing() {
        let code = |text| CountryCode::parse(text).expect("a country");
        let mut report = HeartbeatReport::default();
        let mut fields = serde_json::Map::new();
        insert_delivery_fields(&mut fields, &report);
        assert!(!fields.contains_key("country"));
        report.country = Some(CountryReport {
            published: Some(code("TH")),
            carried: vec![code("JP"), code("VN")],
        });
        insert_delivery_fields(&mut fields, &report);
        assert_eq!(
            fields["country"],
            serde_json::json!({ "published": "TH", "carried": ["JP", "VN"] })
        );
        report.country = Some(CountryReport {
            published: None,
            carried: vec![],
        });
        insert_delivery_fields(&mut fields, &report);
        assert!(fields["country"]["published"].is_null());
    }
}
