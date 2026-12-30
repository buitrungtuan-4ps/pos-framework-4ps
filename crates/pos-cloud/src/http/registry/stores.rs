// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `/admin/stores`: list, create and update a tenant's stores.

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use pos_cloud_api::console::{audit_action, mint_ulid, require_permission};
use pos_cloud_api::paged::{ListOrPage, PagedListQuery, paged_ok};
use pos_cloud_api::response::{parse_ulid_fields, ulid_refusal};
use pos_proto::determinism::ClockSource;
use pos_proto::ids::{StoreId, TenantId};

use super::{
    CreateStoreRequest, RegistryState, UpdateStoreRequest, registry_entropy_unavailable,
    registry_error_response,
};
use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::http::{
    Json, entity_status_refusal, if_match, not_found, parse_entity_status, parse_optional_ulid,
    version_mismatch, versioned_created, versioned_ok,
};
use crate::registry::{BrandId, EntityStatus, RegistryStore, StoreRecord};
use crate::starting_settings::NewStoreValues;
use crate::version::UpdateOutcome;
use crate::version::Versioned;

#[utoipa::path(
    get,
    path = "/admin/stores",
    extensions(("x-permission" = json!("console.data.read"))),
    security(("session_cookie" = [])),
    params(
        ("tenant_id" = String, Query, description = "The tenant whose stores to list (a 26-character ULID)"),
        ("limit" = Option<String>, Query, description = "How many stores, from 1 to 500. Absent, \
                                                        every store"),
        ("offset" = Option<String>, Query, description = "How many stores to skip. Needs `limit`"),
        ("q" = Option<String>, Query, description = "Only stores whose name holds this text, in \
                                                    any case. Needs `limit`"),
        ("sort" = Option<String>, Query, description = "`newest` (the default), `name`, `brand` or `status`. Needs `limit`"),
        ("order" = Option<String>, Query, description = "`asc` (the default) or `desc`. Needs `limit`"),
    ),
    responses(
        (status = 200, body = ListOrPage<Versioned<StoreRecord>>, description = "Without `limit`, every store as an array; with it, a page: \
                                      `items`, `total`, `limit` and `offset`. Each store has `store_id`, `tenant_id`, \
                                      `brand_id` (absent for a store under no brand), `name` and \
                                      `status`, each with its `etag`"),
        (status = 400, description = "tenant_id is absent or not a ULID, limit or offset is not an \
                                      integer in range, sort or order is not one listed, or one \
                                      of the four was sent without a limit", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.data.read", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The registry store failed", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "registry",
)]
/// A super-admin lists a tenant's stores, every one or a page of them.
pub(super) async fn admin_list_stores<Rg, A, C>(
    State(state): State<RegistryState<Rg, A, C>>,
    headers: HeaderMap,
    Query(query): Query<PagedListQuery>,
) -> Response
where
    Rg: RegistryStore + Clone + Send + Sync + 'static,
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
    let tenant_id = match parse_ulid_fields([("tenant_id", &query.tenant_id)]) {
        Ok([tenant_id]) => TenantId::new(tenant_id),
        Err(refusal) => return refusal,
    };
    let asked = match query.page() {
        Ok(asked) => asked,
        Err(refusal) => return refusal,
    };
    if let Some((page, filter)) = asked {
        return match state
            .registry
            .list_stores_page(tenant_id, page, &filter)
            .await
        {
            Ok(read) => paged_ok(read, page),
            Err(error) => registry_error_response(&error),
        };
    }
    match state.registry.list_stores(tenant_id).await {
        Ok(stores) => (StatusCode::OK, Json(stores)).into_response(),
        Err(error) => registry_error_response(&error),
    }
}

#[utoipa::path(
    post,
    path = "/admin/stores",
    extensions(("x-permission" = json!("console.stores.manage"))),
    security(("session_cookie" = [])),
    request_body(
        content = CreateStoreRequest, description = "The `tenant_id` the store belongs to, its `name`, and optionally the \
                       `brand_id` it trades under. The store is given the new-store values, as \
                       `POST /admin/settings/presets` gives them, so it starts checking each \
                       person's own permissions (ADR-0266)",
        content_type = "application/json",
    ),
    responses(
        (status = 201, body = Versioned<CreatedStore>, description = "Created, active, with the id minted here, and given the \
                                      new-store values. The body is the record with \
                                      `new_store_values` (the settings written and whether the \
                                      store was republished), and the ETag carries its version. \
                                      When the values could not be written the store is still \
                                      created, without `new_store_values`; \
                                      `POST /admin/settings/presets` gives them"),
        (status = 400, description = "tenant_id or brand_id is not a ULID", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.stores.manage", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The registry store or the entropy source is unavailable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "registry",
)]
/// A super-admin creates a store under a tenant, with an optional brand.
///
/// The store is given the new-store values (ADR-0266 decision 1), `permissions.enforced = true`
/// among them, so a store a script or a partner creates checks each person's permissions as one
/// the console creates does.
pub(super) async fn admin_create_store<Rg, A, C>(
    State(state): State<RegistryState<Rg, A, C>>,
    headers: HeaderMap,
    Json(request): Json<CreateStoreRequest>,
) -> Response
where
    Rg: RegistryStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let context = match require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::ManageStores,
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
    let Ok(brand_id) = parse_optional_ulid(request.brand_id.as_deref(), BrandId::new) else {
        return ulid_refusal(&["brand_id"]);
    };
    let Some(store_id) =
        mint_ulid(state.clock.now().as_milliseconds_since_epoch()).map(StoreId::new)
    else {
        return registry_entropy_unavailable();
    };
    let record = StoreRecord {
        store_id,
        tenant_id,
        brand_id,
        name: request.name,
        status: EntityStatus::Active,
    };
    match state.registry.create_store(&record).await {
        Ok(version) => {
            let after = serde_json::to_value(&record).ok();
            audit_action(
                &state.audit,
                &state.clock,
                &context,
                Some(tenant_id),
                "store.create",
                "store",
                &store_id.to_string(),
                None,
                after,
            )
            .await;
            let new_store_values = match state.starting_settings.give(tenant_id, store_id).await {
                Ok(given) => {
                    audit_action(
                        &state.audit,
                        &state.clock,
                        &context,
                        Some(tenant_id),
                        "setting.presets.apply",
                        "store",
                        &store_id.to_string(),
                        None,
                        Some(serde_json::json!({ "settings": given.applied })),
                    )
                    .await;
                    Some(given)
                }
                Err(error) => {
                    tracing::error!(%error, %store_id, "a new store was created without its new-store values");
                    None
                }
            };
            versioned_created(
                CreatedStore {
                    store: record,
                    new_store_values,
                },
                &version,
            )
        }
        Err(error) => registry_error_response(&error),
    }
}

/// What creating a store answers: the store, and the new-store values it was given.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
pub(crate) struct CreatedStore {
    /// The store, flattened so the wire shape is a store's with one more field.
    #[serde(flatten)]
    store: StoreRecord,
    /// The new-store values the store was given (ADR-0266 decision 1); absent when they could not
    /// be written, in which case `POST /admin/settings/presets` gives them.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    new_store_values: Option<NewStoreValues>,
}

#[utoipa::path(
    patch,
    path = "/admin/stores/{store_id}",
    extensions(("x-permission" = json!("console.stores.manage"))),
    security(("session_cookie" = [])),
    params(
        ("store_id" = String, Path, description = "The store (a 26-character ULID)"),
        ("If-Match" = String, Header, description = "The ETag the record was read at (ADR-0094). \
                                                     Required; a wildcard is refused"),
    ),
    request_body(
        content = UpdateStoreRequest, description = "The `tenant_id` that owns the store, and its `name`, `brand_id` (absent \
                       clears it) and `status` (`active` or `archived`) as they should now stand",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = Versioned<StoreRecord>, description = "Updated. The body is the record and the ETag carries its new \
                                      version. Archiving takes the staff out of the store's \
                                      configuration, so nobody signs in there; restoring publishes \
                                      the live staff list"),
        (status = 400, description = "store_id, tenant_id or brand_id is not a ULID, status is not \
                                      `active` or `archived`, or If-Match is absent, malformed, or a \
                                      wildcard", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.stores.manage", body = crate::openapi_admin::ErrorResponse),
        (status = 404, description = "The tenant has no store with that id", body = crate::openapi_admin::ErrorResponse),
        (status = 412, description = "The store changed since you read it: re-read it and try again", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The registry store failed", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "registry",
)]
/// A super-admin renames a store, (re)assigns or clears its brand, and/or sets its status. An archived
/// store's configuration names no staff, so nobody signs in at its tills, and restoring it publishes the
/// live staff list (ADR-0362, amendment 1).
pub(super) async fn admin_update_store<Rg, A, C>(
    State(state): State<RegistryState<Rg, A, C>>,
    headers: HeaderMap,
    Path(store_id): Path<String>,
    Json(request): Json<UpdateStoreRequest>,
) -> Response
where
    Rg: RegistryStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let context = match require_permission(
        &state.admin,
        &state.clock,
        &headers,
        ConsolePermission::ManageStores,
    )
    .await
    {
        Ok(context) => context,
        Err(denied) => return denied,
    };
    let (store_id, tenant_id) =
        match parse_ulid_fields([("store_id", &store_id), ("tenant_id", &request.tenant_id)]) {
            Ok([store_id, tenant_id]) => (StoreId::new(store_id), TenantId::new(tenant_id)),
            Err(refusal) => return refusal,
        };
    let Ok(brand_id) = parse_optional_ulid(request.brand_id.as_deref(), BrandId::new) else {
        return ulid_refusal(&["brand_id"]);
    };
    let Some(status) = parse_entity_status(&request.status) else {
        return entity_status_refusal();
    };
    let record = StoreRecord {
        store_id,
        tenant_id,
        brand_id,
        name: request.name,
        status,
    };
    let expected = match if_match(&headers) {
        Ok(expected) => expected,
        Err(refusal) => return refusal,
    };
    match state.registry.update_store(&record, &expected).await {
        Ok(UpdateOutcome::Updated(version)) => {
            // An archived store publishes nothing more, so its drafts go with it (ADR-0331
            // decision 7). The archive stands if this fails: a draft left behind is never published.
            if record.status == EntityStatus::Archived
                && let Err(error) = state.drafts.delete_store(tenant_id, store_id).await
            {
                tracing::warn!(%store_id, %error, "an archived store's config drafts were not deleted");
            }
            // Nobody works at an archived store, and a restored one gets its people back (ADR-0362,
            // amendment 1). A rename changes nothing here. The queue the write left has a failure.
            if !state.people.settle(tenant_id, store_id).await {
                tracing::warn!(%store_id, "a store's people were not published on its change; the republisher will");
            }
            let after = serde_json::to_value(&record).ok();
            audit_action(
                &state.audit,
                &state.clock,
                &context,
                Some(tenant_id),
                "store.update",
                "store",
                &store_id.to_string(),
                None,
                after,
            )
            .await;
            versioned_ok(record, &version)
        }
        Ok(UpdateOutcome::VersionMismatch) => version_mismatch(),
        Ok(UpdateOutcome::NotFound) => not_found("store"),
        Err(error) => registry_error_response(&error),
    }
}
