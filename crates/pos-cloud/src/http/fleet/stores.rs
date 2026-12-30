// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `/admin/fleet` and `/admin/fleet/{store_id}`: a tenant's stores, and one store.

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use pos_cloud_api::console::require_permission;
use pos_cloud_api::paged::{ListOrPage, PagedListQuery, paged_ok};
use pos_cloud_api::paging::Page;
use pos_cloud_api::response::parse_ulid_fields;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::{StoreId, TenantId};

use super::views::FleetStoreView;
use super::{FleetState, RegionAcknowledgementView, fleet_error_response};
use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::config_tree::ConfigTreeStore;
use crate::fleet::FleetStore;
use crate::http::locale_node::published_country;
use crate::http::{Json, RegistryTenantQuery, not_found};
use crate::lease::{
    RegionAcknowledgementStore, RegionAgreement, region_agreement, standing_acknowledgement,
};

#[utoipa::path(
    get,
    path = "/admin/fleet",
    extensions(("x-permission" = json!("console.data.read"))),
    security(("session_cookie" = [])),
    params(
        ("tenant_id" = String, Query, description = "The tenant whose stores to list (a 26-character ULID)"),
        ("limit" = Option<String>, Query, description = "How many stores, from 1 to 500. Absent, \
                                                        every store"),
        ("offset" = Option<String>, Query, description = "How many stores to skip. Needs `limit`"),
        ("q" = Option<String>, Query, description = "Only stores whose name holds this text, in \
                                                    any case. Needs `limit`"),
        ("sort" = Option<String>, Query, description = "`newest` (the default), `name`, `last_seen`, `config`, \
                                                       `backlog`, `outbox`, `delivery`, `package`, `disk`, \
                                                       `installed`, `self_test` or `reported`. Needs `limit`"),
        ("order" = Option<String>, Query, description = "`asc` (the default) or `desc`. Needs `limit`"),
    ),
    responses(
        (status = 200, body = ListOrPage<FleetStoreView>, description = "Without `limit`, every store of the tenant as an array; with \
                                      it, a page: `items`, `total`, `limit` and `offset`. Each has its last contact, \
                                      `online` (derived at read time from the last contact), the \
                                      configuration version it holds against the one published and \
                                      `config_current`, the binary it runs and its last self-test, \
                                      its outbox depth, its print agents, its lease standing, and \
                                      where its edge runs. Instants are Unix milliseconds; a fact \
                                      the store never reported is `null`, never zero. The region \
                                      comparison is on the single-store read only"),
        (status = 400, description = "tenant_id is absent or not a ULID, limit or offset is not an \
                                      integer in range, sort or order is not one listed, or one \
                                      of the four was sent without a limit", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.data.read", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The fleet store is unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "fleet",
)]
/// A super-admin (any console role) lists a tenant's whole fleet, online/offline derived at read.
pub(super) async fn admin_list_fleet<F, A, C, Cfg, Ack>(
    State(state): State<FleetState<F, A, C, Cfg, Ack>>,
    headers: HeaderMap,
    Query(query): Query<PagedListQuery>,
) -> Response
where
    F: FleetStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
    Ack: RegionAcknowledgementStore + Clone + Send + Sync + 'static,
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
    let tenant = match parse_ulid_fields([("tenant_id", &query.tenant_id)]) {
        Ok([tenant]) => TenantId::new(tenant),
        Err(refusal) => return refusal,
    };
    let now_ms = state.clock.now().as_milliseconds_since_epoch();
    let asked = match query.page() {
        Ok(asked) => asked,
        Err(refusal) => return refusal,
    };
    if let Some((page, filter)) = asked {
        return match state.fleet.list_fleet_page(tenant, page, &filter).await {
            Ok(read) => paged_ok(
                Page::new(
                    read.items
                        .into_iter()
                        .map(|row| FleetStoreView::from_row(row, now_ms))
                        .collect(),
                    read.total,
                ),
                page,
            ),
            Err(error) => fleet_error_response(&error),
        };
    }
    match state.fleet.list_fleet(tenant).await {
        Ok(rows) => {
            let views: Vec<FleetStoreView> = rows
                .into_iter()
                .map(|row| FleetStoreView::from_row(row, now_ms))
                .collect();
            (StatusCode::OK, Json(views)).into_response()
        }
        Err(error) => fleet_error_response(&error),
    }
}

/// What `GET /admin/fleet/releases` answers.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
struct FleetReleasesView {
    /// Each release some store runs, with the stores that last reported it.
    releases: Vec<ReleaseStoresView>,
}

/// One release and the stores that run it.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
struct ReleaseStoresView {
    installed_version: String,
    store_ids: Vec<String>,
}

#[utoipa::path(
    get,
    path = "/admin/fleet/releases",
    extensions(("x-permission" = json!("console.data.read"))),
    security(("session_cookie" = [])),
    params(("tenant_id" = String, Query, description = "The tenant whose stores to read (a 26-character ULID)")),
    responses(
        (status = 200, body = FleetReleasesView, description = "Each release the tenant's stores last reported running, with the ids of those \
                                      stores: the fleet read's `installed_version` and nothing else of it. A \
                                      store that has reported none is under no release"),
        (status = 400, description = "tenant_id is absent or not a ULID", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.data.read", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The fleet store is unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "fleet",
)]
/// `GET /admin/fleet/releases` — the release each store runs, for a screen that asks a whole chain that
/// and nothing else.
pub(super) async fn admin_fleet_releases<F, A, C, Cfg, Ack>(
    State(state): State<FleetState<F, A, C, Cfg, Ack>>,
    headers: HeaderMap,
    Query(query): Query<RegistryTenantQuery>,
) -> Result<Response, Response>
where
    F: FleetStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
    Ack: RegionAcknowledgementStore + Clone + Send + Sync + 'static,
{
    require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::Read,
    )
    .await?;
    let [tenant] = parse_ulid_fields([("tenant_id", &query.tenant_id)])?;
    let reported = state
        .fleet
        .reported_releases(TenantId::new(tenant))
        .await
        .map_err(|error| fleet_error_response(&error))?;
    let mut by_release: std::collections::BTreeMap<String, Vec<String>> =
        std::collections::BTreeMap::new();
    for (store, release) in reported {
        by_release
            .entry(release)
            .or_default()
            .push(store.to_string());
    }
    let releases = by_release
        .into_iter()
        .map(|(installed_version, store_ids)| ReleaseStoresView {
            installed_version,
            store_ids,
        })
        .collect();
    Ok(Json(FleetReleasesView { releases }).into_response())
}

#[utoipa::path(
    get,
    path = "/admin/fleet/{store_id}",
    extensions(("x-permission" = json!("console.data.read"))),
    security(("session_cookie" = [])),
    params(
        ("store_id" = String, Path, description = "The store (a 26-character ULID)"),
        ("tenant_id" = String, Query, description = "The store's tenant (a 26-character ULID)"),
    ),
    responses(
        (status = 200, body = FleetStoreView, description = "The store as the fleet list shows it, plus the region \
                                      comparison (ADR-0114): `profile_country`, the country its \
                                      configuration publishes; `region_agreement`, `agrees`, \
                                      `differs` or `country-not-recorded`; and \
                                      `region_acknowledgement`, the recorded answer to a difference, \
                                      if one stands. If the store's configuration cannot be read, \
                                      the comparison degrades to no country rather than failing the \
                                      read"),
        (status = 400, description = "tenant_id or store_id is absent or not a ULID", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.data.read", body = crate::openapi_admin::ErrorResponse),
        (status = 404, description = "The tenant has no such store", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The fleet store is unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "fleet",
)]
/// A super-admin (any console role) reads one store's fleet detail; `404` if the tenant has no such
/// store.
pub(super) async fn admin_fleet_store<F, A, C, Cfg, Ack>(
    State(state): State<FleetState<F, A, C, Cfg, Ack>>,
    headers: HeaderMap,
    Path(store_id): Path<String>,
    Query(query): Query<RegistryTenantQuery>,
) -> Response
where
    F: FleetStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
    Ack: RegionAcknowledgementStore + Clone + Send + Sync + 'static,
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
    let (tenant, store) =
        match parse_ulid_fields([("tenant_id", &query.tenant_id), ("store_id", &store_id)]) {
            Ok([tenant, store]) => (TenantId::new(tenant), StoreId::new(store)),
            Err(refusal) => return refusal,
        };
    let now_ms = state.clock.now().as_milliseconds_since_epoch();
    let row = match state.fleet.store_detail(tenant, store).await {
        Ok(Some(row)) => row,
        Ok(None) => return not_found("store"),
        Err(error) => return fleet_error_response(&error),
    };
    // The country this store publishes, for the one comparison ADR-0114 asks for. One `load` for
    // the one store already named — the read this route performs anyway is a single row, so this
    // is bounded work, unlike the same comparison on the listing.
    //
    // A config-tree failure is **not** an error here. This read's job is to report a store's
    // health, and failing the whole page because a second store's configuration could not be read
    // would take the console away from an operator mid-incident. It degrades to "no country", which
    // renders as `country-not-recorded` — visibly not an answer, never as agreement.
    let profile_country = match state.config_trees.load(tenant, store).await {
        Ok(tree) => tree.and_then(|tree| published_country(&tree.record)),
        Err(error) => {
            tracing::warn!(%error, "a store's country could not be read for its region comparison");
            None
        }
    };
    let agreement = region_agreement(row.region.as_ref(), profile_country);
    // The answer, if somebody has given one for *this* difference. A read failure degrades the same
    // way the tree's does and for the same reason — a store that has been answered showing as
    // unanswered is a warning too many, which is the safe direction to fail in.
    let recorded = match state.acknowledgements.current(tenant, store).await {
        Ok(recorded) => recorded,
        Err(error) => {
            tracing::warn!(%error, "a store's region acknowledgement could not be read");
            None
        }
    };
    let standing =
        standing_acknowledgement(recorded.as_ref(), row.region.as_ref(), profile_country).map(
            |acknowledgement| RegionAcknowledgementView {
                profile_country: acknowledgement.profile_country().as_str().to_owned(),
                region_country: acknowledgement.region_country().as_str().to_owned(),
                reason: acknowledgement.reason().to_owned(),
                acknowledged_at_ms: acknowledgement
                    .acknowledged_at()
                    .as_milliseconds_since_epoch(),
            },
        );
    let mut view = FleetStoreView::from_row(row, now_ms);
    view.profile_country = profile_country.map(|country| country.as_str().to_owned());
    view.region_agreement = agreement.map(RegionAgreement::as_wire);
    view.region_acknowledgement = standing;
    (StatusCode::OK, Json(view)).into_response()
}
