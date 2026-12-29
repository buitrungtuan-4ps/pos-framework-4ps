// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Countries and locales (`/admin/countries`, `/admin/locales`): the read-only master data a
//! console picks a store's country and locale from (ADR-0074).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use pos_cloud_api::console::require_permission;
use pos_country::{CountryRegistry, StarterContent, StarterName};
use pos_proto::determinism::ClockSource;
use pos_proto::wire_enum::WireEnum;

use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::http::settings::as_node_value;
use crate::settings::SettingValueSchema;

// --- Countries & locales (read-only master data, ADR-0074, Track M4) ------------------------------

/// One compiled country module as the console reads it: the code, human name, currency, preferred
/// language, number format, the default retention period, and the till facts its coinage and its
/// quoting habit fix. What the platform can serve — not a per-store setting, and not fiscalization.
///
/// The last three are what make a country **choosable** rather than merely listed
/// ([ADR-0105](../../../docs/adr/0105-a-country-pack-is-values.md)): a store-settings form reads them
/// to fill its own fields in, so provisioning a Japanese shop does not depend on somebody remembering
/// that Japanese prices are tax-inclusive.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
struct CountryView {
    code: String,
    display_name: String,
    currency_code: String,
    /// How many decimal places that currency has
    /// ([ADR-0134](../../../docs/adr/0134-a-currency-says-how-many-decimals-it-has.md)). Beside the
    /// code because the console's own money fields edit minor units and need the same fact the till
    /// does.
    currency_exponent: u8,
    default_language: String,
    decimal_separator: String,
    group_separator: String,
    digits_per_group: u8,
    default_retention_days: u16,
    prices_include_tax: bool,
    #[schema(required = true)]
    cash_rounding_increment: Option<i64>,
    cash_denominations: Vec<i64>,
    /// Every note and coin the till counts a drawer by, ascending, in minor units
    /// ([ADR-0186](../../../docs/adr/0186-a-drawer-is-counted-by-denomination.md)), which Store
    /// settings starts a store's own list from. Empty for a pack that counts by no list.
    cash_count_denominations: Vec<i64>,
    /// The settings a new store in the country starts with, in its units
    /// ([ADR-0183](../../../docs/adr/0183-a-country-pack-seeds-a-new-stores-settings.md)), which
    /// Store settings writes where no scope sets them when it publishes a locale naming the country.
    /// Empty for a pack that gives none.
    setting_defaults: Vec<CountrySettingDefault>,
    /// The optional receipt sections the country's law requires, as `RECEIPT_SECTION_*` tokens
    /// ([ADR-0207](../../../docs/adr/0207-a-receipt-is-a-structured-template-per-store-and-channel.md)
    /// decision 3): a receipt template written anywhere cannot turn one off. Empty for a country
    /// that requires none.
    receipt_required_sections: Vec<String>,
    /// What the country's paper calls the seller's tax registration ("MST", "登録番号"), from the
    /// pack ([ADR-0269](../../../docs/adr/0269-the-console-shows-a-countrys-content-from-its-pack.md)).
    /// Absent where the pack names none.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    tax_registration_label: Option<String>,
    /// The IANA timezone of the country's one civil time, from the pack (ADR-0269). Absent for a
    /// pack that names none, where the operator chooses.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    timezone: Option<String>,
    /// Whether the pack allocates e-invoice symbols to a store's issuing points (ADR-0240): the
    /// console shows a store's symbol only where this is true (ADR-0269 decision 3).
    einvoice_symbols: bool,
    /// What a new store in the country may start its authoring from
    /// ([ADR-0375](../../../docs/adr/0375-a-new-stores-starter-content-comes-from-its-country-pack.md)).
    /// Its lists are empty for a pack that states none.
    starter: CountryStarter,
}

/// A country's starter content, which the new-store wizard offers and HQ reviews.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
struct CountryStarter {
    tax_classes: Vec<CountryStarterTaxClass>,
    reason_codes: Vec<CountryStarterReasonCode>,
    /// Kitchen stations, the first being the default one.
    stations: Vec<CountryStarterName>,
    /// Whether the country's law also grants a rate for a time, which the starter leaves out and
    /// HQ adds where it applies.
    has_dated_rate: bool,
}

/// A tax class at its standing rate, the same on every sales channel.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
struct CountryStarterTaxClass {
    name: CountryStarterName,
    rate_bps: u32,
}

/// A reason code and the acts it may be given for, as `REASON_ACTION_*` tokens.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
struct CountryStarterReasonCode {
    code: String,
    name: CountryStarterName,
    applies_to: Vec<String>,
}

/// A name in English and in the other languages its pack writes, by language tag.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
struct CountryStarterName {
    en: String,
    translations: BTreeMap<String, String>,
}

impl From<StarterName> for CountryStarterName {
    fn from(name: StarterName) -> Self {
        Self {
            en: name.en.to_owned(),
            translations: name
                .translations
                .iter()
                .map(|(language, text)| ((*language).to_owned(), (*text).to_owned()))
                .collect(),
        }
    }
}

impl From<StarterContent> for CountryStarter {
    fn from(starter: StarterContent) -> Self {
        Self {
            tax_classes: starter
                .tax_classes
                .into_iter()
                .map(|class| CountryStarterTaxClass {
                    name: class.name.into(),
                    rate_bps: class.rate.basis_points(),
                })
                .collect(),
            reason_codes: starter
                .reason_codes
                .into_iter()
                .map(|reason| CountryStarterReasonCode {
                    code: reason.code.to_owned(),
                    name: reason.name.into(),
                    applies_to: reason
                        .applies_to
                        .iter()
                        .map(|action| action.as_wire().to_owned())
                        .collect(),
                })
                .collect(),
            stations: starter.stations.into_iter().map(Into::into).collect(),
            has_dated_rate: starter.has_dated_rate,
        }
    }
}

/// One setting a country pack seeds: the register's key and the value, as the setting's node
/// carries it.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
struct CountrySettingDefault {
    setting_key: String,
    #[schema(value_type = SettingValueSchema)]
    value: serde_json::Value,
}

/// The state the country/locale reads share: the views computed once at start-up from the compiled
/// registry, plus the admin/clock the permission check needs.
#[derive(Clone)]
struct CountryState<A, C> {
    countries: Arc<Vec<CountryView>>,
    locales: Arc<Vec<String>>,
    admin: A,
    clock: C,
}

/// Builds the countries/locales sub-router ([ADR-0074](../../../docs/adr/0074-localization-and-tax.md), M4).
///
/// `GET /admin/countries` lists the compiled country modules; `GET /admin/locales` lists the content
/// locales the platform can serve (each module's preferred language plus the enforced `en` fallback,
/// which feeds the translation grid's column set). Both are read-only master data behind
/// [`ConsolePermission::Read`], computed once from the registry at start-up.
pub fn country_router<A, C>(registry: &CountryRegistry, admin: A, clock: C) -> Router
where
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let mut countries = Vec::new();
    // `en` is always present as the fallback (docs/pos-spec.md §9); a module's preferred language adds
    // to the catalogue.
    let mut locales: BTreeSet<String> = BTreeSet::new();
    locales.insert("en".to_owned());
    for module in registry.modules() {
        let pack = module.locale_pack();
        locales.insert(pack.default_language.as_str().to_owned());
        countries.push(CountryView {
            code: module.country_code().as_str().to_owned(),
            display_name: module.display_name().to_owned(),
            currency_code: pack.currency_code.as_str().to_owned(),
            currency_exponent: pack.currency_exponent,
            default_language: pack.default_language.as_str().to_owned(),
            decimal_separator: pack.number_format.decimal_separator.to_string(),
            group_separator: pack.number_format.group_separator.to_string(),
            digits_per_group: pack.number_format.digits_per_group,
            default_retention_days: pack.default_retention_days,
            prices_include_tax: pack.prices_include_tax,
            cash_rounding_increment: pack.cash_rounding_increment,
            cash_denominations: pack.cash_denominations.clone(),
            cash_count_denominations: pack.cash_count_denominations.clone(),
            setting_defaults: module
                .setting_defaults()
                .into_iter()
                .map(|seeded| CountrySettingDefault {
                    setting_key: seeded.setting_key.to_owned(),
                    value: as_node_value(seeded.value),
                })
                .collect(),
            receipt_required_sections: module
                .receipt_required_sections()
                .into_iter()
                .map(|section| section.as_wire().to_owned())
                .collect(),
            tax_registration_label: module.tax_registration_label().map(str::to_owned),
            timezone: module.civil_timezone().map(str::to_owned),
            einvoice_symbols: module.allocate_invoice_symbol(2026, 1).is_some(),
            starter: module.starter().into(),
        });
    }
    Router::new()
        .route("/admin/countries", get(admin_list_countries::<A, C>))
        .route("/admin/locales", get(admin_list_locales::<A, C>))
        .with_state(CountryState {
            countries: Arc::new(countries),
            locales: Arc::new(locales.into_iter().collect()),
            admin,
            clock,
        })
}

#[utoipa::path(
    get,
    path = "/admin/countries",
    extensions(("x-permission" = json!("console.data.read"))),
    security(("session_cookie" = [])),
    responses(
        (status = 200, body = [CountryView], description = "Every country module this build carries, as an array: \
                                      `code`, `display_name`, `currency_code` and \
                                      `currency_exponent`, `default_language`, the number format \
                                      (`decimal_separator`, `group_separator`, \
                                      `digits_per_group`), `default_retention_days`, and the till \
                                      facts a store's settings start from: `prices_include_tax`, \
                                      `cash_rounding_increment` and `cash_denominations`, in the \
                                      currency's minor units (ADR-0105), \
                                      `cash_count_denominations`, the notes and coins a drawer is \
                                      counted by (ADR-0186), `setting_defaults`, \
                                      the settings a new store in the country starts with \
                                      (ADR-0183), and `starter`, the tax classes, reason codes \
                                      and stations it may start from (ADR-0375). Fixed when the server \
                                      starts; the same for every tenant"),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.data.read", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "countries",
)]
/// A super-admin lists the compiled country modules.
async fn admin_list_countries<A, C>(
    State(state): State<CountryState<A, C>>,
    headers: HeaderMap,
) -> Response
where
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    if let Err(denied) = require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::Read,
    )
    .await
    {
        return denied;
    }
    (StatusCode::OK, Json(state.countries.as_ref().clone())).into_response()
}

#[utoipa::path(
    get,
    path = "/admin/locales",
    extensions(("x-permission" = json!("console.data.read"))),
    security(("session_cookie" = [])),
    responses(
        (status = 200, body = [String], description = "The content locales the platform can serve, as an array of \
                                      language tags: each country module's language, and `en`, the \
                                      fallback every catalogue has. The translation grid's columns"),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.data.read", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "countries",
)]
/// A super-admin lists the content locales the platform can serve.
async fn admin_list_locales<A, C>(
    State(state): State<CountryState<A, C>>,
    headers: HeaderMap,
) -> Response
where
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    if let Err(denied) = require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::Read,
    )
    .await
    {
        return denied;
    }
    (StatusCode::OK, Json(state.locales.as_ref().clone())).into_response()
}
