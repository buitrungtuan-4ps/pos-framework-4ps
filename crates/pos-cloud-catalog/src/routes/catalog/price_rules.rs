// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `/admin/catalog/menus/{menu_id}/price-rules`: a menu's channel price rules
//! ([ADR-0292](../../../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)).

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use pos_cloud_api::console::{audit_action, require_permission};
use pos_cloud_api::refusal::unprocessable_violations;
use pos_cloud_api::response::parse_ulid_fields;
use pos_proto::determinism::ClockSource;
use pos_proto::enums::SalesChannel;
use pos_proto::ids::TenantId;
use pos_proto::menu::PriceAdjustMode;
use pos_proto::wire_enum::{Open, WireEnum};
use serde::Deserialize;

use super::{CatalogState, catalog_error_response};
use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::catalog::{CatalogStore, MenuId, MenuPriceRule};
use crate::routes::{RegistryTenantQuery, not_found};

/// The body of a `PUT`: the rule for the channel in the path.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct PutPriceRuleRequest {
    pub(super) tenant_id: String,
    /// The channel whose typed prices it starts from, a `SALES_CHANNEL_*` token.
    pub(super) base_sales_channel: String,
    /// `PRICE_ADJUST_MODE_NONE`, `_PLUS_AMOUNT` or `_PLUS_PERCENT`.
    pub(super) adjust_mode: String,
    /// Minor units, for `PLUS_AMOUNT`.
    #[serde(default)]
    #[schema(nullable = false)]
    pub(super) amount: Option<i64>,
    /// Basis points, for `PLUS_PERCENT`, within ±100 000.
    #[serde(default)]
    #[schema(nullable = false)]
    pub(super) bps: Option<i32>,
    /// The step a derived price rounds to, half up, in minor units; 0 for none.
    #[serde(default)]
    pub(super) rounding_step: i64,
}

/// A channel that names a sellable channel, or `None`.
pub(super) fn channel(token: &str) -> Option<Open<SalesChannel>> {
    let parsed = Open::<SalesChannel>::parse(token);
    (!parsed.is_unrecognised() && parsed.known() != SalesChannel::UNSPECIFIED).then_some(parsed)
}

/// Every reason `rule` cannot be stored beside the menu's other `rules`.
pub(super) fn rule_violations(rule: &MenuPriceRule, rules: &[MenuPriceRule]) -> Vec<String> {
    let mut violations = Vec::new();
    if rule.sales_channel == rule.base_sales_channel {
        violations.push("base_sales_channel must differ from the channel it derives".to_owned());
    }
    let fits = match rule.adjust_mode.known() {
        PriceAdjustMode::Unspecified | PriceAdjustMode::None => {
            rule.amount.is_none() && rule.bps.is_none()
        }
        PriceAdjustMode::PlusAmount => rule.amount.is_some() && rule.bps.is_none(),
        PriceAdjustMode::PlusPercent => {
            rule.amount.is_none() && rule.bps.is_some_and(|bps| bps.abs() <= 100_000)
        }
    };
    if rule.adjust_mode.is_unrecognised() || !fits {
        violations.push(
            "adjust_mode takes no amount for NONE, an amount for PLUS_AMOUNT, and bps within \
             ±100000 for PLUS_PERCENT"
                .to_owned(),
        );
    }
    if rule.rounding_step < 0 {
        violations.push("rounding_step must be zero or more".to_owned());
    }
    let on_menu = rules
        .iter()
        .filter(|other| other.menu_id == rule.menu_id && other.sales_channel != rule.sales_channel);
    for other in on_menu {
        if other.sales_channel == rule.base_sales_channel {
            violations.push(format!(
                "base_sales_channel {} is itself derived on this menu: a base must be typed",
                other.sales_channel.as_wire()
            ));
        }
        if other.base_sales_channel == rule.sales_channel {
            violations.push(format!(
                "{} is the base of {} on this menu, so it cannot be derived",
                rule.sales_channel.as_wire(),
                other.sales_channel.as_wire()
            ));
        }
    }
    violations
}

#[utoipa::path(
    get,
    path = "/admin/catalog/menus/{menu_id}/price-rules",
    extensions(("x-permission" = json!("console.data.read"))),
    security(("session_cookie" = [])),
    params(
        ("menu_id" = String, Path, description = "The menu (a 26-character ULID)"),
        ("tenant_id" = String, Query, description = "The tenant (a 26-character ULID)"),
    ),
    responses(
        (status = 200, body = [MenuPriceRule], description = "The menu's channel price rules, by channel (ADR-0292). A menu also follows the rules of the menus it inherits from, the most specific winning"),
        (status = 400, description = "An id is not a ULID", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No session", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The role lacks console.data.read", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The catalog store is unreachable", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "menus",
)]
/// Lists a menu's channel price rules.
pub(super) async fn admin_list_price_rules<Cat, A, C>(
    State(state): State<CatalogState<Cat, A, C>>,
    headers: HeaderMap,
    Path(menu_id): Path<String>,
    Query(query): Query<RegistryTenantQuery>,
) -> Response
where
    Cat: CatalogStore + Clone + Send + Sync + 'static,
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
    let (menu_id, tenant_id) =
        match parse_ulid_fields([("menu_id", &menu_id), ("tenant_id", &query.tenant_id)]) {
            Ok([menu_id, tenant_id]) => (MenuId::new(menu_id), TenantId::new(tenant_id)),
            Err(refusal) => return refusal,
        };
    match state.catalog.list_price_rules(tenant_id).await {
        Ok(rules) => {
            let rules: Vec<MenuPriceRule> = rules
                .into_iter()
                .filter(|rule| rule.menu_id == menu_id)
                .collect();
            (StatusCode::OK, Json(rules)).into_response()
        }
        Err(error) => catalog_error_response(&error),
    }
}

#[utoipa::path(
    put,
    path = "/admin/catalog/menus/{menu_id}/price-rules/{sales_channel}",
    extensions(("x-permission" = json!("console.catalog.manage"))),
    security(("session_cookie" = [])),
    params(
        ("menu_id" = String, Path, description = "The menu (a 26-character ULID)"),
        ("sales_channel" = String, Path, description = "The channel it derives, a `SALES_CHANNEL_*` token"),
    ),
    request_body(content = PutPriceRuleRequest, description = "`tenant_id`, `base_sales_channel`, `adjust_mode` and its `amount` or `bps`, and `rounding_step`", content_type = "application/json"),
    responses(
        (status = 200, body = MenuPriceRule, description = "Set, replacing any rule the channel had on this menu. A price typed on a placement for the channel still wins. Audited"),
        (status = 400, description = "An id is not a ULID or a channel is not a sales channel", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No session", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The role lacks console.catalog.manage", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 404, description = "The tenant has no such menu", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 422, description = "The base is the channel itself or derived itself, the channel is another rule's base, the amount fields do not fit the mode, or the step is negative", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The catalog store is unreachable", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "menus",
)]
/// Sets a menu's rule for one channel.
pub(super) async fn admin_put_price_rule<Cat, A, C>(
    State(state): State<CatalogState<Cat, A, C>>,
    headers: HeaderMap,
    Path((menu_id, sales_channel)): Path<(String, String)>,
    Json(request): Json<PutPriceRuleRequest>,
) -> Response
where
    Cat: CatalogStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let context = match require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::ManageCatalog,
    )
    .await
    {
        Ok(context) => context,
        Err(denied) => return denied,
    };
    let (menu_id, tenant_id) =
        match parse_ulid_fields([("menu_id", &menu_id), ("tenant_id", &request.tenant_id)]) {
            Ok([menu_id, tenant_id]) => (MenuId::new(menu_id), TenantId::new(tenant_id)),
            Err(refusal) => return refusal,
        };
    let (Some(derived), Some(base)) = (
        channel(&sales_channel),
        channel(&request.base_sales_channel),
    ) else {
        return pos_cloud_api::response::api_error(
            pos_proto::ErrorStatus::InvalidArgument,
            "sales_channel and base_sales_channel must be SALES_CHANNEL_* tokens",
        );
    };
    match state.catalog.list_menus(tenant_id).await {
        Ok(menus) if menus.iter().any(|menu| menu.record.menu_id == menu_id) => {}
        Ok(_) => return not_found("menu"),
        Err(error) => return catalog_error_response(&error),
    }
    let rule = MenuPriceRule {
        tenant_id,
        menu_id,
        sales_channel: derived,
        base_sales_channel: base,
        adjust_mode: Open::parse(&request.adjust_mode),
        amount: request.amount,
        bps: request.bps,
        rounding_step: request.rounding_step,
    };
    let rules = match state.catalog.list_price_rules(tenant_id).await {
        Ok(rules) => rules,
        Err(error) => return catalog_error_response(&error),
    };
    let violations = rule_violations(&rule, &rules);
    if !violations.is_empty() {
        return unprocessable_violations(&violations);
    }
    match state.catalog.put_price_rule(&rule).await {
        Ok(()) => {
            audit_action(
                &state.audit,
                &state.clock,
                &context,
                Some(tenant_id),
                "menu_price_rule.set",
                "menu",
                &menu_id.to_string(),
                None,
                serde_json::to_value(&rule).ok(),
            )
            .await;
            (StatusCode::OK, Json(rule)).into_response()
        }
        Err(error) => catalog_error_response(&error),
    }
}

#[utoipa::path(
    delete,
    path = "/admin/catalog/menus/{menu_id}/price-rules/{sales_channel}",
    extensions(("x-permission" = json!("console.catalog.manage"))),
    security(("session_cookie" = [])),
    params(
        ("menu_id" = String, Path, description = "The menu (a 26-character ULID)"),
        ("sales_channel" = String, Path, description = "The channel, a `SALES_CHANNEL_*` token"),
        ("tenant_id" = String, Query, description = "The tenant (a 26-character ULID)"),
    ),
    responses(
        (status = 204, description = "Removed: the channel sells only what is typed for it again. Audited"),
        (status = 400, description = "An id is not a ULID", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No session", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The role lacks console.catalog.manage", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 404, description = "The menu has no rule for that channel", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The catalog store is unreachable", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "menus",
)]
/// Removes a menu's rule for one channel.
pub(super) async fn admin_delete_price_rule<Cat, A, C>(
    State(state): State<CatalogState<Cat, A, C>>,
    headers: HeaderMap,
    Path((menu_id, sales_channel)): Path<(String, String)>,
    Query(query): Query<RegistryTenantQuery>,
) -> Response
where
    Cat: CatalogStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let context = match require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::ManageCatalog,
    )
    .await
    {
        Ok(context) => context,
        Err(denied) => return denied,
    };
    let (menu_id, tenant_id) =
        match parse_ulid_fields([("menu_id", &menu_id), ("tenant_id", &query.tenant_id)]) {
            Ok([menu_id, tenant_id]) => (MenuId::new(menu_id), TenantId::new(tenant_id)),
            Err(refusal) => return refusal,
        };
    match state
        .catalog
        .delete_price_rule(tenant_id, menu_id, &sales_channel)
        .await
    {
        Ok(true) => {
            audit_action(
                &state.audit,
                &state.clock,
                &context,
                Some(tenant_id),
                "menu_price_rule.remove",
                "menu",
                &menu_id.to_string(),
                None,
                Some(serde_json::json!({ "sales_channel": sales_channel })),
            )
            .await;
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(false) => not_found("price rule"),
        Err(error) => catalog_error_response(&error),
    }
}
