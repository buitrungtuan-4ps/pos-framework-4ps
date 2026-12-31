// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a write of `receipt.templates` is checked against beyond the register: the tenant's
//! translation grid and the sections each compiled-in country requires
//! ([ADR-0207](../../../../docs/adr/0207-a-receipt-is-a-structured-template-per-store-and-channel.md)
//! decision 3, [`pos_cloud_config::receipt_template`]), as `receipt.modifier_rows` edits those
//! sections at the stores a write reaches
//! ([ADR-0298](../../../../docs/adr/0298-the-receipts-modifier-rows-and-the-e-invoices-combo-rows-are-settings-until-legal-answers.md)
//! decision 1). A `receipt.document_templates` write is held to the same grid, and a
//! `receipt.print_bindings` binding that names a template must name one every place the write
//! reaches holds for its kind
//! ([ADR-0297](../../../../docs/adr/0297-a-print-is-bound-to-its-trigger-template-printer-and-copies.md)
//! decision 2).

use std::sync::Arc;

use axum::response::Response;
use pos_cloud_api::response::{api_error_with_details, service_unavailable};
use pos_cloud_catalog::translations::TranslationStore;
use pos_cloud_config::receipt_template::{
    DOCUMENT_TEMPLATES_KEY, MODIFIER_ROWS_KEY, RequiredSections, TEMPLATES_KEY,
    document_templates_refusal, refusal, required_where, resolved_modifier_rows,
};
use pos_cloud_config::route::TenantLayout;
use pos_cloud_config::settings::{SettingValue, StorePlacement};
use pos_country::{CountryRegistry, SettingDefaultValue};
use pos_proto::ids::TenantId;
use pos_proto::locale::CountryCode;
use pos_proto::receipt::{ReceiptModifierRows, check_document_templates, check_print_bindings};
use pos_proto::settings::SettingScope;
use pos_proto::{ErrorStatus, WireEnum};

use crate::http::grid_keys::{FallbackKeys, GridKeys, StoreGrid};
use crate::http::setting_refusal::setting_refusal_response;

/// No grid: the package catch-up's state, which never writes a value. Failing closed, it answers
/// that the grid is unavailable.
struct NoGrid;

impl GridKeys for NoGrid {
    fn fallback_keys(&self, _tenant: TenantId) -> FallbackKeys<'_> {
        Box::pin(async { Err("the package catch-up reads no translation grid".to_owned()) })
    }
}

/// The grid and the countries' required sections a `receipt.templates` write is checked against.
#[derive(Clone)]
pub(super) struct ReceiptChecks {
    grid: Arc<dyn GridKeys>,
    required: Arc<Vec<RequiredSections>>,
    /// Whether a compiled-in country forbids `RECEIPT_MODIFIER_ROWS_OPTIONAL`, which then never
    /// applies (ADR-0298 decision 4).
    optional_forbidden: bool,
}

impl ReceiptChecks {
    /// Checks against `translations` and every module of `countries`.
    pub(super) fn new<Tr>(countries: &CountryRegistry, translations: Tr) -> Self
    where
        Tr: TranslationStore + Send + Sync + 'static,
    {
        Self {
            grid: Arc::new(StoreGrid(translations)),
            required: Arc::new(required_sections(countries)),
            optional_forbidden: optional_forbidden(countries),
        }
    }

    /// Checks that refuse every receipt template with a `503`, for a state that writes none.
    pub(super) fn without_grid(countries: &CountryRegistry) -> Self {
        Self {
            grid: Arc::new(NoGrid),
            required: Arc::new(required_sections(countries)),
            optional_forbidden: optional_forbidden(countries),
        }
    }

    /// The sections a write at `scope` reaches must keep, given the tenant's `held` values: the
    /// countries' sections, without the modifiers only where every store the write reaches and the
    /// written scope itself resolve `receipt.modifier_rows` to `OPTIONAL`.
    pub(super) fn required_for(
        &self,
        held: &[SettingValue],
        (tenant, layout): (TenantId, &TenantLayout),
        (scope, scope_id): (SettingScope, &str),
    ) -> Vec<RequiredSections> {
        required_where(
            &self.required,
            places_reached(tenant, layout, scope, scope_id)
                .iter()
                .map(|place| {
                    let resolved = crate::settings::resolve_for_store(held, place);
                    resolved_modifier_rows(&resolved, self.optional_forbidden)
                }),
        )
    }

    /// The `400` or `503` a write of `value` to `setting_key` answers, or `Ok` to write it. Only
    /// `receipt.templates` is checked here, after the register has taken its shape, against the
    /// grid and the sections [`Self::required_for`] gives, and `receipt.document_templates` against
    /// the grid (ADR-0297 decision 2).
    pub(super) async fn check(
        &self,
        tenant: TenantId,
        setting_key: &str,
        value: &serde_json::Value,
        required: &[RequiredSections],
    ) -> Result<(), Response> {
        if setting_key != TEMPLATES_KEY && setting_key != DOCUMENT_TEMPLATES_KEY {
            return Ok(());
        }
        let keys = self.grid.fallback_keys(tenant).await.map_err(|error| {
            tracing::warn!(%error, "a receipt template write could not read the translation grid");
            service_unavailable("translation store")
        })?;
        let refused = if setting_key == DOCUMENT_TEMPLATES_KEY {
            document_templates_refusal(value, |key| keys.contains(key))
        } else {
            refusal(value, |key| keys.contains(key), required)
        };
        match refused {
            Some(refused) => Err(setting_refusal_response(&refused)),
            None => Ok(()),
        }
    }
}

/// The places a write at `scope` reaches: every store it reaches, and the written scope itself as a
/// store with nothing narrower would see it.
fn places_reached(
    tenant: TenantId,
    layout: &TenantLayout,
    scope: SettingScope,
    scope_id: &str,
) -> Vec<StorePlacement> {
    let mut places: Vec<StorePlacement> = layout
        .reached_by(scope, scope_id)
        .into_iter()
        .filter_map(|store_id| layout.placement(store_id))
        .collect();
    places.extend(scope_placement(tenant, scope, scope_id));
    places
}

/// The `400` a `receipt.print_bindings` write of `value` at `scope` answers when a binding names a
/// template that a place the write reaches does not hold for the binding's kind, given the
/// tenant's `held` values (`PRINT_TEMPLATE_UNKNOWN`), or `None`. A template removed later is not
/// refused here: the edge then prints that binding's kind as before.
pub(super) fn unknown_template(
    held: &[SettingValue],
    (tenant, layout): (TenantId, &TenantLayout),
    (setting_key, scope, scope_id): (&str, SettingScope, &str),
    value: &serde_json::Value,
) -> Option<Response> {
    if setting_key != BINDINGS_KEY {
        return None;
    }
    // The register has already taken the value; one it does not read names nothing here.
    let bindings = check_print_bindings(value).unwrap_or_default();
    let named: Vec<_> = bindings
        .iter()
        .filter_map(|binding| {
            Some((
                binding.template_id.as_deref()?,
                binding.document_kind.known(),
            ))
        })
        .collect();
    if named.is_empty() {
        return None;
    }
    for place in places_reached(tenant, layout, scope, scope_id) {
        let resolved = crate::settings::resolve_for_store(held, &place);
        let templates = resolved
            .iter()
            .find(|setting| format!("{}.{}", setting.node, setting.field) == DOCUMENT_TEMPLATES_KEY)
            .and_then(|setting| check_document_templates(&setting.value).ok())
            .unwrap_or_default();
        let missing = named.iter().any(|(template_id, kind)| {
            !templates.iter().any(|template| {
                template.template_id == *template_id && template.document_kind.known() == *kind
            })
        });
        if missing {
            return Some(api_error_with_details(
                ErrorStatus::InvalidArgument,
                "a binding names a template a store it reaches does not hold for its document",
                &[("value", "PRINT_TEMPLATE_UNKNOWN")],
            ));
        }
    }
    None
}

/// The print bindings, whose named templates [`unknown_template`] checks.
const BINDINGS_KEY: &str = "receipt.print_bindings";

/// Each compiled-in country and the optional sections its law requires.
fn required_sections(countries: &CountryRegistry) -> Vec<RequiredSections> {
    countries
        .modules()
        .map(|module| (module.country_code(), module.receipt_required_sections()))
        .filter(|(_, sections)| !sections.is_empty())
        .collect()
}

/// Whether a compiled-in country forbids `RECEIPT_MODIFIER_ROWS_OPTIONAL` (ADR-0298 decision 4).
fn optional_forbidden(countries: &CountryRegistry) -> bool {
    let optional = SettingDefaultValue::Choice(ReceiptModifierRows::Optional.as_wire());
    countries
        .modules()
        .flat_map(pos_country::CountryModule::forbidden_settings)
        .any(|forbidden| forbidden.setting_key == MODIFIER_ROWS_KEY && forbidden.value == optional)
}

/// The written scope as a store with nothing narrower would see it, so a write that reaches no
/// store yet is still checked at its own scope. A store scope is among the stores reached.
fn scope_placement(
    tenant: TenantId,
    scope: SettingScope,
    scope_id: &str,
) -> Option<StorePlacement> {
    let place = |brand_id: Option<&str>, store_group_ids: Vec<String>| StorePlacement {
        tenant_id: tenant.to_string(),
        brand_id: brand_id.map(str::to_owned),
        store_group_ids,
        store_id: String::new(),
        country_code: None,
    };
    match scope {
        SettingScope::Tenant => Some(place(None, Vec::new())),
        SettingScope::Brand => Some(place(Some(scope_id), Vec::new())),
        SettingScope::StoreGroup => Some(place(None, vec![scope_id.to_owned()])),
        SettingScope::Country => Some(StorePlacement {
            country_code: CountryCode::parse(scope_id).ok(),
            ..place(None, Vec::new())
        }),
        SettingScope::Store | SettingScope::Unspecified => None,
    }
}
