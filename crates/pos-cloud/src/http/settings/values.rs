// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `PUT` and `DELETE /admin/settings`: a setting's value written or cleared at one scope.

use axum::Json;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use pos_cloud_api::console::{audit_action, require_permission};
use pos_cloud_api::response::{parse_ulid_fields, permission_denied};
use pos_proto::determinism::ClockSource;
use pos_proto::ids::TenantId;
use pos_proto::settings::{SettingScope, register};
use pos_proto::wire_enum::Open;
use serde::Deserialize;

use super::lowering::{Lowered, confirmed_lowering};
use super::publish::SettingPublishResult;
use super::publish::{TenantLayout, publish_settings_to};
use super::{
    SettingsState, parse_setting_scope, publish_results_response, setting_audit_id,
    settings_store_error_response,
};
use crate::auth::admin::{AdminContext, AdminRole, AdminStore};
use crate::auth::console_rbac::{ConsolePermission, role_grants};
use crate::config_tree::ConfigTreeStore;
use crate::http::setting_refusal::setting_refusal_response;
use crate::http::{not_found, settings_confirm};
use crate::registry::RegistryStore;
use crate::settings::SettingValueSchema;
use crate::settings::SettingsStore;
use crate::store_groups::StoreGroupStore;
use pos_cloud_api::response::StoresPublished;
use pos_cloud_config::package_pin::SettingsPackages;

/// The tenant a settings read is for.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct SettingsTenantQuery {
    pub(super) tenant_id: String,
}

/// A `PUT /admin/settings` body: one value, at one scope.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct PutSettingRequest {
    tenant_id: String,
    setting_key: String,
    /// `SETTING_SCOPE_TENANT`, `_BRAND`, `_COUNTRY`, `_STORE_GROUP` or `_STORE`.
    scope: String,
    /// The tenant, brand, store group or store the value is for, or at `_COUNTRY` an ISO 3166-1
    /// alpha-2 code such as `VN`.
    scope_id: String,
    #[schema(value_type = SettingValueSchema)]
    value: serde_json::Value,
    /// Whether the person confirmed the notice of a value that needs it (ADR-0169 decision 2).
    #[serde(default)]
    notice_confirmed: bool,
    /// The country whose pack the console took the value from (ADR-0183), recorded on the value
    /// only when that pack gives the setting exactly this value. Absent for a person's own value,
    /// which clears any pack the value came from before.
    #[serde(default)]
    #[schema(example = "VN")]
    pack_country_code: Option<String>,
    /// Whether the stores the value reaches are published in the same request (default `true`).
    /// With `false` the value is saved and checked as any write, and each store it reaches is
    /// answered `SETTING_PUBLISH_HELD` until a settings publish reaches it (ADR-0323 decision 1).
    #[serde(default = "publish_by_default")]
    #[schema(default = true)]
    publish: bool,
}

/// A write publishes unless it asks not to, so a client that sends no `publish` behaves as before.
const fn publish_by_default() -> bool {
    true
}

#[utoipa::path(
    put,
    path = "/admin/settings",
    security(("session_cookie" = [])),
    extensions(("x-permission" = json!("console.config.publish"))),
    request_body(
        content = PutSettingRequest, description = "The tenant, the setting's key, the scope (SETTING_SCOPE_TENANT, _BRAND, \
                       _COUNTRY, _STORE_GROUP or _STORE), the id it is for, the value, and \
                       notice_confirmed (default false), true when the person confirmed the \
                       notice of a value its catalogue entry's confirm names, and \
                       pack_country_code, the country whose pack the value was taken from, \
                       recorded only when that pack gives this setting this value, and publish \
                       (default true), false to save the value without publishing it",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = StoresPublished<SettingPublishResult>, description = "Written, and every store it reaches republished. The body \
                                      lists each store with SETTING_PUBLISH_APPLIED and the new \
                                      config version, SETTING_PUBLISH_UNCHANGED, or \
                                      SETTING_PUBLISH_FAILED. With publish: false, the value is \
                                      saved after the same checks and each store it reaches is \
                                      SETTING_PUBLISH_HELD: nothing is published"),
        (status = 400, description = "An id is not a ULID, the scope is not a scope, the setting \
                                      is not in the register, the setting cannot be set at that \
                                      scope, the value is not one it takes, the value needs its \
                                      notice confirmed and notice_confirmed is not true (also for a \
                                      number it lowers at some store; ADR-0374), a \
                                      tenant-scope value names another tenant, a wording text \
                                      names a key its catalogue lacks, drops or adds an argument \
                                      or overrides a fixed key (UNKNOWN_MESSAGE_KEY, \
                                      ARGUMENTS_CHANGED, MESSAGE_KEY_FIXED), a print binding \
                                      names a station or printer above a store's scope, one the \
                                      store does not publish, or a station's printer for guest \
                                      paper (PRINT_TARGET_NEEDS_STORE_SCOPE, PRINT_TARGET_UNKNOWN, \
                                      PRINT_TARGET_NOT_ALLOWED), a print binding names a \
                                      template a store it reaches does not hold for its document \
                                      (PRINT_TEMPLATE_UNKNOWN), or the setting is \
                                      written only through its own route \
                                      (WRITTEN_THROUGH_ITS_ROUTE: package.chosen_version_id, \
                                      permissions.enforced)", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.config.publish, or the permission the setting's catalogue entry names beyond it (receipt.print_bindings: console.print_bindings.manage; receipt.document_templates: console.print_templates.manage); PERMISSION_DENIED names the one missing", body = crate::openapi_admin::ErrorResponse),
        (status = 404, description = "The tenant has no such brand, store group or store", body = crate::openapi_admin::ErrorResponse),
        (status = 409, description = "The store group is archived, so its values reach no store", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The settings store, the registry, the store groups or the \
                                      config tree is unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "settings",
)]
/// `PUT /admin/settings` — writes one value and republishes every store it reaches, or with
/// `publish: false` saves it for a later settings publish (ADR-0323 decision 1).
pub(super) async fn admin_put_setting<St, Rg, Grp, Cfg, A, C>(
    State(state): State<SettingsState<St, Rg, Grp, Cfg, A, C>>,
    headers: HeaderMap,
    Json(request): Json<PutSettingRequest>,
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
    if let Some(denied) = own_permission_refusal(&context, &request.setting_key) {
        return denied;
    }
    let tenant_id = match parse_ulid_fields([("tenant_id", &request.tenant_id)]) {
        Ok([tenant_id]) => TenantId::new(tenant_id),
        Err(refusal) => return refusal,
    };
    let scope = match parse_setting_scope(&request.scope) {
        Ok(scope) => scope,
        Err(refusal) => return refusal,
    };
    let (setting, notice) =
        match crate::settings::validate(&request.setting_key, scope, &request.value).and_then(
            |setting| {
                crate::settings::confirmation(&setting, &request.value, request.notice_confirmed)
                    .map(|notice| (setting, notice))
            },
        ) {
            Ok(checked) => checked,
            Err(refusal) => return setting_refusal_response(&refusal),
        };
    let layout = match state.layout(tenant_id).await {
        Ok(layout) => layout,
        Err(refusal) => return refusal,
    };
    let scope_id = match layout.scope_target(scope, &request.scope_id) {
        Ok(scope_id) => scope_id,
        Err(refusal) => return refusal,
    };
    let slot = (request.setting_key.as_str(), scope, scope_id.as_str());
    let before =
        match before_write(&state, tenant_id, &layout, slot, (&setting, &request.value)).await {
            Ok(before) => before,
            Err(refusal) => return refusal,
        };
    let asked = (Some(&request.value), request.notice_confirmed);
    let lowered = match confirmed_lowering(&state, tenant_id, &layout, slot, asked).await {
        Ok(lowered) => lowered,
        Err(refusal) => return refusal,
    };
    let value = crate::settings::SettingValue {
        setting_key: request.setting_key.clone(),
        scope: Open::from_known(scope),
        scope_id: scope_id.clone(),
        value: request.value.clone(),
        update_time: state.clock.now(),
        pack_country_code: super::presets::pack_gave(
            &state.country_values,
            request.pack_country_code.as_deref(),
            &request.setting_key,
            &request.value,
        ),
    };
    if let Err(error) = state.settings.put(tenant_id, &value).await {
        return settings_store_error_response(&error);
    }
    let reached = layout.reached_by(scope, &scope_id);
    let results = publish_or_hold(&state, tenant_id, &layout, &reached, request.publish).await;
    audit_action(
        &state.audit,
        &state.clock,
        &context,
        Some(tenant_id),
        "setting.set",
        "setting",
        &setting_audit_id(&request.setting_key, scope, &scope_id),
        before.map(|value| serde_json::json!({ "value": value })),
        Some(set_after(&request, notice, lowered.as_ref())),
    )
    .await;
    publish_results_response(&results)
}

/// The value held where a write lands, before it lands, once the law of every store it reaches
/// (ADR-0223 decision 3), the `package` settings' own rules (ADR-0189 decision 2), the order
/// channels' never-dropped tokens (ADR-0260 decision 3) and the wording catalogues (ADR-0273) let
/// it through.
async fn before_write<St, Rg, Grp, Cfg, A, C>(
    state: &SettingsState<St, Rg, Grp, Cfg, A, C>,
    tenant_id: TenantId,
    layout: &TenantLayout,
    (setting_key, scope, scope_id): (&str, SettingScope, &str),
    (setting, value): (&pos_proto::settings::Setting, &serde_json::Value),
) -> Result<Option<serde_json::Value>, Response>
where
    St: SettingsStore + SettingsPackages,
    Cfg: ConfigTreeStore,
{
    // `permissions.enforced` is written only through its own routes (ADR-0272 decision 2).
    super::permissions_switch::own_route_refusal(setting_key).map_or(Ok(()), Err)?;
    // A wording text names a key its front end has, keeps its arguments, and is not a fixed key
    // (ADR-0273 decisions 4 and 5).
    if let Some(refusal) = pos_cloud_config::wording_check::refusal(setting_key, value) {
        return Err(setting_refusal_response(&refusal.into()));
    }
    super::country_law::law_refusal(
        &state.country_forbidden,
        &state.config_trees,
        tenant_id,
        &layout.reached_by(scope, scope_id),
        (setting_key, value),
    )
    .await?;
    // A binding's station or printer is the store's own (ADR-0297 decisions 3 and 5).
    super::print_bindings::store_refusal(
        &state.config_trees,
        tenant_id,
        (setting_key, scope, scope_id),
        value,
    )
    .await?;
    let held = state
        .settings
        .list(tenant_id)
        .await
        .map_err(|error| settings_store_error_response(&error))?;
    // A receipt template's keys and the sections its stores require (ADR-0207, ADR-0298).
    let required = state
        .receipt
        .required_for(&held, (tenant_id, layout), (scope, scope_id));
    state
        .receipt
        .check(tenant_id, setting_key, value, &required)
        .await?;
    // A binding's named template is one every place it reaches holds (ADR-0297 decision 2).
    if let Some(refusal) = super::receipt::unknown_template(
        &held,
        (tenant_id, layout),
        (setting_key, scope, scope_id),
        value,
    ) {
        return Err(refusal);
    }
    let slot = (setting_key, scope, scope_id);
    if let Some(refusal) = super::package_pin::package_write_refusal(
        state.settings.packages(),
        tenant_id,
        layout,
        &held,
        slot,
        value,
    )
    .await
    {
        return Err(refusal);
    }
    let before = held
        .into_iter()
        .find(|held| {
            held.setting_key == setting_key
                && held.scope.known() == scope
                && held.scope_id == scope_id
        })
        .map(|held| held.value);
    // A published type or source is deactivated, never removed (ADR-0260 decision 3).
    crate::settings::keeps_tokens(setting, before.as_ref(), value)
        .map_err(|refusal| setting_refusal_response(&refusal))?;
    Ok(before)
}

/// What the entry of a write records after it: the value, the notice confirmed for it or for a lowering, and
/// that it was not published.
fn set_after(
    request: &PutSettingRequest,
    notice: Option<&'static str>,
    lowered: Option<&Lowered>,
) -> serde_json::Value {
    let after = settings_confirm::audit_after(&request.value, notice);
    held_marked(lowering_marked(after, lowered), request.publish)
}

/// What the entry of a clear records after it, if anything: a confirmed lowering, and that it was not
/// published.
fn cleared_after(lowered: Option<&Lowered>, publish: bool) -> Option<serde_json::Value> {
    (lowered.is_some() || !publish)
        .then(|| held_marked(lowering_marked(serde_json::json!({}), lowered), publish))
}

/// The value a `DELETE /admin/settings` clears.
#[derive(Debug, Clone, Deserialize)]
pub(super) struct ClearSettingQuery {
    tenant_id: String,
    setting_key: String,
    scope: String,
    scope_id: String,
    #[serde(default = "publish_by_default")]
    publish: bool,
    /// Whether the person confirmed the notice of a clear that lowers a number (ADR-0374).
    #[serde(default)]
    notice_confirmed: bool,
}

/// Publishes the stores a write `reached`, or, when the write asked not to publish, answers each
/// one `SETTING_PUBLISH_HELD` (ADR-0323 decision 1).
async fn publish_or_hold<St, Rg, Grp, Cfg, A, C>(
    state: &SettingsState<St, Rg, Grp, Cfg, A, C>,
    tenant_id: TenantId,
    layout: &TenantLayout,
    reached: &[pos_proto::ids::StoreId],
    publish: bool,
) -> Vec<SettingPublishResult>
where
    St: SettingsStore + SettingsPackages,
    Cfg: ConfigTreeStore,
    C: ClockSource,
{
    if publish {
        publish_settings_to(state, tenant_id, layout, reached).await
    } else {
        SettingPublishResult::held(reached)
    }
}

/// The audit's `after`, with the notice somebody confirmed for a lowering and at how many stores (ADR-0374).
fn lowering_marked(after: serde_json::Value, lowered: Option<&Lowered>) -> serde_json::Value {
    match lowered {
        Some(lowered) => lowered.onto(Some(after)),
        None => after,
    }
}

/// The audit's `after`, marked `published: false` when the write saved without publishing, so the
/// settings history can say a value was saved and not yet applied.
fn held_marked(mut after: serde_json::Value, publish: bool) -> serde_json::Value {
    if !publish && let Some(fields) = after.as_object_mut() {
        fields.insert("published".to_owned(), serde_json::Value::Bool(false));
    }
    after
}

#[utoipa::path(
    delete,
    path = "/admin/settings",
    security(("session_cookie" = [])),
    extensions(("x-permission" = json!("console.config.publish"))),
    params(
        ("tenant_id" = String, Query, description = "The tenant (a 26-character ULID)"),
        ("setting_key" = String, Query, description = "The setting's key, node.field"),
        ("scope" = String, Query, description = "SETTING_SCOPE_TENANT, _BRAND, _COUNTRY, _STORE_GROUP or _STORE"),
        ("scope_id" = String, Query, description = "The tenant, brand, country code, store group or store the value was written for"),
        ("publish" = Option<bool>, Query, description = "Whether the stores it reached are published in the same request (default true); false clears the value and publishes nothing, answering each store SETTING_PUBLISH_HELD (ADR-0323)"),
        ("notice_confirmed" = Option<bool>, Query, description = "Whether the person confirmed the notice of a clear that lowers a number at some store (default false; ADR-0374)"),
    ),
    responses(
        (status = 200, body = StoresPublished<SettingPublishResult>, description = "Cleared, and every store it reached republished, with the \
                                      same per-store outcomes as a write, SETTING_PUBLISH_HELD \
                                      included"),
        (status = 400, description = "An id is not a ULID, the scope is not a scope, the clear lowers a \
                                      number whose lowering needs its notice confirmed and \
                                      notice_confirmed is not true, or the \
                                      setting is written only through its own route \
                                      (WRITTEN_THROUGH_ITS_ROUTE: permissions.enforced)", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.config.publish, or the permission the setting's catalogue entry names beyond it (receipt.print_bindings: console.print_bindings.manage; receipt.document_templates: console.print_templates.manage); PERMISSION_DENIED names the one missing", body = crate::openapi_admin::ErrorResponse),
        (status = 404, description = "No value is written there", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The settings store, the registry, the store groups or the \
                                      config tree is unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "settings",
)]
/// `DELETE /admin/settings` — clears one value and republishes every store it reached, which then
/// run the next most specific value, or the default.
pub(super) async fn admin_clear_setting<St, Rg, Grp, Cfg, A, C>(
    State(state): State<SettingsState<St, Rg, Grp, Cfg, A, C>>,
    headers: HeaderMap,
    Query(query): Query<ClearSettingQuery>,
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
    if let Some(refusal) = super::permissions_switch::own_route_refusal(&query.setting_key) {
        return refusal;
    }
    if let Some(denied) = own_permission_refusal(&context, &query.setting_key) {
        return denied;
    }
    let tenant_id = match parse_ulid_fields([("tenant_id", &query.tenant_id)]) {
        Ok([tenant_id]) => TenantId::new(tenant_id),
        Err(refusal) => return refusal,
    };
    let scope = match parse_setting_scope(&query.scope) {
        Ok(scope) => scope,
        Err(refusal) => return refusal,
    };
    let scope_id = match parse_ulid_fields([("scope_id", &query.scope_id)]) {
        Ok([scope_id]) => scope_id.to_string(),
        Err(refusal) => return refusal,
    };
    let held = match state.settings.list(tenant_id).await {
        Ok(values) => values.into_iter().find(|held| {
            held.setting_key == query.setting_key
                && held.scope.known() == scope
                && held.scope_id == scope_id
        }),
        Err(error) => return settings_store_error_response(&error),
    };
    let Some(held) = held else {
        return not_found("setting value");
    };
    let layout = match state.layout(tenant_id).await {
        Ok(layout) => layout,
        Err(refusal) => return refusal,
    };
    let slot = (query.setting_key.as_str(), scope, scope_id.as_str());
    let asked = (None, query.notice_confirmed);
    let lowered = match confirmed_lowering(&state, tenant_id, &layout, slot, asked).await {
        Ok(lowered) => lowered,
        Err(refusal) => return refusal,
    };
    match state
        .settings
        .delete(tenant_id, &query.setting_key, scope, &scope_id)
        .await
    {
        Ok(_) => {}
        Err(error) => return settings_store_error_response(&error),
    }
    let reached = layout.reached_by(scope, &scope_id);
    let results = publish_or_hold(&state, tenant_id, &layout, &reached, query.publish).await;
    audit_action(
        &state.audit,
        &state.clock,
        &context,
        Some(tenant_id),
        "setting.clear",
        "setting",
        &setting_audit_id(&query.setting_key, scope, &scope_id),
        Some(serde_json::json!({ "value": held.value })),
        cleared_after(lowered.as_ref(), query.publish),
    )
    .await;
    publish_results_response(&results)
}

/// The `403` a settings write answers when the setting needs a console permission of its own
/// beyond `console.config.publish` and the person's role lacks it, naming the permission
/// ([ADR-0294](../../../../../docs/adr/0294-one-role-catalogue-scoped-grants-and-a-denial-that-names-the-missing-permission.md)
/// decisions 3 and 4, [ADR-0297](../../../../../docs/adr/0297-a-print-is-bound-to-its-trigger-template-printer-and-copies.md)
/// decision 6). A permission the console's catalogue does not hold refuses everyone, so a mistyped
/// id closes the setting rather than opening it.
fn own_permission_refusal(context: &AdminContext, setting_key: &str) -> Option<Response> {
    missing_own_permission(context.admin.role, setting_key).map(permission_denied)
}

/// The permission of its own a write of `setting_key` needs that `role` lacks, if any.
pub(in crate::http) fn missing_own_permission(
    role: AdminRole,
    setting_key: &str,
) -> Option<&'static str> {
    let id = register()
        .into_iter()
        .find(|setting| setting.key() == setting_key)?
        .own_permission()?;
    let granted = ConsolePermission::ALL
        .iter()
        .find(|permission| permission.meta().id == id)
        .is_some_and(|permission| role_grants(role, *permission));
    (!granted).then_some(id)
}

/// The permission of its own that `role` lacks for a register setting `after`, a whole authored
/// config layer, changes from `before`, the layer it replaces, if any
/// ([ADR-0294](../../../../../docs/adr/0294-one-role-catalogue-scoped-grants-and-a-denial-that-names-the-missing-permission.md)
/// decision 3).
///
/// A layer is written whole, so a setting the layer carries unchanged is not a write of it: a role
/// may still edit the rest of a layer that holds a setting it may not change. Adding, changing or
/// removing the setting's value is a write, and needs the setting's own permission as the settings
/// route does.
pub(in crate::http) fn missing_own_permission_for_layer(
    role: AdminRole,
    before: &serde_json::Value,
    after: &serde_json::Value,
) -> Option<&'static str> {
    register()
        .into_iter()
        .filter(|setting| setting.own_permission().is_some())
        .find_map(|setting| {
            let read = |layer: &serde_json::Value| {
                layer
                    .get(setting.node)
                    .and_then(|node| node.get(setting.field))
                    .cloned()
            };
            if read(before) == read(after) {
                return None;
            }
            missing_own_permission(role, &setting.key())
        })
}

/// The refusal a whole authored config layer `after` earns for a register setting it changes from
/// `before`, the layer it replaces, with a value the setting does not take, if any.
///
/// The settings route holds every value to the register before it is stored
/// ([`crate::settings::validate`]) and a wording text to its catalogue; a layer written whole is
/// held to the same rules for each setting it adds or changes, so a value the edge would refuse to
/// read, keeping its last node, is never published. A setting the layer carries unchanged or
/// removes is no write of a value, and is not checked again. The checks that read the tenant's
/// grid, its stores or its other values stay the settings route's.
pub(in crate::http) fn layer_value_refusal(
    before: &serde_json::Value,
    after: &serde_json::Value,
) -> Option<crate::settings::SettingRefusal> {
    register().into_iter().find_map(|setting| {
        let read = |layer: &serde_json::Value| {
            layer
                .get(setting.node)
                .and_then(|node| node.get(setting.field))
                .cloned()
        };
        let value = read(after)?;
        if read(before).as_ref() == Some(&value) {
            return None;
        }
        let setting_key = setting.key();
        if let Err(refusal) = setting.check(&value) {
            return Some(crate::settings::SettingRefusal::ValueNotAllowed {
                allowed: setting.takes(),
                setting_key,
                refusal,
            });
        }
        pos_cloud_config::wording_check::refusal(&setting_key, &value).map(Into::into)
    })
}

#[cfg(test)]
mod tests {
    use pos_proto::settings::OWN_PERMISSIONS;
    use serde_json::json;

    use super::{layer_value_refusal, missing_own_permission, missing_own_permission_for_layer};
    use crate::auth::admin::AdminRole;
    use crate::auth::console_rbac::ConsolePermission;

    #[test]
    fn every_permission_a_setting_names_is_in_the_consoles_catalogue() {
        for (setting, id) in OWN_PERMISSIONS {
            assert!(
                ConsolePermission::ALL
                    .iter()
                    .any(|permission| permission.meta().id == *id),
                "{setting} names {id}, which the console's catalogue does not hold"
            );
        }
    }

    #[test]
    fn a_role_without_the_settings_own_permission_is_refused_by_name() {
        assert_eq!(
            missing_own_permission(AdminRole::Viewer, "receipt.print_bindings"),
            Some("console.print_bindings.manage")
        );
        for role in [AdminRole::Owner, AdminRole::Admin, AdminRole::Ops] {
            assert_eq!(missing_own_permission(role, "receipt.print_bindings"), None);
        }
        // The named templates are Owner's and Admin's, not Ops' (ADR-0297 decision 6).
        for role in [AdminRole::Ops, AdminRole::Viewer] {
            assert_eq!(
                missing_own_permission(role, "receipt.document_templates"),
                Some("console.print_templates.manage")
            );
        }
        for role in [AdminRole::Owner, AdminRole::Admin] {
            assert_eq!(
                missing_own_permission(role, "receipt.document_templates"),
                None
            );
        }
        // A setting with no permission of its own, and a key the register does not hold, ask for
        // nothing beyond the route's.
        assert_eq!(
            missing_own_permission(AdminRole::Viewer, "receipt.templates"),
            None
        );
        assert_eq!(
            missing_own_permission(AdminRole::Viewer, "no.such_setting"),
            None
        );
    }

    #[test]
    fn a_layer_that_changes_a_setting_needs_its_own_permission() {
        let templates =
            json!({ "receipt": { "document_templates": [{ "template_id": "kitchen_big" }] } });
        let empty = json!({});
        // Adding, and removing, the named templates is Owner's and Admin's (ADR-0297 decision 6).
        for (before, after) in [(&empty, &templates), (&templates, &empty)] {
            assert_eq!(
                missing_own_permission_for_layer(AdminRole::Ops, before, after),
                Some("console.print_templates.manage")
            );
            assert_eq!(
                missing_own_permission_for_layer(AdminRole::Admin, before, after),
                None
            );
        }
        // A layer that carries the setting unchanged, and one that never names it, ask for
        // nothing beyond the route's.
        let unchanged = json!({
            "receipt": { "document_templates": [{ "template_id": "kitchen_big" }] },
            "locale": { "language": "vi" }
        });
        assert_eq!(
            missing_own_permission_for_layer(AdminRole::Ops, &templates, &unchanged),
            None
        );
        assert_eq!(
            missing_own_permission_for_layer(AdminRole::Ops, &empty, &json!({ "locale": {} })),
            None
        );
    }

    #[test]
    fn a_layer_is_held_to_the_register_for_each_setting_it_changes() {
        let empty = json!({});
        // A kind this release prints no named template on, and a binding of no known shape, are
        // refused as the settings route refuses them.
        let receipt_kind = json!({ "receipt": { "document_templates": [{
            "template_id": "receipt_big",
            "document_kind": "PRINT_DOCUMENT_KIND_RECEIPT",
            "footer_keys": ["receipt.footer.thanks"]
        }] } });
        let not_a_binding =
            json!({ "receipt": { "print_bindings": [{ "binding_id": "Bad Id" }] } });
        for layer in [&receipt_kind, &not_a_binding] {
            assert!(
                layer_value_refusal(&empty, layer).is_some(),
                "{layer} is refused"
            );
        }
        // A sound value, a value carried unchanged, a removed one and a key the register does not
        // hold are not refused.
        let kitchen = json!({ "receipt": { "document_templates": [{
            "template_id": "kitchen_big",
            "document_kind": "PRINT_DOCUMENT_KIND_KITCHEN_TICKET",
            "footer_keys": ["receipt.footer.thanks"]
        }] } });
        assert_eq!(layer_value_refusal(&empty, &kitchen), None);
        assert_eq!(layer_value_refusal(&receipt_kind, &receipt_kind), None);
        assert_eq!(layer_value_refusal(&receipt_kind, &empty), None);
        assert_eq!(
            layer_value_refusal(&empty, &json!({ "receipt": { "no_such_field": 1 } })),
            None
        );
    }
}
