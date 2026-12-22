// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `POST /admin/api-keys/{id}/rotate`: replace a key without a gap
//! ([ADR-0287](../../../../../docs/adr/0287-integrators-read-a-reference-page-and-their-keys-name-a-partner-limit-its-networks-and-rotate-with-an-overlap.md)
//! decision 4).
//!
//! The replacement is issued exactly as a new key is — a fresh CSPRNG id and secret, only the hash
//! stored, the token shown once — with the old key's tenant, store, scopes, partner and networks.
//! The old key then lives for the overlap, so the partner can deploy the new token before the old
//! one stops; its expiry is only ever brought forward, never extended.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use pos_cloud_api::console::{audit_action, require_permission};
use pos_cloud_api::response::{
    api_error, api_error_with_details, parse_ulid_fields, service_unavailable,
};
use pos_proto::ErrorStatus;
use pos_proto::determinism::ClockSource;
use pos_proto::time::Timestamp;
use serde::Deserialize;

use crate::auth::admin::AdminStore;
use crate::auth::apikey::{ApiKeyAdminStore, ApiKeyId, ApiKeyStore, StoredApiKey, issue};
use crate::auth::console_rbac::ConsolePermission;
use crate::http::{CloudApp, Json, mint_api_key_id, random_hex_32};

/// How long the old key keeps working when the request does not say: one day.
const DEFAULT_OVERLAP_HOURS: u32 = 24;

/// The longest overlap: a week. Longer and "rotation" is two live keys.
const MAX_OVERLAP_HOURS: u32 = 168;

/// A request to rotate a key. Every field is optional; an empty body is a one-day overlap and a
/// replacement that never expires.
#[derive(Debug, Clone, Default, Deserialize, utoipa::ToSchema)]
pub(in crate::http) struct RotateApiKeyRequest {
    /// How many hours the old key keeps working, 0 to 168; absent is 24. `0` retires it at once.
    #[serde(default)]
    overlap_hours: Option<u32>,
    /// The replacement's expiry, in milliseconds since the Unix epoch; absent for one that never
    /// expires.
    #[serde(default)]
    expires_at_ms: Option<i64>,
}

/// The one-time answer: the replacement and its token, and when the old key stops.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
struct RotateApiKeyResponse {
    /// The replacement's public id.
    id: String,
    /// The replacement's full `pos_<id>_<secret>` token. **Shown once**.
    token: String,
    /// The id of the key it replaces.
    replaced_id: String,
    /// When the replaced key stops working, in milliseconds since the Unix epoch.
    replaced_expires_at_ms: i64,
}

#[utoipa::path(
    post,
    path = "/admin/api-keys/{id}/rotate",
    extensions(("x-permission" = json!("console.apikeys.manage"))),
    security(("session_cookie" = [])),
    params(
        ("id" = String, Path, description = "The id of the key to replace"),
    ),
    request_body(
        content = RotateApiKeyRequest,
        description = "`overlap_hours`, how long the old key keeps working (0 to 168, default 24), \
                       and `expires_at_ms` for the replacement, or absent for one that never \
                       expires. An empty object takes both defaults",
        content_type = "application/json",
    ),
    responses(
        (status = 201, body = RotateApiKeyResponse, description = "Rotated. The body carries the replacement's `id` and \
                                      its `token`, returned exactly once, the `replaced_id`, and \
                                      `replaced_expires_at_ms`, when the old key stops. The audit \
                                      entry records both ids and the overlap, never the token"),
        (status = 400, description = "id is not a ULID, or overlap_hours or expires_at_ms is out of \
                                      range", body = crate::openapi_admin::ErrorResponse),
        (status = 401, description = "No session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The role lacks console.apikeys.manage", body = crate::openapi_admin::ErrorResponse),
        (status = 404, description = "No key has that id", body = crate::openapi_admin::ErrorResponse),
        (status = 409, description = "The key is revoked or expired; issue a new one instead", body = crate::openapi_admin::ErrorResponse),
        (status = 503, description = "The key store or the entropy source is unavailable", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "integrator access",
)]
/// Rotates an API key: issues its replacement once and lets the old key live for the overlap.
pub(in crate::http) async fn admin_rotate_api_key<S, R, K, C, A, T, W>(
    State(app): State<CloudApp<S, R, K, C, A, T, W>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(request): Json<RotateApiKeyRequest>,
) -> Response
where
    S: Clone + Send + Sync + 'static,
    R: Clone + Send + Sync + 'static,
    K: ApiKeyStore + ApiKeyAdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    T: Clone + Send + Sync + 'static,
    W: Clone + Send + Sync + 'static,
{
    let context = match require_permission(
        &app.admin,
        &app.clock,
        &headers,
        ConsolePermission::ManageApiKeys,
    )
    .await
    {
        Ok(context) => context,
        Err(denied) => return denied,
    };
    let old_id = match parse_ulid_fields([("id", &id)]) {
        Ok([id]) => ApiKeyId::new(id),
        Err(refusal) => return refusal,
    };
    let now = app.clock.now();
    let (until, expires_at) = match rotation_times(&request, now) {
        Ok(times) => times,
        Err(refusal) => return refusal,
    };
    let old = match app.keys.lookup(old_id).await {
        Ok(Some(old)) => old,
        Ok(None) => return api_error(ErrorStatus::NotFound, "no API key has that id"),
        Err(error) => {
            tracing::error!(%error, "reading an API key to rotate failed");
            return service_unavailable("provisioning");
        }
    };
    if old.revoked || old.expires_at.is_some_and(|at| at <= now) {
        return api_error(
            ErrorStatus::FailedPrecondition,
            "the key is revoked or expired; issue a new one instead",
        );
    }
    let (new_id, token) = match replace(&app.keys, &old, until, expires_at, now).await {
        Ok(replacement) => replacement,
        Err(refusal) => return refusal,
    };
    let replaced_expires_at = old.expires_at.map_or(until, |at| at.min(until));
    let after = serde_json::json!({
        "replaces": old_id.to_string(),
        "overlap_hours": request.overlap_hours.unwrap_or(DEFAULT_OVERLAP_HOURS),
        "replaced_expires_at_ms": replaced_expires_at.as_milliseconds_since_epoch(),
        "expires_at_ms": request.expires_at_ms,
    });
    audit_action(
        &app.audit,
        &app.clock,
        &context,
        Some(old.tenant_id),
        "api_key.rotate",
        "api_key",
        &new_id.to_string(),
        None,
        Some(after),
    )
    .await;
    (
        StatusCode::CREATED,
        Json(RotateApiKeyResponse {
            id: new_id.to_string(),
            token,
            replaced_id: old_id.to_string(),
            replaced_expires_at_ms: replaced_expires_at.as_milliseconds_since_epoch(),
        }),
    )
        .into_response()
}

/// Issues the replacement of `old` and ends `old` at `until`. If ending it fails the replacement is
/// revoked again, so a failed rotation leaves exactly the key the caller started with.
async fn replace<K>(
    keys: &K,
    old: &StoredApiKey,
    until: Timestamp,
    expires_at: Option<Timestamp>,
    now: Timestamp,
) -> Result<(ApiKeyId, String), Response>
where
    K: ApiKeyAdminStore,
{
    let (Some(new_id), Some(secret)) = (
        mint_api_key_id(now.as_milliseconds_since_epoch()),
        random_hex_32(),
    ) else {
        tracing::error!("could not read OS entropy to mint an API key");
        return Err(service_unavailable("provisioning"));
    };
    let (stored, token) = issue(
        new_id,
        old.tenant_id,
        old.store_id,
        old.scopes.clone(),
        &secret,
        expires_at,
    );
    let stored = stored.with_partner(old.label.clone(), old.allowed_networks.clone());
    if let Err(error) = keys.insert(&stored).await {
        tracing::error!(%error, "persisting a rotated API key failed");
        return Err(service_unavailable("provisioning"));
    }
    if let Err(error) = keys.cut_expiry(old.id, until).await {
        tracing::error!(%error, "ending a rotated API key's overlap failed");
        if let Err(error) = keys.revoke(new_id).await {
            tracing::error!(%error, "revoking the unused replacement failed");
        }
        return Err(service_unavailable("provisioning"));
    }
    Ok((new_id, token))
}

/// When the old key stops, and when the replacement expires, from the request; or the `400`.
#[expect(
    clippy::result_large_err,
    reason = "the Err is an axum Response by design — it *is* the 400 the caller returns"
)]
fn rotation_times(
    request: &RotateApiKeyRequest,
    now: Timestamp,
) -> Result<(Timestamp, Option<Timestamp>), Response> {
    let hours = request.overlap_hours.unwrap_or(DEFAULT_OVERLAP_HOURS);
    let until = (hours <= MAX_OVERLAP_HOURS)
        .then(|| {
            now.as_milliseconds_since_epoch()
                .checked_add(i64::from(hours) * 3_600_000)
        })
        .flatten()
        .and_then(|ms| Timestamp::from_milliseconds_since_epoch(ms).ok())
        .ok_or_else(|| {
            api_error_with_details(
                ErrorStatus::InvalidArgument,
                format!("overlap_hours is 0 to {MAX_OVERLAP_HOURS}"),
                &[("overlap_hours", "OUT_OF_RANGE")],
            )
        })?;
    let expires_at = match request.expires_at_ms {
        Some(ms) => Some(
            Timestamp::from_milliseconds_since_epoch(ms)
                .ok()
                .filter(|at| *at > now)
                .ok_or_else(|| {
                    api_error_with_details(
                        ErrorStatus::InvalidArgument,
                        "expires_at_ms must be in the future",
                        &[("expires_at_ms", "OUT_OF_RANGE")],
                    )
                })?,
        ),
        None => None,
    };
    Ok((until, expires_at))
}
