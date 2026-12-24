// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `POST /admin/catalog/quote/drafts`: many items priced at once, with an option group or a channel
//! price rule that is being edited and not yet saved, as a store would price them
//! ([ADR-0292](../../../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)
//! decision 4).
//!
//! The console's editors show "Large = item + 15 % → 46,000 ₫" while the operator types, and the
//! channel-prices preview lists every item of a menu. Both ask here, in one call, instead of keeping
//! their own copy of the arithmetic. The draft goes through the write's own checks, then takes the
//! place of the stored record in the tenant's authoring model, the menu is compiled as a publish
//! would, and each line is priced by `pos_core`. Nothing is stored, published or audited.

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use pos_cloud_api::console::{mint_ulid, require_permission};
use pos_cloud_api::refusal::{FieldRefusal, not_found, unprocessable_violations};
use pos_cloud_api::response::{api_error, parse_ulid_fields, service_unavailable, ulid_refusal};
use pos_cloud_config::publish::load_tree_for_write;
use pos_core::menu::{RequestedChoice, RequestedLine, offered_option};
use pos_proto::determinism::ClockSource;
use pos_proto::enums::SalesChannel;
use pos_proto::ids::{MenuItemId, ModifierGroupId, StoreId, TenantId};
use pos_proto::menu::PriceListCode;
use pos_proto::money::{Money, Ratio};
use pos_proto::quantity::Quantity;
use pos_proto::wire_enum::Open;
use pos_proto::{ErrorStatus, WireEnum};
use serde::{Deserialize, Serialize};

use super::catalog_entropy_unavailable;
use super::items::parse_item_id_list;
use super::modifier_group_fields::link_refusal;
use super::price_rules::{PutPriceRuleRequest, channel, read_price_list, rule_violations};
use super::publish::MenuInputs;
use super::quote::{QuoteState, quote_refusal, read_channel, refusal_reason};
use super::requests::CreateModifierGroupRequest;
use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::catalog::{CatalogStore, MenuId, MenuPriceRule, ModifierGroup};
use crate::config_tree::ConfigTreeStore;
use crate::fees::{SampleBillError, StoreFacts};
use crate::quote::quote_line;
use crate::registry::EntityStatus;
use crate::routes::fees::facts_on_tree;

/// The most items one preview prices: a menu's worth for the channel-prices list, and an explicit
/// bound on what one request can ask the cloud to compile and price.
const MOST_PREVIEW_ITEMS: usize = 200;

/// The most lines one preview prices: each item once, and once more per option of the draft group.
const MOST_PREVIEW_LINES: usize = 5_000;

/// A `POST /admin/catalog/quote/drafts` body.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub(super) struct QuoteDraftsRequest {
    tenant_id: String,
    /// The store whose tax table applies.
    store_id: String,
    /// The menu to compile, with the menus it inherits from.
    menu_id: String,
    /// A `SALES_CHANNEL_*` token; dine-in when absent.
    #[serde(default)]
    #[schema(value_type = Option<SalesChannel>, nullable = false)]
    sales_channel: Option<Open<SalesChannel>>,
    /// The price list to price the items on under the channel (ADR-0300); the channel's prices
    /// when absent or not on the menu.
    #[serde(default)]
    #[schema(nullable = false)]
    price_list_code: Option<String>,
    /// The items to price, 1 to 200.
    menu_item_ids: Vec<String>,
    /// An option group as the editor would save it, in place of the stored one.
    #[serde(default)]
    #[schema(nullable = false)]
    draft_modifier_group: Option<DraftModifierGroup>,
    /// A channel price rule as the editor would save it on `menu_id`, in place of the stored one.
    #[serde(default)]
    #[schema(nullable = false)]
    draft_price_rule: Option<DraftPriceRule>,
}

/// An option group being edited.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
struct DraftModifierGroup {
    /// The group it replaces; absent for a group not created yet.
    #[serde(default)]
    #[schema(nullable = false)]
    modifier_group_id: Option<String>,
    /// The body `POST /admin/catalog/modifier-groups` takes; its `tenant_id` is the request's.
    group: CreateModifierGroupRequest,
}

/// A channel price rule being edited.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
struct DraftPriceRule {
    /// The channel it derives, a `SALES_CHANNEL_*` token.
    sales_channel: String,
    /// The body `PUT /admin/catalog/menus/{menu_id}/price-rules/{sales_channel}` takes; its
    /// `tenant_id` is the request's.
    rule: PutPriceRuleRequest,
}

/// The items priced with the drafts in place.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
struct DraftsQuoteView {
    #[schema(value_type = SalesChannel)]
    sales_channel: &'static str,
    /// One per item asked for, in the order asked.
    items: Vec<ItemPreviewView>,
}

/// One item as the store would sell it with the drafts in place.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
struct ItemPreviewView {
    menu_item_id: String,
    /// The item's own price for one on the channel (typed or derived); absent when the channel
    /// does not sell it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    base_unit_price: Option<Money>,
    /// One of the item with no options, priced as the store prices it.
    line: LinePreviewView,
    /// Each option of the draft group as this item offers it; empty without a draft group.
    options: Vec<OptionPreviewView>,
}

/// One option of the draft group on one item.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
struct OptionPreviewView {
    menu_item_id: String,
    /// The price of one on this item, with the item's own overrides; absent when the item does not
    /// offer it on the channel.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    price: Option<Money>,
    /// One of the item with this one option chosen, priced as the store prices it.
    line: LinePreviewView,
}

/// A line as the store would price it, or the reason it would refuse it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
struct LinePreviewView {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    unit_price: Option<Money>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    line_total: Option<Money>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    tax_rate: Option<Ratio>,
    /// Why the store would refuse the line: a quote's `422` reason (`NOT_ON_MENU`,
    /// `NOT_AVAILABLE`, `NOT_SOLD_ALONE`, `TAX_RATE_NOT_CONFIGURED`, `OPEN_PRICE`,
    /// `INVALID_CHOICES`), or `NOT_OFFERED` for an option the item does not offer. A required
    /// group left empty refuses a line with `INVALID_CHOICES`, as at the store.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    refusal_reason: Option<&'static str>,
}

impl LinePreviewView {
    fn of(priced: Result<crate::quote::LineQuote, SampleBillError>) -> Self {
        match priced {
            Ok(quote) => Self {
                unit_price: Some(quote.priced.unit_price),
                line_total: Some(quote.priced.line_total),
                tax_rate: Some(quote.priced.tax_rate),
                refusal_reason: None,
            },
            Err(error) => Self::refused(refusal_reason(&error).1),
        }
    }

    const fn refused(reason: &'static str) -> Self {
        Self {
            unit_price: None,
            line_total: None,
            tax_rate: None,
            refusal_reason: Some(reason),
        }
    }
}

#[utoipa::path(
    post,
    path = "/admin/catalog/quote/drafts",
    extensions(("x-permission" = json!("console.reports.revenue"))),
    security(("session_cookie" = [])),
    request_body(
        content = QuoteDraftsRequest, description = "The tenant, the store whose tax table applies, the menu to compile, the \
                       sales channel (dine-in when absent), 1 to 200 `menu_item_ids`, and \
                       optionally `draft_modifier_group` (the group as `POST \
                       /admin/catalog/modifier-groups` takes it, with the `modifier_group_id` it \
                       replaces, absent for a new group) and `draft_price_rule` (the channel it \
                       derives and the rule as its `PUT` takes it, on `menu_id`)",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = DraftsQuoteView, description = "Each item asked for, in order, priced by the store's own \
                                      function on the menu as authored with the drafts in place: \
                                      its own price on the channel, one of it with no options, and \
                                      for each option of the draft group its price on that item \
                                      and one of the item with that option. A line the store \
                                      would refuse carries the reason instead. Nothing is stored, \
                                      published or audited"),
        (status = 400, description = "An id is not a ULID, a channel is not one, a draft's \
                                      tenant_id is not the request's, or there are no items, more \
                                      than 200, or more than 5,000 lines", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No session", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The role lacks console.reports.revenue", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 404, description = "The draft names a modifier group the tenant does not have", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 422, description = "A draft is refused as its write would refuse it; the menu \
                                      does not compile with it; or the store has no tax table \
                                      published (NOT_PUBLISHED)", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The catalog store, the config tree or the entropy source is \
                                      unavailable", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "menus",
)]
/// `POST /admin/catalog/quote/drafts` — prices many items at once with an unsaved option group or
/// price rule in place, so the console's editors preview through `pos_core` and keep no copy of the
/// arithmetic (ADR-0292 decision 4).
pub(super) async fn admin_quote_drafts<Cat, Cfg, A, C>(
    State(state): State<QuoteState<Cat, Cfg, A, C>>,
    headers: HeaderMap,
    Json(request): Json<QuoteDraftsRequest>,
) -> Response
where
    Cat: CatalogStore + Clone + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    if let Err(denied) = require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::ReadRevenue,
    )
    .await
    {
        return denied;
    }
    let read = match read_drafts_request(&request) {
        Ok(read) => read,
        Err(refusal) => return refusal,
    };
    let mut inputs = match MenuInputs::load(&state.catalog, read.tenant_id).await {
        Ok(inputs) => inputs,
        Err(refusal) => return refusal,
    };
    let option_ids = match &request.draft_modifier_group {
        None => Vec::new(),
        Some(draft) => match draft_group(&state.clock, &inputs, read.tenant_id, draft) {
            Ok(group) => {
                let options = group.member_item_ids.clone();
                inputs
                    .groups
                    .retain(|held| held.modifier_group_id != group.modifier_group_id);
                inputs.groups.push(group);
                options
            }
            Err(refusal) => return refusal,
        },
    };
    if let Some(draft) = &request.draft_price_rule
        && let Err(refusal) = put_draft_rule(&mut inputs, &read, draft)
    {
        return refusal;
    }
    let lines = read
        .menu_item_ids
        .len()
        .saturating_mul(option_ids.len().saturating_add(1));
    if lines > MOST_PREVIEW_LINES {
        return FieldRefusal::new(
            "a preview prices at most 5000 lines: each item, and each item once per option",
            "menu_item_ids",
            "OUT_OF_RANGE",
        )
        .into_response();
    }
    let book = match inputs.compile(read.menu_id) {
        Ok(book) => book,
        Err(refusal) => return refusal,
    };
    let Ok(book_value) = serde_json::to_value(&book) else {
        tracing::error!("could not serialise a compiled menu book for a preview");
        return service_unavailable("catalog");
    };
    let loaded = match load_tree_for_write(&state.config_trees, read.tenant_id, read.store_id).await
    {
        Ok(loaded) => loaded,
        Err(refusal) => return refusal,
    };
    let facts = facts_on_tree(loaded.state.as_ref(), &[("menu".to_owned(), book_value)]);
    if facts.tax_rates.is_none() {
        return quote_refusal(&SampleBillError::NotPublished("tax"));
    }
    let items = read
        .menu_item_ids
        .iter()
        .map(|item| {
            item_preview(
                &facts,
                (read.channel, read.price_list.as_ref()),
                *item,
                &option_ids,
            )
        })
        .collect();
    (
        StatusCode::OK,
        Json(DraftsQuoteView {
            sales_channel: read.channel.as_wire(),
            items,
        }),
    )
        .into_response()
}

/// What a preview reads from its request before it reads the catalog.
struct DraftsRequest {
    tenant_id: TenantId,
    store_id: StoreId,
    menu_id: MenuId,
    channel: SalesChannel,
    price_list: Option<PriceListCode>,
    menu_item_ids: Vec<MenuItemId>,
}

#[expect(
    clippy::result_large_err,
    reason = "the Err is an axum Response by design — it is the refusal the caller returns"
)]
fn read_drafts_request(request: &QuoteDraftsRequest) -> Result<DraftsRequest, Response> {
    let [tenant_id, store_id, menu_id] = parse_ulid_fields([
        ("tenant_id", &request.tenant_id),
        ("store_id", &request.store_id),
        ("menu_id", &request.menu_id),
    ])?;
    let channel = read_channel(request.sales_channel.as_ref())?;
    let price_list = read_price_list("price_list_code", request.price_list_code.as_deref())?;
    if request.menu_item_ids.is_empty() || request.menu_item_ids.len() > MOST_PREVIEW_ITEMS {
        return Err(FieldRefusal::new(
            "a preview prices from 1 to 200 items",
            "menu_item_ids",
            "OUT_OF_RANGE",
        )
        .into_response());
    }
    let Ok(menu_item_ids) = parse_item_id_list(&request.menu_item_ids) else {
        return Err(ulid_refusal(&["menu_item_ids"]));
    };
    Ok(DraftsRequest {
        tenant_id: TenantId::new(tenant_id),
        store_id: StoreId::new(store_id),
        menu_id: MenuId::new(menu_id),
        channel,
        price_list,
        menu_item_ids,
    })
}

/// The `400` for a draft whose `tenant_id` is not the request's.
fn other_tenant(field: &'static str) -> Response {
    FieldRefusal::new(
        "a draft's tenant_id must be the request's",
        field,
        "INVALID_VALUE",
    )
    .into_response()
}

/// The draft group as its write would store it, checked by the write's own rules beside the
/// tenant's other groups. A draft that names a stored group keeps what it leaves out, as an update
/// does.
#[expect(
    clippy::result_large_err,
    reason = "the Err is an axum Response by design — it is the refusal the caller returns"
)]
fn draft_group<C: ClockSource>(
    clock: &C,
    inputs: &MenuInputs,
    tenant_id: TenantId,
    draft: &DraftModifierGroup,
) -> Result<ModifierGroup, Response> {
    let body = &draft.group;
    let [draft_tenant] =
        parse_ulid_fields([("draft_modifier_group.group.tenant_id", &body.tenant_id)])?;
    if TenantId::new(draft_tenant) != tenant_id {
        return Err(other_tenant("draft_modifier_group.group.tenant_id"));
    }
    let Ok(member_item_ids) = parse_item_id_list(&body.member_item_ids) else {
        return Err(ulid_refusal(&[
            "draft_modifier_group.group.member_item_ids",
        ]));
    };
    let Ok(attached_item_ids) = parse_item_id_list(&body.attached_item_ids) else {
        return Err(ulid_refusal(&[
            "draft_modifier_group.group.attached_item_ids",
        ]));
    };
    let (modifier_group_id, stored) = if let Some(text) = draft.modifier_group_id.as_deref() {
        let [id] = parse_ulid_fields([("draft_modifier_group.modifier_group_id", text)])?;
        let id = ModifierGroupId::new(id);
        let stored = inputs
            .groups
            .iter()
            .find(|group| group.modifier_group_id == id)
            .ok_or_else(|| not_found("modifier group"))?;
        (id, Some(stored))
    } else {
        let id = mint_ulid(clock.now().as_milliseconds_since_epoch())
            .map(ModifierGroupId::new)
            .ok_or_else(catalog_entropy_unavailable)?;
        (id, None)
    };
    let mut record = ModifierGroup::legacy(
        modifier_group_id,
        tenant_id,
        body.name.clone(),
        (body.min_select, body.max_select),
        member_item_ids,
        attached_item_ids,
        stored.map_or(EntityStatus::Active, |group| group.status),
    );
    body.clone().link_fields().apply(&mut record, stored);
    if let Some(refusal) = link_refusal(&inputs.groups, &record) {
        return Err(refusal);
    }
    Ok(record)
}

/// The draft rule on `menu_id` as its write would store it, checked by the write's own rules
/// beside the tenant's other rules.
#[expect(
    clippy::result_large_err,
    reason = "the Err is an axum Response by design — it is the refusal the caller returns"
)]
fn draft_rule(
    inputs: &MenuInputs,
    tenant_id: TenantId,
    menu_id: MenuId,
    draft: &DraftPriceRule,
) -> Result<MenuPriceRule, Response> {
    let [draft_tenant] =
        parse_ulid_fields([("draft_price_rule.rule.tenant_id", &draft.rule.tenant_id)])?;
    if TenantId::new(draft_tenant) != tenant_id {
        return Err(other_tenant("draft_price_rule.rule.tenant_id"));
    }
    let (Some(derived), Some(base)) = (
        channel(&draft.sales_channel),
        channel(&draft.rule.base_sales_channel),
    ) else {
        return Err(api_error(
            ErrorStatus::InvalidArgument,
            "draft_price_rule.sales_channel and base_sales_channel must be SALES_CHANNEL_* tokens",
        ));
    };
    let price_list_code = read_price_list(
        "draft_price_rule.rule.price_list_code",
        draft.rule.price_list_code.as_deref(),
    )?;
    let rule = MenuPriceRule {
        tenant_id,
        menu_id,
        sales_channel: derived,
        price_list_code,
        base_sales_channel: base,
        adjust_mode: Open::parse(&draft.rule.adjust_mode),
        amount: draft.rule.amount,
        bps: draft.rule.bps,
        rounding_step: draft.rule.rounding_step,
    };
    let violations = rule_violations(&rule, &inputs.rules);
    if !violations.is_empty() {
        return Err(unprocessable_violations(&violations));
    }
    Ok(rule)
}

/// `draft` checked and put in the place of the stored rule with its key.
#[expect(
    clippy::result_large_err,
    reason = "the Err is an axum Response by design — it is the refusal the caller returns"
)]
fn put_draft_rule(
    inputs: &mut MenuInputs,
    read: &DraftsRequest,
    draft: &DraftPriceRule,
) -> Result<(), Response> {
    let rule = draft_rule(inputs, read.tenant_id, read.menu_id, draft)?;
    inputs.rules.retain(|held| !held.same_key(&rule));
    inputs.rules.push(rule);
    Ok(())
}

/// One of `item` as a line, with no options and with each of `option_ids` alone.
fn item_preview(
    facts: &StoreFacts,
    (channel, price_list): (SalesChannel, Option<&PriceListCode>),
    item: MenuItemId,
    option_ids: &[MenuItemId],
) -> ItemPreviewView {
    let catalog = facts
        .menu
        .as_ref()
        .map(|menu| menu.catalog_for_price_list(channel, price_list));
    let line = |modifier_choices: Vec<RequestedChoice>| RequestedLine {
        menu_item_id: item,
        quantity: Quantity::ONE,
        modifier_menu_item_ids: Vec::new(),
        quoted_unit_price: None,
        typed_unit_price: None,
        weight_source: None,
        modifier_choices,
    };
    let options = option_ids
        .iter()
        .map(|option| {
            let offered = catalog.and_then(|catalog| offered_option(catalog, item, *option));
            OptionPreviewView {
                menu_item_id: option.to_string(),
                price: offered.map(|offered| offered.price),
                line: if offered.is_some() {
                    LinePreviewView::of(quote_line(
                        facts,
                        channel,
                        price_list,
                        &line(vec![RequestedChoice {
                            menu_item_id: *option,
                            quantity: 1,
                            parent_index: None,
                        }]),
                    ))
                } else {
                    LinePreviewView::refused("NOT_OFFERED")
                },
            }
        })
        .collect();
    ItemPreviewView {
        menu_item_id: item.to_string(),
        base_unit_price: catalog
            .and_then(|catalog| catalog.get(item))
            .map(|entry| entry.unit_price),
        line: LinePreviewView::of(quote_line(facts, channel, price_list, &line(Vec::new()))),
        options,
    }
}
