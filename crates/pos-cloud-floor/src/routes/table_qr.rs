// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `/admin/floor/qr`: a signed QR token for each active table (ADR-0072, ADR-0057).

use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use pos_cloud_api::console::require_permission;
use pos_proto::determinism::ClockSource;

use super::requests::FloorListQuery;
use super::{floor_error_response, floor_tenant_store};
use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::floorplan::TableStore;
use std::sync::Arc;

use crate::old_codes::OldAddresses;
use crate::qr::{TableTokenSecret, mint_store_ref, mint_table_token};
use crate::registry::EntityStatus;
use axum::Json;

// --- Table QR tokens (`/admin/floor/qr`, ADR-0072 + ADR-0057) -----------------------------------

/// The collaborators the table-QR route needs: the floor store to read a store's tables, the
/// admin/clock its session guard uses, and the signing secret the token is minted with.
#[derive(Clone)]
struct TableQrState<F, A, C> {
    floor: F,
    admin: A,
    clock: C,
    secret: TableTokenSecret,
    /// The guest page's own origin when the deployment set one (ADR-0283 decision 1).
    guest_origin: Option<String>,
    /// When each table's code was last opened at the old address (ADR-0332 decision 3).
    old_addresses: Arc<OldAddresses>,
}

/// One table's printable QR: its id, the label a host reads, and the signed token the guest's QR
/// carries. The token binds `(tenant, store, table)` — no personal data — and is the same value
/// `verify_table_token` checks on a guest order (ADR-0057).
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
struct TableQrEntry {
    table_id: String,
    label: String,
    token: String,
    /// When a guest last opened this table's code at the old address, `/qr/#t=…`, in the last 14
    /// days, as far as this replica has seen; absent otherwise. The code is then worth printing
    /// again (ADR-0332 decision 4).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    old_address_seen_time: Option<pos_proto::Timestamp>,
}

/// The store's table QR tokens, for the console's printable sheet.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
struct TableQrView {
    store_id: String,
    tokens: Vec<TableQrEntry>,
    /// The guest page's own origin (`https://order.example.com`) to print each code with, when the
    /// deployment serves the guest page on a host of its own (ADR-0283 decision 1); absent, the
    /// console prints its own origin.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    guest_origin: Option<String>,
    /// The store's guest address, `/qr/s/{store_ref}/`, which a code holds before `#t=<token>`; the
    /// cloud draws the menu into the page there (ADR-0330 decision 1).
    guest_path: String,
}

/// Builds the table-QR sub-router ([ADR-0072](../../../docs/adr/0072-floor-and-kitchen.md),
/// [ADR-0057](../../../docs/adr/0057-qr-ordering.md)).
///
/// One read, `GET /admin/floor/qr`, behind [`ConsolePermission::Read`]: mints the signed QR token for
/// each of a store's active tables so the console can print a QR sheet. Wired only when a table-token
/// secret is configured (the same gate the guest QR endpoint uses — a token no verifier would accept
/// is not worth minting). The token is not PII; it is the public value printed on the code.
pub fn table_qr_router<F, A, C>(
    floor: F,
    admin: A,
    clock: C,
    secret: TableTokenSecret,
    guest_origin: Option<String>,
) -> Router
where
    F: TableStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    table_qr_router_seeing(
        floor,
        admin,
        clock,
        secret,
        guest_origin,
        Arc::new(OldAddresses::default()),
    )
}

/// [`table_qr_router`] reading which codes were opened at the old address from `old_addresses`, the
/// record the guest menu read writes (ADR-0332 decision 3).
pub fn table_qr_router_seeing<F, A, C>(
    floor: F,
    admin: A,
    clock: C,
    secret: TableTokenSecret,
    guest_origin: Option<String>,
    old_addresses: Arc<OldAddresses>,
) -> Router
where
    F: TableStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/admin/floor/qr", get(admin_list_table_qr::<F, A, C>))
        .with_state(TableQrState {
            floor,
            admin,
            clock,
            secret,
            guest_origin,
            old_addresses,
        })
}

#[utoipa::path(
    get,
    path = "/admin/floor/qr",
    extensions(("x-permission" = json!("console.data.read"))),
    security(("session_cookie" = [])),
    params(
        ("tenant_id" = String, Query, description = "The store's tenant (a 26-character ULID)"),
        ("store_id" = String, Query, description = "The store (a 26-character ULID)"),
    ),
    responses(
        (status = 200, body = TableQrView, description = "`store_id` and `tokens`: for each active table, `table_id`, \
                                      `label`, and `token`, the signed value its printed QR code \
                                      carries, binding the tenant, store and table and no personal \
                                      data, and `old_address_seen_time` where a guest opened that \
                                      table's code at the old address `/qr/#t=…` in the last 14 days; \
                                      `guest_path`, the store's guest address a code holds before \
                                      `#t=<token>`; and `guest_origin` when the guest page has a host of its \
                                      own, which the code's address uses. Served only where a \
                                      table-token secret is configured"),
        (status = 400, description = "tenant_id or store_id is absent or not a ULID", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No session", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The role lacks console.data.read", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The floor store is unreachable", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "floor",
)]
/// Mints a signed QR token for each of a store's active tables (ADR-0072).
async fn admin_list_table_qr<F, A, C>(
    State(state): State<TableQrState<F, A, C>>,
    headers: HeaderMap,
    Query(query): Query<FloorListQuery>,
) -> Response
where
    F: TableStore + Clone + Send + Sync + 'static,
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
    let (tenant_id, store_id) = match floor_tenant_store(&query) {
        Ok(scope) => scope,
        Err(response) => return response,
    };
    let tables = match TableStore::list(&state.floor, tenant_id, store_id).await {
        Ok(tables) => tables,
        Err(error) => return floor_error_response(&error),
    };
    // Minting a QR token is a read of the floor, not a write to it, so the version each row was
    // read at (ADR-0094) is dropped rather than carried into the printable sheet.
    let now = state.clock.now();
    let tokens = tables
        .into_iter()
        .map(|table| table.record)
        .filter(|table| table.status == EntityStatus::Active)
        .map(|table| TableQrEntry {
            token: mint_table_token(&state.secret, tenant_id, store_id, table.table_id),
            old_address_seen_time: state.old_addresses.seen(
                tenant_id,
                store_id,
                table.table_id,
                now,
            ),
            table_id: table.table_id.to_string(),
            label: table.label,
        })
        .collect();
    (
        StatusCode::OK,
        Json(TableQrView {
            store_id: store_id.to_string(),
            tokens,
            guest_origin: state.guest_origin.clone(),
            guest_path: format!(
                "/qr/s/{}/",
                mint_store_ref(&state.secret, tenant_id, store_id)
            ),
        }),
    )
        .into_response()
}
