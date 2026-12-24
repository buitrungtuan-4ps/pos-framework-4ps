// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Bearer authentication for the public `/v1` surface: turn an `Authorization: Bearer pos_…` header
//! into a verified [`Grant`], or a refusal that leaks nothing ([ADR-0037](../../../../docs/adr/0037-api-keys.md)).
//!
//! This is the seam between the HTTP edge and the pure [`apikey`](super::apikey) engine. It reads the
//! header, looks the key up by its public id, and [`verify`]s it against the clock's `now`. Two
//! properties matter here and both are deliberate:
//!
//!  * **No oracle.** A missing header, a token that will not parse, an unknown id, a wrong secret, a
//!    revoked key and an expired key all render the *same* `401`. Only the server's log records which
//!    it was ([`AuthDenied`]). A prober holding a random `pos_…` string learns nothing about whether
//!    an id exists, so it cannot enumerate keys.
//!  * **A store outage is not a denial.** If the key store itself cannot be read the answer is a
//!    retryable `503`, not a `401` — the caller's credential may be perfectly good, so telling it
//!    "unauthorized" would be a lie that makes it throw the key away.
//!
//! Authentication (who are you) and authorisation (may you do this) are separate steps:
//! [`authenticate`] yields the [`Grant`], then [`require_scope`] gates the specific action with a
//! `403`. A `403` is safe to distinguish from a `401` because by then the caller has already proven
//! its identity — it is not a probe.

use axum::http::header::{AUTHORIZATION, WWW_AUTHENTICATE};
use axum::http::{HeaderMap, HeaderValue};
use axum::response::{IntoResponse, Response};

use pos_proto::determinism::ClockSource;
use pos_proto::error::ErrorStatus;
use pos_proto::ids::StoreId;

use super::apikey::{ApiKeyStore, CredentialKind, Grant, Scope, parse, verify};
use super::network::admits;
use crate::response::{api_error, api_error_with_details};

/// The authentication scheme this surface accepts.
const SCHEME: &str = "Bearer";

/// Authenticates a `/v1` request from its `Authorization` header, as of the clock's current instant.
///
/// Returns the [`Grant`] the presented key carries. The caller then [`require_scope`]s the specific
/// action before acting, and must scope every data access to [`Grant::tenant`].
///
/// # Errors
///
/// [`AuthDenied`] — a single generic `401` for every credential problem (no oracle), or a retryable
/// `503` if the key store itself was unreachable.
pub async fn authenticate<K, C>(
    keys: &K,
    clock: &C,
    headers: &HeaderMap,
) -> Result<Grant, AuthDenied>
where
    K: ApiKeyStore,
    C: ClockSource,
{
    let header = headers.get(AUTHORIZATION).ok_or(AuthDenied::Missing)?;
    let value = header.to_str().map_err(|_| AuthDenied::Malformed)?;
    // RFC 7235: the scheme token is case-insensitive; the credential is the rest, after one space.
    let (scheme, token) = value.split_once(' ').ok_or(AuthDenied::Malformed)?;
    if !scheme.eq_ignore_ascii_case(SCHEME) {
        return Err(AuthDenied::Malformed);
    }
    let presented = parse(token.trim()).map_err(|_| AuthDenied::Invalid)?;
    // A box's device credential is looked up in its own table and comes back as a store key with
    // the box's scopes (ADR-0143); from here on the two are checked identically.
    let stored = match presented.kind {
        CredentialKind::ApiKey => keys.lookup(presented.id).await,
        CredentialKind::Device => keys.lookup_device(presented.id).await,
    }
    .map_err(|_| AuthDenied::StoreUnavailable)?;
    // An unknown id is indistinguishable from a bad secret to the client — both are `Invalid`.
    let Some(stored) = stored else {
        return Err(AuthDenied::Invalid);
    };
    verify(&stored, &presented, clock.now()).map_err(|_| AuthDenied::Invalid)
}

/// Refuses a **valid** API key presented from outside the networks it was given
/// ([ADR-0287](../../../../docs/adr/0287-integrators-read-a-reference-page-and-their-keys-name-a-partner-limit-its-networks-and-rotate-with-an-overlap.md)
/// decision 3).
///
/// Every other case passes, on purpose: no header, a malformed or unknown token, a bad secret, a
/// revoked or expired key, a device credential, or a key store that cannot be read. The handler
/// behind then answers exactly as it always has (the identical `401`, or the retryable `503`), so
/// this check tells a caller nothing it could not learn holding the secret. `client` is the address
/// the request came from, `None` when it is not known; a key with networks refuses `None`.
///
/// # Errors
///
/// [`NetworkRefused`] — a `403` — for a valid key whose networks do not hold `client`.
pub async fn refuse_outside_networks<K, C>(
    keys: &K,
    clock: &C,
    headers: &HeaderMap,
    client: Option<std::net::IpAddr>,
) -> Result<(), NetworkRefused>
where
    K: ApiKeyStore,
    C: ClockSource,
{
    let Some(token) = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case(SCHEME))
        .map(|(_, token)| token.trim())
    else {
        return Ok(());
    };
    let Ok(presented) = parse(token) else {
        return Ok(());
    };
    if presented.kind != CredentialKind::ApiKey {
        return Ok(());
    }
    let Ok(Some(stored)) = keys.lookup(presented.id).await else {
        return Ok(());
    };
    if verify(&stored, &presented, clock.now()).is_err() {
        return Ok(());
    }
    if admits(&stored.allowed_networks, client) {
        Ok(())
    } else {
        Err(NetworkRefused)
    }
}

/// The `403` a valid key gets from outside its networks. Distinct from [`ScopeDenied`] so a partner
/// can tell "you moved" from "you may not do this".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NetworkRefused;

impl IntoResponse for NetworkRefused {
    fn into_response(self) -> Response {
        api_error_with_details(
            ErrorStatus::PermissionDenied,
            "the API key may not be used from this address",
            &[("authorization", "API_KEY_NETWORK_REFUSED")],
        )
    }
}

/// Enforces that a verified `grant` was issued the `scope` this action needs.
///
/// # Errors
///
/// [`ScopeDenied`] — a `403` — if the scope was not granted. Deny by default: an ungranted scope is
/// refused even though the key is otherwise valid.
pub fn require_scope(grant: &Grant, scope: Scope) -> Result<(), ScopeDenied> {
    if grant.authorizes(scope) {
        Ok(())
    } else {
        Err(ScopeDenied)
    }
}

/// Enforces that a verified `grant` is the key of the very store it is asking about (S1).
///
/// The `/sync/stores/{store_id}/…` routes serve *one* store its own data — configuration that
/// carries the store's employee roster and PIN hashes among it. Being in the right tenant is not
/// enough, and that was the whole check until this existed: a sibling store's key read a store's
/// `permissions` node because both belonged to the same tenant.
///
/// A tenant-wide key (`Grant::store() == None`) is refused here too, not waved through. It is a
/// perfectly good credential for reading a tenant's rollups; it simply is not a *store's* credential,
/// and treating "unbound" as "any store" would leave the finding open under a different name.
///
/// # Errors
///
/// [`ScopeDenied`] — a `403` — if the grant names a different store, or names none.
pub fn require_store(grant: &Grant, store_id: StoreId) -> Result<(), ScopeDenied> {
    if grant.store() == Some(store_id) {
        Ok(())
    } else {
        Err(ScopeDenied)
    }
}

/// Narrows a verified `grant` to `store_id` *if* the grant is bound to a store (S1).
///
/// The complement of [`require_store`], for the routes a tenant-wide integration key is meant to
/// reach — `/v1/stores/{id}/rollups/daily` and its window reads. An unbound key is the documented
/// credential there and passes; a *store's* key must not use its rollup scope to read a sibling
/// store's takings, so a bound grant is still held to its own store.
///
/// # Errors
///
/// [`ScopeDenied`] — a `403` — if the grant names a store and it is not this one.
pub fn confine_to_store(grant: &Grant, store_id: StoreId) -> Result<(), ScopeDenied> {
    match grant.store() {
        None => Ok(()),
        Some(bound) if bound == store_id => Ok(()),
        Some(_) => Err(ScopeDenied),
    }
}

/// The `403` a missing scope produces. A zero-size marker, so the `Result` it rides in stays small;
/// it becomes the forbidden response only when turned into one at the HTTP edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScopeDenied;

impl IntoResponse for ScopeDenied {
    fn into_response(self) -> Response {
        // An authorisation refusal carries no `details`: which scope was missing is exactly what a
        // caller probing the key's reach would want to learn.
        api_error(
            ErrorStatus::PermissionDenied,
            "the API key is not authorised for this action",
        )
    }
}

/// Why a request failed authentication. Every variant but [`AuthDenied::StoreUnavailable`] renders
/// the identical `401`, so the reason stays in the server's log and never reaches the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthDenied {
    /// No `Authorization` header at all.
    Missing,
    /// The header is present but not a `Bearer <token>` (bad scheme, non-ASCII, no space).
    Malformed,
    /// The token does not parse, names no known key, or fails [`verify`] (bad secret, revoked,
    /// expired). All collapse to one outcome so nothing can be probed.
    Invalid,
    /// The key store itself could not be read. A retryable `503`, not a denial.
    StoreUnavailable,
}

impl AuthDenied {
    /// Whether this denial is the store's fault (retryable) rather than the credential's.
    #[must_use]
    pub const fn is_store_unavailable(self) -> bool {
        matches!(self, Self::StoreUnavailable)
    }
}

impl IntoResponse for AuthDenied {
    fn into_response(self) -> Response {
        if self.is_store_unavailable() {
            return api_error(
                ErrorStatus::Unavailable,
                "the authentication service is unavailable",
            );
        }
        // One generic 401 for every credential problem, and one generic *body*: the envelope carries
        // no `details`, because a field-level reason here would be the oracle this arm exists to
        // avoid. `WWW-Authenticate` names the scheme so a well-behaved client knows how to present a
        // key, without revealing anything about this one.
        let mut response = api_error(ErrorStatus::Unauthenticated, "unauthorized");
        response
            .headers_mut()
            .insert(WWW_AUTHENTICATE, HeaderValue::from_static(SCHEME));
        response
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use axum::http::header::{AUTHORIZATION, WWW_AUTHENTICATE};
    use axum::http::{HeaderMap, HeaderValue, StatusCode};
    use axum::response::IntoResponse as _;

    use pos_fakes::FakeClock;
    use pos_proto::ids::TenantId;
    use pos_proto::time::Timestamp;
    use pos_proto::ulid::Ulid;

    use super::{AuthDenied, authenticate, refuse_outside_networks, require_scope, require_store};
    use crate::auth::apikey::{
        ApiKeyId, ApiKeyStore, ApiKeyStoreError, DEVICE_SCOPES, Scope, StoredApiKey, issue,
    };
    use crate::auth::device_credential::mint_device_credential;
    use pos_proto::ids::StoreId;

    /// A low-entropy, obviously-fake secret so no real key material is committed.
    const FAKE_SECRET: &str = "fakesecretfortestsonly";

    fn key_id() -> ApiKeyId {
        ApiKeyId::new(Ulid::from_u128(0xA11CE))
    }

    fn tenant() -> TenantId {
        TenantId::new(Ulid::from_u128(0x7E11A))
    }

    fn at(secs: i64) -> Timestamp {
        Timestamp::from_milliseconds_since_epoch(secs.saturating_mul(1000)).expect("valid")
    }

    /// An in-memory key store keyed by id, plus a switch to simulate the database being down.
    #[derive(Default)]
    struct FakeKeys {
        rows: Mutex<HashMap<ApiKeyId, StoredApiKey>>,
        /// Device credentials, a table of their own as in the real store (ADR-0143).
        devices: Mutex<HashMap<ApiKeyId, StoredApiKey>>,
        down: bool,
    }

    impl FakeKeys {
        fn with(stored: StoredApiKey) -> Self {
            let mut rows = HashMap::new();
            rows.insert(stored.id, stored);
            Self {
                rows: Mutex::new(rows),
                ..Self::default()
            }
        }

        fn with_device(stored: StoredApiKey) -> Self {
            let mut devices = HashMap::new();
            devices.insert(stored.id, stored);
            Self {
                devices: Mutex::new(devices),
                ..Self::default()
            }
        }

        fn unavailable() -> Self {
            Self {
                down: true,
                ..Self::default()
            }
        }
    }

    impl ApiKeyStore for FakeKeys {
        async fn lookup(&self, id: ApiKeyId) -> Result<Option<StoredApiKey>, ApiKeyStoreError> {
            if self.down {
                return Err(ApiKeyStoreError::new("the store is down"));
            }
            Ok(self.rows.lock().expect("lock").get(&id).cloned())
        }

        async fn lookup_device(
            &self,
            id: ApiKeyId,
        ) -> Result<Option<StoredApiKey>, ApiKeyStoreError> {
            if self.down {
                return Err(ApiKeyStoreError::new("the store is down"));
            }
            Ok(self.devices.lock().expect("lock").get(&id).cloned())
        }
    }

    /// A store that predates device credentials: it has only the trait's default `lookup_device`.
    struct KeysOnly;

    impl ApiKeyStore for KeysOnly {
        async fn lookup(&self, _id: ApiKeyId) -> Result<Option<StoredApiKey>, ApiKeyStoreError> {
            Ok(None)
        }
    }

    fn store() -> StoreId {
        StoreId::new(Ulid::from_u128(0x0005_708E))
    }

    /// A box's credential as activation mints it, and the store record the cloud rebuilds from it.
    fn device_credential() -> (StoredApiKey, String) {
        let (minted, token) = mint_device_credential(Ulid::from_u128(0x00DE_71CE), FAKE_SECRET);
        let stored = StoredApiKey::for_device(
            ApiKeyId::new(minted.id),
            &tenant().to_string(),
            &store().to_string(),
            &minted.secret_hash(),
        )
        .expect("a well-formed device row");
        (stored, token)
    }

    fn bearer(token: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {token}")).expect("valid header"),
        );
        headers
    }

    fn issued(scopes: &[Scope]) -> (StoredApiKey, String) {
        issue(
            key_id(),
            tenant(),
            None,
            scopes.iter().copied().collect(),
            FAKE_SECRET,
            None,
        )
    }

    #[tokio::test]
    async fn a_valid_key_authenticates_to_its_grant() {
        let (stored, token) = issued(&[Scope::ReadRollups]);
        let keys = FakeKeys::with(stored);
        let clock = FakeClock::new(at(100));

        let grant = authenticate(&keys, &clock, &bearer(&token))
            .await
            .expect("a valid key authenticates");
        assert_eq!(
            grant.tenant(),
            tenant(),
            "the grant carries the key's tenant"
        );
        require_scope(&grant, Scope::ReadRollups).expect("the scope was granted");
    }

    #[tokio::test]
    async fn an_unknown_id_and_a_bad_secret_are_the_same_refusal() {
        let (stored, token) = issued(&[Scope::ReadRollups]);
        let clock = FakeClock::new(at(100));

        // Unknown id: the store has no such key.
        let empty = FakeKeys::default();
        assert_eq!(
            authenticate(&empty, &clock, &bearer(&token)).await,
            Err(AuthDenied::Invalid),
            "an unknown key is Invalid, never a distinct 'not found'"
        );

        // Wrong secret against a known id.
        let keys = FakeKeys::with(stored);
        let forged = format!("pos_{}_wrongsecret", key_id());
        assert_eq!(
            authenticate(&keys, &clock, &bearer(&forged)).await,
            Err(AuthDenied::Invalid),
            "a bad secret is the same Invalid, so the two cannot be told apart"
        );
    }

    #[tokio::test]
    async fn a_missing_or_malformed_header_is_refused() {
        let clock = FakeClock::new(at(100));
        let keys = FakeKeys::default();

        assert_eq!(
            authenticate(&keys, &clock, &HeaderMap::new()).await,
            Err(AuthDenied::Missing)
        );

        let mut wrong_scheme = HeaderMap::new();
        wrong_scheme.insert(AUTHORIZATION, HeaderValue::from_static("Basic abc123"));
        assert_eq!(
            authenticate(&keys, &clock, &wrong_scheme).await,
            Err(AuthDenied::Malformed),
            "only the Bearer scheme is accepted"
        );
    }

    #[tokio::test]
    async fn a_store_outage_is_retryable_not_a_denial() {
        let (_stored, token) = issued(&[Scope::ReadRollups]);
        let clock = FakeClock::new(at(100));
        let keys = FakeKeys::unavailable();

        let denied = authenticate(&keys, &clock, &bearer(&token))
            .await
            .expect_err("the store is down");
        assert_eq!(denied, AuthDenied::StoreUnavailable);
        assert_eq!(
            denied.into_response().status(),
            StatusCode::SERVICE_UNAVAILABLE,
            "a store outage must not masquerade as a bad credential"
        );
    }

    #[tokio::test]
    async fn an_ungranted_scope_is_forbidden_even_for_a_valid_key() {
        let (stored, token) = issued(&[Scope::ReadRollups]);
        let keys = FakeKeys::with(stored);
        let clock = FakeClock::new(at(100));

        let grant = authenticate(&keys, &clock, &bearer(&token))
            .await
            .expect("valid");
        let refused = require_scope(&grant, Scope::PlaceOrders).expect_err("not granted");
        assert_eq!(refused.into_response().status(), StatusCode::FORBIDDEN);
    }

    /// A box's own credential authenticates to its store, with exactly the box's scopes
    /// (ADR-0143): enough to sync, and nothing a person or an integration does.
    #[tokio::test]
    async fn a_device_credential_authenticates_as_its_own_store() {
        let (stored, token) = device_credential();
        let keys = FakeKeys::with_device(stored);
        let clock = FakeClock::new(at(100));

        let grant = authenticate(&keys, &clock, &bearer(&token))
            .await
            .expect("the box's credential authenticates");
        assert_eq!(grant.tenant(), tenant());
        require_store(&grant, store()).expect("bound to its own store");
        for scope in DEVICE_SCOPES {
            require_scope(&grant, scope)
                .expect("a box syncs, relays, publishes and calls the gateway");
        }
        for scope in [Scope::ReadRollups, Scope::PlaceOrders, Scope::ManageDevices] {
            assert!(
                require_scope(&grant, scope).is_err(),
                "a box credential carries no {scope:?}"
            );
        }
        let elsewhere = StoreId::new(Ulid::from_u128(0x0BAD));
        assert!(require_store(&grant, elsewhere).is_err());
    }

    /// The two tables never answer for each other: a device id presented as an API key, and a device
    /// credential with a wrong secret, are both the ordinary refusal.
    #[tokio::test]
    async fn a_device_credential_is_only_ever_a_device_credential() {
        let (stored, token) = device_credential();
        let id = stored.id;
        let keys = FakeKeys::with_device(stored);
        let clock = FakeClock::new(at(100));

        let as_api_key = token.replacen("posdev_", "pos_", 1);
        assert_eq!(
            authenticate(&keys, &clock, &bearer(&as_api_key)).await,
            Err(AuthDenied::Invalid)
        );
        let forged = format!("posdev_{id}_wrongsecret");
        assert_eq!(
            authenticate(&keys, &clock, &bearer(&forged)).await,
            Err(AuthDenied::Invalid)
        );
    }

    /// A store that knows nothing of device credentials refuses every one: the safe direction for a
    /// credential it cannot check. An archived box reads the same way, because the store answers
    /// `None` for it.
    #[tokio::test]
    async fn a_store_without_device_credentials_refuses_them() {
        let (_stored, token) = device_credential();
        let clock = FakeClock::new(at(100));
        assert_eq!(
            authenticate(&KeysOnly, &clock, &bearer(&token)).await,
            Err(AuthDenied::Invalid)
        );
        assert_eq!(
            authenticate(&FakeKeys::default(), &clock, &bearer(&token)).await,
            Err(AuthDenied::Invalid)
        );
    }

    #[test]
    fn every_credential_problem_renders_the_identical_401() {
        // The three client-facing variants must be byte-for-byte indistinguishable in the response,
        // or the difference is itself an oracle.
        let mut statuses = Vec::new();
        for denied in [
            AuthDenied::Missing,
            AuthDenied::Malformed,
            AuthDenied::Invalid,
        ] {
            let response = denied.into_response();
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
            assert_eq!(
                response
                    .headers()
                    .get(WWW_AUTHENTICATE)
                    .expect("the scheme is advertised"),
                "Bearer"
            );
            statuses.push(response.status());
        }
        assert!(
            statuses
                .iter()
                .all(|status| *status == StatusCode::UNAUTHORIZED)
        );
    }

    fn pinned(networks: &[&str]) -> (StoredApiKey, String) {
        let (stored, token) = issued(&[Scope::ReadRollups]);
        let networks = networks.iter().filter_map(|raw| raw.parse().ok()).collect();
        (
            stored.with_partner(Some("Acme".to_owned()), networks),
            token,
        )
    }

    fn from(raw: &str) -> Option<std::net::IpAddr> {
        raw.parse().ok()
    }

    #[tokio::test]
    async fn a_valid_key_is_refused_only_outside_its_networks() {
        let (stored, token) = pinned(&["192.0.2.0/24"]);
        let keys = FakeKeys::with(stored);
        let clock = FakeClock::new(at(100));
        let headers = bearer(&token);
        assert!(
            refuse_outside_networks(&keys, &clock, &headers, from("192.0.2.7"))
                .await
                .is_ok()
        );
        let refused = refuse_outside_networks(&keys, &clock, &headers, from("198.51.100.7")).await;
        assert!(refused.is_err());
        let response = refused
            .err()
            .map(axum::response::IntoResponse::into_response);
        assert_eq!(
            response.map(|response| response.status()),
            Some(StatusCode::FORBIDDEN)
        );
        assert!(
            refuse_outside_networks(&keys, &clock, &headers, None)
                .await
                .is_err(),
            "an unknown address is refused when the key names networks"
        );
    }

    #[tokio::test]
    async fn a_key_without_networks_and_every_bad_credential_pass_through() {
        let clock = FakeClock::new(at(100));
        let (open, open_token) = issued(&[Scope::ReadRollups]);
        let keys = FakeKeys::with(open);
        assert!(
            refuse_outside_networks(&keys, &clock, &bearer(&open_token), from("198.51.100.7"))
                .await
                .is_ok()
        );
        // A wrong secret on a pinned key, from outside: passes here, so the handler answers the
        // usual 401 and the caller learns nothing about the networks.
        let (stored, token) = pinned(&["192.0.2.0/24"]);
        let keys = FakeKeys::with(stored);
        let forged = format!("{}x", token.trim_end_matches(char::is_alphanumeric));
        for headers in [HeaderMap::new(), bearer("not-a-key"), bearer(&forged)] {
            assert!(
                refuse_outside_networks(&keys, &clock, &headers, from("198.51.100.7"))
                    .await
                    .is_ok()
            );
        }
    }
}
