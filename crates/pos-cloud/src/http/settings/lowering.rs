// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! How many stores a write of a setting lowers, for a number the register confirms the lowering of
//! ([ADR-0374](../../../../../docs/adr/0374-event-retention-is-a-setting-of-the-register.md) decision 3):
//! `GET /admin/settings/lowering`, which the console says in words before the write, and the check the
//! write and the clear make themselves.
//!
//! What a store runs now is read from its published configuration and not from the saved values: a value
//! saved and not applied yet has deleted nothing.

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use pos_cloud_api::console::require_permission;
use pos_cloud_api::response::parse_ulid_fields;
use pos_cloud_config::route::config_store_error_response;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::TenantId;
use pos_proto::settings::{ConfirmWhen, Setting, SettingScope, register};
use serde::Deserialize;

use super::publish::TenantLayout;
use super::{SettingsState, parse_setting_scope, settings_store_error_response};
use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::config_tree::ConfigTreeStore;
use crate::http::Json;
use crate::http::setting_refusal::setting_refusal_response;
use crate::registry::RegistryStore;
use crate::settings::{SettingRefusal, SettingValue, SettingsStore, resolve_for_store};
use crate::store_groups::StoreGroupStore;
use pos_cloud_config::package_pin::SettingsPackages;

/// A write being considered: the setting, its place, and the value, absent for clearing the one there.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct LoweringQuery {
    tenant_id: String,
    setting_key: String,
    scope: String,
    scope_id: String,
    value: Option<i64>,
}

/// How many stores a write would lower the setting at.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
struct SettingLowering {
    /// The stores that would run a smaller number than they run now. `0` when the write needs no
    /// confirmation.
    stores: usize,
}

#[utoipa::path(
    get,
    path = "/admin/settings/lowering",
    security(("session_cookie" = [])),
    extensions(("x-permission" = json!("console.config.publish"))),
    params(
        ("tenant_id" = String, Query, description = "The tenant (a 26-character ULID)"),
        ("setting_key" = String, Query, description = "The setting's key, node.field"),
        ("scope" = String, Query, description = "SETTING_SCOPE_TENANT, _BRAND, _COUNTRY, _STORE_GROUP or _STORE"),
        ("scope_id" = String, Query, description = "The tenant, brand, country code, store group or store the value would be written for"),
        ("value" = Option<i64>, Query, description = "The number that would be written. Absent for clearing the value written there"),
    ),
    responses(
        (status = 200, body = SettingLowering, description = "`stores`: how many stores would run a smaller number than they run \
                                      now. More than 0 needs `notice_confirmed` on the write (ADR-0374). \
                                      Always 0 for a setting whose lowering needs no confirmation. \
                                      Nothing is written"),
        (status = 400, description = "An id is not a ULID, the scope is not a scope, the setting is not in the \
                                      register or cannot be set there, or the value is not one it takes", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.config.publish", body = crate::openapi_admin::ErrorResponse),
        (status = 404, description = "The tenant has no such brand, store group or store", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The settings store, the registry, the store groups or the config tree is \
                                      unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "settings",
)]
/// `GET /admin/settings/lowering` — how many stores a write would lower a setting at.
pub(super) async fn admin_setting_lowering<St, Rg, Grp, Cfg, A, C>(
    State(state): State<SettingsState<St, Rg, Grp, Cfg, A, C>>,
    headers: HeaderMap,
    Query(query): Query<LoweringQuery>,
) -> Response
where
    St: SettingsStore + SettingsPackages + Clone + Send + Sync + 'static,
    Rg: RegistryStore + Clone + Send + Sync + 'static,
    Grp: StoreGroupStore + Clone + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    if let Err(denied) = require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::PublishConfig,
    )
    .await
    {
        return denied;
    }
    match count(&state, &query).await {
        Ok(stores) => (StatusCode::OK, Json(SettingLowering { stores })).into_response(),
        Err(refusal) => refusal,
    }
}

/// The count behind the route, or the refusal it answers.
async fn count<St, Rg, Grp, Cfg, A, C>(
    state: &SettingsState<St, Rg, Grp, Cfg, A, C>,
    query: &LoweringQuery,
) -> Result<usize, Response>
where
    St: SettingsStore,
    Rg: RegistryStore,
    Grp: StoreGroupStore,
    Cfg: ConfigTreeStore,
    C: ClockSource,
{
    let [tenant_id] = parse_ulid_fields([("tenant_id", &query.tenant_id)])?;
    let tenant_id = TenantId::new(tenant_id);
    let scope = parse_setting_scope(&query.scope)?;
    if let Some(value) = query.value {
        crate::settings::validate(&query.setting_key, scope, &value.into())
            .map_err(|refusal| setting_refusal_response(&refusal))?;
    }
    let layout = state.layout(tenant_id).await?;
    let scope_id = layout.scope_target(scope, &query.scope_id)?;
    let slot = (query.setting_key.as_str(), scope, scope_id.as_str());
    let value = query.value.map(serde_json::Value::from);
    stores_lowered(state, tenant_id, &layout, slot, value.as_ref()).await
}

/// How many stores writing `value` at a place, or clearing the one there for `None`, would lower the setting
/// at. `0`, and nothing read, for a setting whose lowering needs no confirmation.
async fn stores_lowered<St, Rg, Grp, Cfg, A, C>(
    state: &SettingsState<St, Rg, Grp, Cfg, A, C>,
    tenant_id: TenantId,
    layout: &TenantLayout,
    (setting_key, scope, scope_id): (&str, SettingScope, &str),
    value: Option<&serde_json::Value>,
) -> Result<usize, Response>
where
    St: SettingsStore,
    Cfg: ConfigTreeStore,
    C: ClockSource,
{
    let Some(setting) = lowering_confirmed(setting_key) else {
        return Ok(0);
    };
    let mut values = state
        .settings
        .list(tenant_id)
        .await
        .map_err(|error| settings_store_error_response(&error))?;
    values.retain(|held| {
        held.setting_key == setting_key
            && (held.scope.known() != scope || held.scope_id != scope_id)
    });
    if let Some(value) = value {
        values.push(SettingValue {
            setting_key: setting_key.to_owned(),
            scope: pos_proto::Open::from_known(scope),
            scope_id: scope_id.to_owned(),
            value: value.clone(),
            update_time: state.clock.now(),
            pack_country_code: None,
        });
    }
    let reached = layout.reached_by(scope, scope_id);
    let running = state
        .config_trees
        .running_field(tenant_id, &reached, (setting.node, setting.field))
        .await
        .map_err(|error| config_store_error_response(&error))?;
    Ok(running
        .iter()
        .filter(|(store, runs)| {
            let would_run = layout.placement(*store).and_then(|placement| {
                resolve_for_store(&values, &placement)
                    .into_iter()
                    .next()
                    .map(|resolved| resolved.value)
            });
            setting.change_needs_confirming(runs.as_ref(), would_run.as_ref())
        })
        .count())
}

/// The register's setting of this key, when lowering it needs a confirmation.
fn lowering_confirmed(setting_key: &str) -> Option<Setting> {
    register().into_iter().find(|setting| {
        setting.key() == setting_key
            && setting
                .confirm
                .is_some_and(|confirm| confirm.when == ConfirmWhen::Lowered)
    })
}

/// What an audit entry says of a lowering somebody confirmed: the notice, and at how many stores.
pub(super) struct Lowered {
    pub(super) notice: &'static str,
    pub(super) stores: usize,
}

impl Lowered {
    /// Adds the notice and the number of stores to an audit entry's `after`.
    pub(super) fn onto(&self, after: Option<serde_json::Value>) -> serde_json::Value {
        let mut after = after.unwrap_or_else(|| serde_json::json!({}));
        after["notice_confirmed"] = true.into();
        after["notice"] = self.notice.into();
        after["stores_lowered"] = self.stores.into();
        after
    }
}

/// Lets a write, or a clear for `None`, through when it lowers nothing or its notice was confirmed, and
/// answers what to record.
///
/// # Errors
///
/// The `400` naming `notice_confirmed` and the number of stores, or the `503` when they cannot be counted:
/// a write whose reach is not known is not made.
pub(super) async fn confirmed_lowering<St, Rg, Grp, Cfg, A, C>(
    state: &SettingsState<St, Rg, Grp, Cfg, A, C>,
    tenant_id: TenantId,
    layout: &TenantLayout,
    slot: (&str, SettingScope, &str),
    (value, notice_confirmed): (Option<&serde_json::Value>, bool),
) -> Result<Option<Lowered>, Response>
where
    St: SettingsStore,
    Cfg: ConfigTreeStore,
    C: ClockSource,
{
    let stores = stores_lowered(state, tenant_id, layout, slot, value).await?;
    let confirm = lowering_confirmed(slot.0).and_then(|setting| setting.confirm);
    match confirm.filter(|_| stores > 0) {
        None => Ok(None),
        Some(confirm) if notice_confirmed => Ok(Some(Lowered {
            notice: confirm.notice,
            stores,
        })),
        Some(_) => Err(setting_refusal_response(
            &SettingRefusal::LoweringUnconfirmed {
                setting_key: slot.0.to_owned(),
                stores,
            },
        )),
    }
}
