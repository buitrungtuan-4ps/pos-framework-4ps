// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `POST /admin/catalog/quote`: one line priced as a store would price it, from the menu as it is
//! authored now ([ADR-0292](../../../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)
//! decision 4).

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use pos_cloud_api::console::require_permission;
use pos_cloud_api::refusal::{FieldRefusal, enum_refusal};
use pos_cloud_api::response::{api_error_with_details, parse_ulid_fields, ulid_refusal};
use pos_cloud_config::publish::load_tree_for_write;
use pos_core::menu::{RepriceError, RequestedChoice, RequestedLine};
use pos_proto::determinism::ClockSource;
use pos_proto::enums::SalesChannel;
use pos_proto::ids::{MenuItemId, StoreId, TenantId};
use pos_proto::menu::{ModifierChoice, PriceListCode};
use pos_proto::money::{Money, Ratio};
use pos_proto::quantity::Quantity;
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::Open;
use pos_proto::{ErrorStatus, WireEnum};
use serde::{Deserialize, Serialize};

use super::price_rules::read_price_list;
use super::publish::menu_nodes;
use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::catalog::{CatalogStore, MenuId};
use crate::config_tree::ConfigTreeStore;
use crate::fees::SampleBillError;
use crate::quote::{LineQuote, quote_line};
use crate::routes::fees::facts_on_tree;

/// The most units one quoted line takes, as a sample bill's line.
const MOST_QUOTE_UNITS: i64 = 999;

/// The collaborators a quote needs: the catalog it compiles, the store's tree it reads the tax table
/// from, and the admin and clock of the session guard.
#[derive(Clone)]
pub(super) struct QuoteState<Cat, Cfg, A, C> {
    pub(super) catalog: Cat,
    pub(super) config_trees: Cfg,
    pub(super) admin: A,
    pub(super) clock: C,
}

/// Builds the quote sub-router. It writes nothing, so it records no audit entry.
pub(super) fn quote_router<Cat, Cfg, A, C>(
    catalog: Cat,
    config_trees: Cfg,
    admin: A,
    clock: C,
) -> Router
where
    Cat: CatalogStore + Clone + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    Router::new()
        .route(
            "/admin/catalog/quote",
            post(admin_quote_line::<Cat, Cfg, A, C>),
        )
        .route(
            "/admin/catalog/quote/drafts",
            post(super::quote_drafts::admin_quote_drafts::<Cat, Cfg, A, C>),
        )
        .with_state(QuoteState {
            catalog,
            config_trees,
            admin,
            clock,
        })
}

/// A `POST /admin/catalog/quote` body: the menu to compile, the store whose tax table applies, the
/// channel, and the line with its options as a tree, in the shape the edge's line routes take.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
struct QuoteLineRequest {
    tenant_id: String,
    store_id: String,
    /// The menu to compile, with the menus it inherits from.
    menu_id: String,
    /// A `SALES_CHANNEL_*` token; dine-in when absent.
    #[serde(default)]
    #[schema(value_type = Option<SalesChannel>, nullable = false)]
    sales_channel: Option<Open<SalesChannel>>,
    /// The price list a vendor's order names (ADR-0300): the line is priced from the list's
    /// catalog, or the channel's when the menu carries no such list. Absent for the channel's.
    #[serde(default)]
    #[schema(nullable = false)]
    price_list_code: Option<String>,
    menu_item_id: String,
    /// Whole units, 1 to 999; 1 when absent.
    #[serde(default = "one_unit")]
    quantity: i64,
    /// The options chosen, each under the line's item or an earlier choice (ADR-0291 decision 10).
    #[serde(default)]
    modifier_choices: Vec<QuoteChoiceRequest>,
}

const fn one_unit() -> i64 {
    1
}

/// One option chosen on the quoted line.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
struct QuoteChoiceRequest {
    /// The option's item.
    menu_item_id: String,
    /// How many, per one of what it is chosen for; 1 when absent.
    #[serde(default = "one_choice")]
    quantity: u16,
    /// The index, in the same list, of the earlier choice it is chosen for; absent for the line's
    /// own item.
    #[serde(default)]
    #[schema(nullable = false)]
    parent_index: Option<u16>,
}

const fn one_choice() -> u16 {
    1
}

/// The quoted line's price, broken down: the item's own price, what the options add, the unit
/// price and the line total, the tax class and rate it is taxed at, and each choice as the line
/// would record it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
struct LineQuoteView {
    menu_item_id: String,
    display_name: DisplayName,
    #[schema(value_type = SalesChannel)]
    sales_channel: &'static str,
    quantity: i64,
    /// The item's price for one on the channel: its typed or derived placement price.
    base_unit_price: Money,
    /// What the options add to one, by each group's pricing mode.
    options_unit_price: Money,
    unit_price: Money,
    line_total: Money,
    tax_class_id: String,
    tax_rate: Ratio,
    /// Each choice with its group and its own published price on the item it was chosen for. A
    /// group that charges less than the sum (`MAX`, `AVERAGE_ROUND_UP`) is already in
    /// `options_unit_price`; these prices are not a second total.
    modifier_choices: Vec<ModifierChoice>,
}

impl LineQuoteView {
    fn of(channel: SalesChannel, quantity: i64, quote: LineQuote) -> Self {
        let priced = quote.priced;
        Self {
            menu_item_id: priced.menu_item_id.to_string(),
            display_name: priced.display_name,
            sales_channel: channel.as_wire(),
            quantity,
            base_unit_price: quote.base_unit_price,
            options_unit_price: quote.options_unit_price,
            unit_price: priced.unit_price,
            line_total: priced.line_total,
            tax_class_id: priced.tax_class_id.to_string(),
            tax_rate: priced.tax_rate,
            modifier_choices: priced.modifier_choices,
        }
    }
}

#[utoipa::path(
    post,
    path = "/admin/catalog/quote",
    extensions(("x-permission" = json!("console.reports.revenue"))),
    security(("session_cookie" = [])),
    request_body(
        content = QuoteLineRequest, description = "The tenant, the store whose tax table applies, the menu to compile (with \
                       the menus it inherits from), the sales channel (dine-in when absent), the \
                       price list a vendor's order names (`price_list_code`, ADR-0300; the \
                       channel's prices when absent or not on the menu), the item, a quantity of 1 to 999 (1 when absent), and the options as a tree: \
                       each `menu_item_id`, `quantity` (1 when absent) and the `parent_index` of \
                       the earlier choice it is chosen for",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = LineQuoteView, description = "The line priced by the store's own function on the menu as \
                                      it is authored now and the store's published tax table: the \
                                      item's own price, what the options add, the unit price, the \
                                      line total, the tax class and rate, and each choice with its \
                                      group and published price. Advisory: nothing is written, and \
                                      the store's priced line is the record"),
        (status = 400, description = "An id is not a ULID, the channel is not one, or the quantity \
                                      is out of range", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No session", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The role lacks console.reports.revenue", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 422, description = "The menu does not compile; the store has no tax table \
                                      published (NOT_PUBLISHED); or the store would refuse the \
                                      line: not on the menu for the channel (NOT_ON_MENU), not \
                                      available (NOT_AVAILABLE), sold only as an option \
                                      (NOT_SOLD_ALONE), no tax rate (TAX_RATE_NOT_CONFIGURED), \
                                      an open-price item (OPEN_PRICE), or options that break a \
                                      group's rule or nest too deep (INVALID_CHOICES)", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The catalog store or the config tree is unreachable", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "menus",
)]
/// `POST /admin/catalog/quote` — prices one line as a store would, so the console shows a price
/// without its own copy of the arithmetic (ADR-0292 decision 4).
///
/// A read: it compiles the menu as a publish would ([`menu_nodes`]), puts it in the place of the
/// store's `menu` node, and prices the line with [`quote_line`], which calls `pos_core`'s
/// `reprice_line`. It writes and publishes nothing. Prices are T2, so it stands behind the
/// permission a menu's placements are read with.
async fn admin_quote_line<Cat, Cfg, A, C>(
    State(state): State<QuoteState<Cat, Cfg, A, C>>,
    headers: HeaderMap,
    Json(request): Json<QuoteLineRequest>,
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
    let read = match read_quote_request(&request) {
        Ok(read) => read,
        Err(refusal) => return refusal,
    };
    let nodes = match menu_nodes(&state.catalog, read.tenant_id, read.menu_id).await {
        Ok(nodes) => nodes,
        Err(refusal) => return refusal,
    };
    let loaded = match load_tree_for_write(&state.config_trees, read.tenant_id, read.store_id).await
    {
        Ok(loaded) => loaded,
        Err(refusal) => return refusal,
    };
    let facts = facts_on_tree(loaded.state.as_ref(), &nodes);
    match quote_line(&facts, read.channel, read.price_list.as_ref(), &read.line) {
        Ok(quote) => (
            StatusCode::OK,
            Json(LineQuoteView::of(read.channel, request.quantity, quote)),
        )
            .into_response(),
        Err(error) => quote_refusal(&error),
    }
}

/// What a quote reads from its request before it reads the catalog.
struct QuoteRequest {
    tenant_id: TenantId,
    store_id: StoreId,
    menu_id: MenuId,
    channel: SalesChannel,
    price_list: Option<PriceListCode>,
    line: RequestedLine,
}

/// The ids, the channel (dine-in when absent), the quantity and the choices' ids, refused in that
/// order.
#[expect(
    clippy::result_large_err,
    reason = "the Err is an axum Response by design — it is the refusal the caller returns"
)]
fn read_quote_request(request: &QuoteLineRequest) -> Result<QuoteRequest, Response> {
    let [tenant_id, store_id, menu_id, menu_item_id] = parse_ulid_fields([
        ("tenant_id", &request.tenant_id),
        ("store_id", &request.store_id),
        ("menu_id", &request.menu_id),
        ("menu_item_id", &request.menu_item_id),
    ])?;
    let channel = read_channel(request.sales_channel.as_ref())?;
    let price_list = read_price_list("price_list_code", request.price_list_code.as_deref())?;
    let out_of_range = || {
        FieldRefusal::new(
            "a quoted line has from 1 to 999 units",
            "quantity",
            "OUT_OF_RANGE",
        )
        .into_response()
    };
    if !(1..=MOST_QUOTE_UNITS).contains(&request.quantity) {
        return Err(out_of_range());
    }
    let quantity = Quantity::from_whole(request.quantity).map_err(|_overflow| out_of_range())?;
    let modifier_choices = request
        .modifier_choices
        .iter()
        .map(|choice| {
            let Ok(id) = choice.menu_item_id.trim().parse::<Ulid>() else {
                return Err(ulid_refusal(&["modifier_choices"]));
            };
            Ok(RequestedChoice {
                menu_item_id: MenuItemId::new(id),
                quantity: choice.quantity,
                parent_index: choice.parent_index,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(QuoteRequest {
        tenant_id: TenantId::new(tenant_id),
        store_id: StoreId::new(store_id),
        menu_id: MenuId::new(menu_id),
        channel,
        price_list,
        line: RequestedLine {
            menu_item_id: MenuItemId::new(menu_item_id),
            quantity,
            modifier_menu_item_ids: Vec::new(),
            quoted_unit_price: None,
            typed_unit_price: None,
            weight_source: None,
            modifier_choices,
        },
    })
}

/// The channel a quote is for: dine-in when absent, refused when unspecified.
#[expect(
    clippy::result_large_err,
    reason = "the Err is an axum Response by design — it is the refusal the caller returns"
)]
pub(super) fn read_channel(channel: Option<&Open<SalesChannel>>) -> Result<SalesChannel, Response> {
    match channel {
        None => Ok(SalesChannel::DineIn),
        Some(channel) if channel.is_unspecified() => Err(enum_refusal(
            "sales_channel",
            SalesChannel::ALL
                .iter()
                .filter(|channel| **channel != SalesChannel::Unspecified)
                .map(|channel| channel.as_wire()),
        )),
        Some(channel) => Ok(channel.known()),
    }
}

/// The field and the reason token a quote names for a line the store could not price: the reason
/// the store would give.
pub(super) const fn refusal_reason(error: &SampleBillError) -> (&'static str, &'static str) {
    match error {
        SampleBillError::NotPublished(_) => ("store_id", "NOT_PUBLISHED"),
        SampleBillError::Line(RepriceError::UnknownItem(_)) => ("menu_item_id", "NOT_ON_MENU"),
        SampleBillError::Line(RepriceError::Unavailable(_)) => ("menu_item_id", "NOT_AVAILABLE"),
        SampleBillError::Line(RepriceError::NotSoldAlone(_)) => ("menu_item_id", "NOT_SOLD_ALONE"),
        SampleBillError::Line(RepriceError::MissingRate { .. }) => {
            ("menu_item_id", "TAX_RATE_NOT_CONFIGURED")
        }
        SampleBillError::Line(RepriceError::OpenPriceOutOfRange { .. }) => {
            ("menu_item_id", "OPEN_PRICE")
        }
        SampleBillError::Line(RepriceError::Choices(_) | RepriceError::BelowZero) => {
            ("modifier_choices", "INVALID_CHOICES")
        }
        SampleBillError::Line(_) | SampleBillError::Assemble(_) => {
            ("menu_item_id", "INVALID_VALUE")
        }
    }
}

/// The `422` for a line the store could not price, naming what it lacks or why it refuses it.
pub(super) fn quote_refusal(error: &SampleBillError) -> Response {
    let (field, reason) = refusal_reason(error);
    api_error_with_details(
        ErrorStatus::Unprocessable,
        error.to_string(),
        &[(field, reason)],
    )
}
