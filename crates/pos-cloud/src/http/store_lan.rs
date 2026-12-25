// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store-LAN CA's routes
//! ([ADR-0281](../../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)):
//!
//! - `GET /admin/store-lan-tls`: the deployment's root fingerprint, and for each of a tenant's stores
//!   its `store_lan_tls` mode, its intermediate's expiry and how many devices its heartbeat says
//!   use HTTP and HTTPS, for the POS Console (decisions 3 and 5).
//! - `POST /sync/stores/{store_id}/store-lan-intermediate`: a store server asks for a new
//!   intermediate for its public key, which it does when 60 days remain or when it has none
//!   (decision 2). Only the store's own device credential may ask.
//!
//! The router has its own state, so `CloudApp` does not grow. A cloud that cannot seal a root (no
//! environment key) answers the console with no root, and a store's request with `503`: the store
//! keeps serving HTTP.

use core::future::Future;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use pos_cloud_api::auth::apikey::{ApiKeyStore, CredentialKind, Scope, parse};
use pos_cloud_api::auth::bearer::{authenticate, require_scope, require_store};
use pos_cloud_api::console::require_permission;
use pos_cloud_api::response::{api_error, api_error_with_details, parse_ulid_fields};
use pos_proto::ErrorStatus;
use pos_proto::WireEnum as _;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::store_lan::{PublishedStoreLanTls, StoreLanGrant, StoreLanTlsMode};
use serde::Deserialize;

use crate::auth::admin::AdminStore;
use crate::auth::console_rbac::ConsolePermission;
use crate::config_tree::ConfigTreeStore;
use crate::http::Json;
use crate::registry::RegistryStore;
use crate::settings::SettingsStore;
use crate::store_groups::StoreGroupStore;
use crate::store_lan_ca::authority::{StoreLanCa, fingerprint_sha256};
use crate::store_lan_ca::fingerprint;
use pos_cloud_config::route::TenantLayout;
use store_postgres::StoreLanDeviceRow;

/// Where the console's store list reads how many devices each store's heartbeat said use HTTP
/// and HTTPS (ADR-0281 decision 5, migration 0113).
pub trait StoreLanDevices: Send + Sync {
    /// The counts of every store of the tenant that has reported them.
    fn store_lan_devices(
        &self,
        tenant_id: TenantId,
    ) -> impl Future<Output = Result<Vec<StoreLanDeviceRow>, String>> + Send;
}

impl StoreLanDevices for store_postgres::PostgresConfigTrees {
    async fn store_lan_devices(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<StoreLanDeviceRow>, String> {
        Self::store_lan_devices(self, tenant_id)
            .await
            .map_err(|error| error.to_string())
    }
}

/// The routes' state: the CA when the cloud has one, and what the guards and the store list read.
#[derive(Clone)]
pub(crate) struct StoreLanState<K, St, Rg, Grp, Cfg, A, C, D> {
    ca: Option<Arc<dyn StoreLanCa>>,
    devices: D,
    api_keys: K,
    settings: St,
    registry: Rg,
    groups: Grp,
    config_trees: Cfg,
    admin: A,
    clock: C,
}

/// The extracted state both routes take.
type LanState<K, St, Rg, Grp, Cfg, A, C, D> = State<StoreLanState<K, St, Rg, Grp, Cfg, A, C, D>>;

/// `GET /admin/store-lan-tls` and `POST /sync/stores/{store_id}/store-lan-intermediate`, over `ca`
/// (`None` for a cloud with no environment key).
pub fn store_lan_router<K, St, Rg, Grp, Cfg, A, C, D>(
    (ca, devices): (Option<Arc<dyn StoreLanCa>>, D),
    api_keys: K,
    settings: St,
    registry: Rg,
    (groups, config_trees): (Grp, Cfg),
    admin: A,
    clock: C,
) -> Router
where
    K: ApiKeyStore + Clone + Send + Sync + 'static,
    St: SettingsStore + Clone + Send + Sync + 'static,
    Rg: RegistryStore + Clone + Send + Sync + 'static,
    Grp: StoreGroupStore + Clone + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    D: StoreLanDevices + Clone + 'static,
{
    Router::new()
        .route(
            "/admin/store-lan-tls",
            get(admin_store_lan_tls::<K, St, Rg, Grp, Cfg, A, C, D>),
        )
        .route(
            "/sync/stores/{store_id}/store-lan-intermediate",
            post(renew_store_lan_intermediate::<K, St, Rg, Grp, Cfg, A, C, D>),
        )
        .with_state(StoreLanState {
            ca,
            devices,
            api_keys,
            settings,
            registry,
            groups,
            config_trees,
            admin,
            clock,
        })
}

/// Which tenant's stores to list.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub(crate) struct StoreLanQuery {
    /// The tenant (a 26-character ULID).
    tenant_id: String,
}

/// The deployment's store-LAN root, as the console shows it. Public facts only.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub(crate) struct StoreLanRootView {
    /// The first 16 bytes of the root's SHA-256, eight groups of four upper-case hexadecimal
    /// digits: what a person compares with the till's pairing screen.
    fingerprint: String,
    /// The root's whole SHA-256, upper-case hexadecimal pairs joined by colons.
    fingerprint_sha256: String,
    /// When the root was made, Unix milliseconds.
    created_time: i64,
    /// When the root stops being valid, Unix milliseconds.
    not_after_time: i64,
}

/// One store's HTTPS standing.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub(crate) struct StoreLanTlsStoreView {
    /// The store.
    store_id: String,
    /// The `store_lan_tls` mode the store's settings resolve to; `STORE_LAN_TLS_MODE_OFF` when
    /// nothing sets it.
    #[schema(value_type = String, example = "STORE_LAN_TLS_MODE_OFF")]
    mode: &'static str,
    /// When the store server's intermediate stops being valid, Unix milliseconds; `null` while it
    /// has none.
    #[schema(required = true)]
    intermediate_expiry_time: Option<i64>,
    /// How many of the store's paired devices last connected over HTTP, within the last day, as its
    /// heartbeat reports. `0` until the store reports it.
    http_device_count: u32,
    /// How many of the store's devices last connected over HTTPS. `0` until the store reports it.
    https_device_count: u32,
    /// When the store last reported its device counts, Unix milliseconds; `null` until it has.
    #[schema(required = true)]
    device_counts_reported_time: Option<i64>,
}

/// The console's view of HTTPS on the store LAN.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
pub(crate) struct StoreLanTlsView {
    /// The deployment's root, or `null` until the first store server asked for an intermediate.
    #[schema(required = true)]
    root: Option<StoreLanRootView>,
    /// Every store of the tenant, in the registry's order.
    stores: Vec<StoreLanTlsStoreView>,
}

fn ca_unavailable() -> Response {
    api_error(
        ErrorStatus::Unavailable,
        "the store-LAN certificate authority is unavailable",
    )
}

#[utoipa::path(
    get,
    path = "/admin/store-lan-tls",
    security(("session_cookie" = [])),
    extensions(("x-permission" = json!("console.data.read"))),
    params(StoreLanQuery),
    responses(
        (status = 200, body = StoreLanTlsView, description = "The deployment's store-LAN `root` \
                                      (fingerprints, made and expiry times; `null` before any store \
                                      server asked for an intermediate) and, for every store of the \
                                      tenant, its `store_lan_tls` `mode`, its intermediate's \
                                      `intermediate_expiry_time` and how many devices last used \
                                      HTTP and HTTPS (ADR-0281)"),
        (status = 400, description = "tenant_id is absent or not a ULID", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.data.read", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The CA, the registry, the store groups or the settings store is \
                                      unreachable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "devices",
)]
/// `GET /admin/store-lan-tls`: the root's fingerprint and each store's HTTPS standing.
pub(crate) async fn admin_store_lan_tls<K, St, Rg, Grp, Cfg, A, C, D>(
    State(state): LanState<K, St, Rg, Grp, Cfg, A, C, D>,
    headers: HeaderMap,
    Query(query): Query<StoreLanQuery>,
) -> Response
where
    K: Clone + Send + Sync + 'static,
    St: SettingsStore + Clone + Send + Sync + 'static,
    Rg: RegistryStore + Clone + Send + Sync + 'static,
    Grp: StoreGroupStore + Clone + Send + Sync + 'static,
    Cfg: ConfigTreeStore + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    D: StoreLanDevices + Clone + 'static,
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
    let layout = match TenantLayout::load(
        &state.registry,
        &state.groups,
        &state.config_trees,
        tenant_id,
    )
    .await
    {
        Ok(layout) => layout,
        Err(refusal) => return refusal,
    };
    let values = match state.settings.list(tenant_id).await {
        Ok(values) => values,
        Err(error) => {
            tracing::warn!(%error, "the settings store could not be read");
            return api_error(
                ErrorStatus::Unavailable,
                "the settings store is unavailable",
            );
        }
    };
    let (root, intermediates) = match &state.ca {
        None => (None, Vec::new()),
        Some(ca) => match (ca.root_facts().await, ca.intermediates(tenant_id).await) {
            (Ok(root), Ok(intermediates)) => (root, intermediates),
            (Err(error), _) | (_, Err(error)) => {
                tracing::warn!(%error, "the store-LAN CA could not be read");
                return ca_unavailable();
            }
        },
    };
    let devices = match state.devices.store_lan_devices(tenant_id).await {
        Ok(devices) => devices,
        Err(error) => {
            tracing::warn!(%error, "the store-LAN device counts could not be read");
            return api_error(ErrorStatus::Unavailable, "the fleet store is unavailable");
        }
    };
    let stores = layout
        .stores
        .iter()
        .map(|store| {
            let mode = layout
                .placement(store.store_id)
                .map_or(StoreLanTlsMode::Off, |placement| {
                    mode_for(&values, &placement)
                });
            let store_id = store.store_id.to_string();
            let reported = devices.iter().find(|row| row.store_id == store_id);
            let count = |value: i32| u32::try_from(value).unwrap_or(0);
            StoreLanTlsStoreView {
                intermediate_expiry_time: intermediates
                    .iter()
                    .find(|row| row.store_id == store_id)
                    .map(|row| row.not_after_ms),
                store_id,
                mode: mode.as_wire(),
                http_device_count: reported.map_or(0, |row| count(row.http)),
                https_device_count: reported.map_or(0, |row| count(row.https)),
                device_counts_reported_time: reported.map(|row| row.reported_at_ms),
            }
        })
        .collect();
    let root = root.map(|facts| StoreLanRootView {
        fingerprint: fingerprint(&facts.cert_der),
        fingerprint_sha256: fingerprint_sha256(&facts.cert_der),
        created_time: facts.created_time,
        not_after_time: facts.not_after_time,
    });
    (StatusCode::OK, Json(StoreLanTlsView { root, stores })).into_response()
}

/// The mode the tenant's written values resolve to for one store, read back through the node's own
/// type, so an unknown token reads as `OFF` exactly as the store server reads it.
fn mode_for(
    values: &[crate::settings::SettingValue],
    placement: &crate::settings::StorePlacement,
) -> StoreLanTlsMode {
    crate::settings::resolve_for_store(values, placement)
        .into_iter()
        .find(|resolved| resolved.node == PublishedStoreLanTls::NODE && resolved.field == "mode")
        .and_then(|resolved| {
            serde_json::from_value::<PublishedStoreLanTls>(serde_json::json!({
                "mode": resolved.value
            }))
            .ok()
        })
        .unwrap_or_default()
        .mode()
}

/// A store server's request for a new intermediate.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub(crate) struct RenewIntermediateRequest {
    /// The store server's store-LAN public key: the uncompressed P-256 point (65 bytes), base64.
    store_lan_public_key: String,
}

#[utoipa::path(
    post,
    path = "/sync/stores/{store_id}/store-lan-intermediate",
    security(("device_credential" = ["read_config"])),
    params(
        ("store_id" = String, Path, description = "The store (a ULID); the credential must be this \
                                                    store's device credential"),
    ),
    request_body(
        content = RenewIntermediateRequest, description = "`store_lan_public_key`, the store \
                       server's uncompressed P-256 public key in base64",
        content_type = "application/json",
    ),
    responses(
        (status = 200, body = StoreLanGrant, description = "A new intermediate for the key, valid \
                                      for a year, with the deployment's root and its fingerprint \
                                      (ADR-0281 decision 2). The store server asks when 60 days \
                                      remain"),
        (status = 400, description = "store_id is not a ULID, or the key is not an uncompressed \
                                      P-256 point in base64 (`store_lan_public_key` `INVALID_VALUE`)", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No credential, or one that is not valid", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The credential is not this store's device credential", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 429, description = "Too many requests from this client: `Retry-After` says when", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The cloud has no store-LAN CA (no environment key) or cannot \
                                      reach it: the store keeps serving HTTP and asks again", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "store sync",
)]
/// `POST /sync/stores/{store_id}/store-lan-intermediate`: a store server's new intermediate.
pub(crate) async fn renew_store_lan_intermediate<K, St, Rg, Grp, Cfg, A, C, D>(
    State(state): LanState<K, St, Rg, Grp, Cfg, A, C, D>,
    headers: HeaderMap,
    Path(store_id): Path<String>,
    Json(request): Json<RenewIntermediateRequest>,
) -> Response
where
    K: ApiKeyStore + Clone + Send + Sync + 'static,
    St: Clone + Send + Sync + 'static,
    Rg: Clone + Send + Sync + 'static,
    Grp: Clone + Send + Sync + 'static,
    A: Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    D: Clone + Send + Sync + 'static,
{
    let grant = match authenticate(&state.api_keys, &state.clock, &headers).await {
        Ok(grant) => grant,
        Err(denied) => return denied.into_response(),
    };
    if let Err(forbidden) = require_scope(&grant, Scope::ReadConfig) {
        return forbidden.into_response();
    }
    let store_id = match parse_ulid_fields([("store_id", &store_id)]) {
        Ok([store_id]) => StoreId::new(store_id),
        Err(refusal) => return refusal,
    };
    if let Err(forbidden) = require_store(&grant, store_id) {
        return forbidden.into_response();
    }
    // A store API key an administrator issued may read config, but only the box's own device
    // credential stands for the store server whose key this is.
    if !presented_device_credential(&headers) {
        return api_error(
            ErrorStatus::PermissionDenied,
            "only the store server's device credential may ask for its intermediate",
        );
    }
    let Some(ca) = &state.ca else {
        return ca_unavailable();
    };
    match ca
        .issue(grant.tenant(), store_id, request.store_lan_public_key)
        .await
    {
        Ok(issued) => (StatusCode::OK, Json(issued)).into_response(),
        Err(
            crate::store_lan_ca::authority::AuthorityError::Encoding
            | crate::store_lan_ca::authority::AuthorityError::Ca(
                crate::store_lan_ca::CaError::PublicKey,
            ),
        ) => api_error_with_details(
            ErrorStatus::InvalidArgument,
            "the store server's public key is not an uncompressed P-256 point in base64",
            &[("store_lan_public_key", "INVALID_VALUE")],
        ),
        Err(error) => {
            tracing::warn!(%error, "no store-LAN intermediate was issued on renewal");
            ca_unavailable()
        }
    }
}

/// Whether the request's bearer token is a device credential (`posdev_…`); `authenticate` has
/// already verified it.
fn presented_device_credential(headers: &HeaderMap) -> bool {
    headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .and_then(|(_, token)| parse(token.trim()).ok())
        .is_some_and(|presented| presented.kind == CredentialKind::Device)
}
