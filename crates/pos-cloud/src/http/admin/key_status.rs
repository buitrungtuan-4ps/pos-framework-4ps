//! `GET /admin/keys`: the deployment's keys by fingerprint, for the POS Console Keys screen
//! ([ADR-0280](../../../../docs/adr/0280-every-key-belongs-to-the-deployment-that-generated-it.md)
//! rules 2, 3 and 5).
//!
//! The Owner sees each key `cloud.toml` holds (register number, name, fingerprint or "not set", how
//! it is kept, its rotation period and the command that rotates it). Never a value: the list is
//! computed once at boot from the configuration file and holds fingerprints only. The router has its
//! own state, so `CloudApp` does not grow.

use std::sync::Arc;

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use pos_cloud_api::response::api_error;
use pos_proto::ErrorStatus;
use pos_proto::determinism::ClockSource;

use crate::auth::admin::{AdminRole, AdminStore, authenticated_admin};
use crate::http::Json;
use crate::keys::inventory::{HandOver, KeyStatus};

/// How a key is kept, as the console names it.
#[derive(Debug, Clone, Copy, serde::Serialize, utoipa::ToSchema)]
enum KeyKeptIn {
    /// In the encrypted key bundle.
    #[serde(rename = "KEY_KEPT_IN_BUNDLE")]
    Bundle,
    /// In the key bundle and at the receiver that verifies it.
    #[serde(rename = "KEY_KEPT_IN_BUNDLE_AND_RECEIVER")]
    BundleAndReceiver,
    /// Used once, then removed.
    #[serde(rename = "KEY_KEPT_IN_SINGLE_USE")]
    SingleUse,
}

impl From<HandOver> for KeyKeptIn {
    fn from(hand_over: HandOver) -> Self {
        match hand_over {
            HandOver::Bundle => Self::Bundle,
            HandOver::BundleAndReceiver => Self::BundleAndReceiver,
            HandOver::SingleUse => Self::SingleUse,
        }
    }
}

/// One key, as the Keys screen lists it. Never a value.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
struct KeyView {
    /// The key register's number, e.g. `K8`.
    register_id: &'static str,
    /// The `cloud.toml` key name.
    name: &'static str,
    /// Four groups of four hexadecimal digits, or `null` when the key is not set.
    #[schema(required = true)]
    fingerprint: Option<String>,
    /// How the deployer keeps it.
    kept_in: KeyKeptIn,
    /// Days between planned rotations, or `null` when it is rotated on need.
    #[schema(required = true)]
    rotation_days: Option<u32>,
    /// The command that rotates it on the host, or `null` when its rotation is a procedure.
    #[schema(required = true)]
    rotation_command: Option<&'static str>,
}

/// The Keys screen's answer.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
struct KeysView {
    /// Every key `cloud.toml` may hold, in register order.
    keys: Vec<KeyView>,
}

/// The keys router's state: the admin store and clock the session guard reads, and the list.
#[derive(Clone)]
pub(crate) struct KeyStatusState<A, C> {
    admin: A,
    clock: C,
    keys: Arc<[KeyStatus]>,
}

/// `GET /admin/keys`, with `keys` computed at boot by
/// [`crate::keys::inventory::status`].
pub fn key_status_router<A, C>(admin: A, clock: C, keys: Vec<KeyStatus>) -> Router
where
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    Router::new()
        .route("/admin/keys", get(admin_list_keys::<A, C>))
        .with_state(KeyStatusState {
            admin,
            clock,
            keys: keys.into(),
        })
}

#[utoipa::path(
    get,
    path = "/admin/keys",
    security(("session_cookie" = [])),
    responses(
        (status = 200, body = KeysView, description = "The deployment's keys that cloud.toml may \
                                      hold, in key-register order: each with `register_id`, \
                                      `name`, `fingerprint` (null when not set; never a value), \
                                      `kept_in`, `rotation_days` and `rotation_command`. Owner \
                                      only (ADR-0280)"),
        (status = 401, description = "No live session", body = crate::openapi_admin::ErrorResponse),
        (status = 403, description = "The signed-in administrator is not an Owner", body = crate::openapi_admin::ErrorResponse),
    ),
    tag = "auth",
)]
/// `GET /admin/keys`: the deployment's keys by fingerprint. Owner only.
pub(crate) async fn admin_list_keys<A, C>(
    State(state): State<KeyStatusState<A, C>>,
    headers: HeaderMap,
) -> Response
where
    A: AdminStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    let context = match authenticated_admin(&state.admin, &state.clock, &headers).await {
        Ok(context) => context,
        Err(denied) => return denied.into_response(),
    };
    if context.admin.role != AdminRole::Owner {
        return api_error(
            ErrorStatus::PermissionDenied,
            "only an Owner sees the deployment's keys",
        );
    }
    let keys = state
        .keys
        .iter()
        .map(|status| KeyView {
            register_id: status.spec.register_id,
            name: status.spec.field,
            fingerprint: status.fingerprint.clone(),
            kept_in: status.spec.hand_over.into(),
            rotation_days: status.spec.rotation_days,
            rotation_command: status.spec.command,
        })
        .collect();
    (StatusCode::OK, Json(KeysView { keys })).into_response()
}
