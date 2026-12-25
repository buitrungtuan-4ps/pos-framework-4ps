// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `POST /admin/settings/country-defaults`: a country's pack seeds the tenant's values for that
//! country, on request
//! ([ADR-0318](../../../../docs/adr/0318-a-setting-may-be-written-for-a-country-the-stores-published-country.md)
//! decision 8).
//!
//! Each value the pack gives (`setting_defaults`, ADR-0183) that the tenant has not written at that
//! country is written there, marked with the pack's country. A value at a country changes every
//! store already open there, so this is never automatic: the console previews it first
//! (`dry_run`), and the write is audited.

use std::collections::BTreeMap;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use pos_cloud_api::console::{audit_action, require_permission};
use pos_cloud_api::response::{api_error_with_details, parse_ulid_fields};
use pos_proto::ErrorStatus;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::TenantId;
use pos_proto::locale::CountryCode;
use pos_proto::settings::SettingScope;
use pos_proto::time::Timestamp;
use pos_proto::wire_enum::Open;
use serde::{Deserialize, Serialize};

use super::publish::{SettingPublishResult, publish_settings_to};
use super::{SettingsState, settings_store_error_response};
use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::config_tree::ConfigTreeStore;
use crate::http::{Json, not_found};
use crate::registry::RegistryStore;
use crate::settings::{SettingValue, SettingsStore, confirmation, validate};
use crate::store_groups::StoreGroupStore;
use pos_cloud_config::package_pin::SettingsPackages;

/// A `POST /admin/settings/country-defaults` body.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct CountryDefaultsRequest {
    tenant_id: String,
    /// The country, an ISO 3166-1 alpha-2 code such as `VN`.
    country_code: String,
    /// `true` answers what would be written and which stores it would reach, and writes nothing.
    #[serde(default)]
    dry_run: bool,
}

/// What seeding a country answers.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub(super) struct CountryDefaultsApplied {
    /// The country, in capitals.
    country_code: String,
    /// The setting keys written at the country (or that would be, on a dry run).
    applied: Vec<String>,
    /// The keys the pack gives that the tenant already set at the country, which are kept.
    kept: Vec<String>,
    /// The keys the pack gives that are not written here: a value written only with a recorded
    /// confirmation, which a person writes on Settings.
    not_written: Vec<String>,
    /// The tenant's stores the country reaches.
    reached_store_ids: Vec<String>,
    /// One result per store reached, after the write; empty on a dry run.
    stores: Vec<SettingPublishResult>,
}

#[utoipa::path(
    post,
    path = "/admin/settings/country-defaults",
    security(("session_cookie" = [])),
    extensions(("x-permission" = json!("console.config.publish"))),
    request_body(
        content = CountryDefaultsRequest, description = "The tenant, the country and whether this \
                       is a preview",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = CountryDefaultsApplied, description = "Each value the country's pack \
                                      gives that the tenant has not set at that country is written \
                                      there, marked with the pack's country, and every store the \
                                      country reaches is republished; on a dry run nothing is \
                                      written"),
        (status = 400, description = "tenant_id is not a ULID, or country_code is not two letters", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No valid session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role may not publish configuration", body = crate::openapi_admin::ErrorResponse),
        (status = 404, description = "No compiled-in pack for the country", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The settings store, the registry, the store groups or the \
                                      config tree is unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "settings",
)]
/// `POST /admin/settings/country-defaults` — writes a country pack's values at that country for the
/// tenant, previewed first (ADR-0318 decision 8).
pub(super) async fn admin_apply_country_defaults<St, Rg, Grp, Cfg, A, C>(
    State(state): State<SettingsState<St, Rg, Grp, Cfg, A, C>>,
    headers: HeaderMap,
    Json(request): Json<CountryDefaultsRequest>,
) -> Response
where
    St: SettingsStore + SettingsPackages + Clone + Send + Sync + 'static,
    Rg: RegistryStore + Clone + Send + Sync + 'static,
    Grp: StoreGroupStore + Clone + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let context = match require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::PublishConfig,
    )
    .await
    {
        Ok(context) => context,
        Err(denied) => return denied,
    };
    let tenant_id = match parse_ulid_fields([("tenant_id", &request.tenant_id)]) {
        Ok([tenant_id]) => TenantId::new(tenant_id),
        Err(refusal) => return refusal,
    };
    let Ok(country) = CountryCode::parse(request.country_code.trim()) else {
        return api_error_with_details(
            ErrorStatus::InvalidArgument,
            "country_code is an ISO 3166-1 alpha-2 code, two letters such as VN",
            &[("country_code", "INVALID_FORMAT")],
        );
    };
    let Some(pack) = state.country_values.get(&country) else {
        return not_found("country pack");
    };
    let layout = match state.layout(tenant_id).await {
        Ok(layout) => layout,
        Err(refusal) => return refusal,
    };
    let held = match state.settings.list(tenant_id).await {
        Ok(held) => held,
        Err(error) => return settings_store_error_response(&error),
    };
    let reached = layout.reached_by(SettingScope::Country, country.as_str());
    let (mut answer, writes) = plan(pack, &held, country, state.clock.now());
    answer.reached_store_ids = reached.iter().map(ToString::to_string).collect();
    if request.dry_run {
        return (StatusCode::OK, Json(answer)).into_response();
    }
    for write in &writes {
        if let Err(error) = state.settings.put(tenant_id, write).await {
            return settings_store_error_response(&error);
        }
    }
    answer.stores = publish_settings_to(&state, tenant_id, &layout, &reached).await;
    audit_action(
        &state.audit,
        &state.clock,
        &context,
        Some(tenant_id),
        "setting.country_defaults.apply",
        "country",
        country.as_str(),
        None,
        Some(serde_json::json!({ "settings": answer.applied })),
    )
    .await;
    (StatusCode::OK, Json(answer)).into_response()
}

/// Which of `pack`'s values would be written at `country`, given what the tenant `held`: the answer
/// without its stores, and the values to write.
fn plan(
    pack: &BTreeMap<String, serde_json::Value>,
    held: &[SettingValue],
    country: CountryCode,
    now: Timestamp,
) -> (CountryDefaultsApplied, Vec<SettingValue>) {
    let mut answer = CountryDefaultsApplied {
        country_code: country.as_str().to_owned(),
        applied: Vec::new(),
        kept: Vec::new(),
        not_written: Vec::new(),
        reached_store_ids: Vec::new(),
        stores: Vec::new(),
    };
    let mut writes = Vec::new();
    for (key, value) in pack {
        let set_here = held.iter().any(|row| {
            row.setting_key == *key
                && row.scope.known() == SettingScope::Country
                && row.scope_id == country.as_str()
        });
        if set_here {
            answer.kept.push(key.clone());
            continue;
        }
        let writable = validate(key, SettingScope::Country, value)
            .is_ok_and(|setting| confirmation(&setting, value, false).is_ok());
        if !writable {
            answer.not_written.push(key.clone());
            continue;
        }
        answer.applied.push(key.clone());
        writes.push(SettingValue {
            setting_key: key.clone(),
            scope: Open::from_known(SettingScope::Country),
            scope_id: country.as_str().to_owned(),
            value: value.clone(),
            update_time: now,
            pack_country_code: Some(country),
        });
    }
    (answer, writes)
}
