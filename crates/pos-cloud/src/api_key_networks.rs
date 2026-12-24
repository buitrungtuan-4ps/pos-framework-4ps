// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The one layer that holds an API key to the networks it was given
//! ([ADR-0287](../../../docs/adr/0287-integrators-read-a-reference-page-and-their-keys-name-a-partner-limit-its-networks-and-rotate-with-an-overlap.md)
//! decision 3).
//!
//! A layer over the whole service rather than a check in each handler: about fifteen routes
//! authenticate a bearer key, across several sub-routers and crates, and "this key may only be used
//! from these addresses" is one rule. It looks only at requests carrying `Authorization`; everything
//! else passes untouched. The check itself is
//! [`refuse_outside_networks`](crate::auth::bearer::refuse_outside_networks): only a **valid** key
//! from outside its networks is refused, so the handlers' own `401` stays the answer to every bad
//! credential and nothing here is an oracle.
//!
//! The client address is the trusted tail of `X-Forwarded-For`, read by the same rule as the
//! sign-in and `/sync` throttles ([`crate::http::client_ip`]); behind no proxy, an address that does
//! not parse is unknown, and a key with networks refuses an unknown address.

use std::net::IpAddr;

use axum::extract::{Request, State};
use axum::http::header::AUTHORIZATION;
use axum::middleware::Next;
use axum::response::{IntoResponse as _, Response};
use pos_proto::determinism::ClockSource;

use crate::auth::apikey::ApiKeyStore;
use crate::auth::bearer::refuse_outside_networks;

/// What [`guard`] needs: the key store, the clock, and how many proxies to trust.
#[derive(Clone, Debug)]
pub struct NetworkGuard<K, C> {
    keys: K,
    clock: C,
    trusted_proxy_hops: usize,
}

impl<K, C> NetworkGuard<K, C> {
    /// A guard over `keys`, reading the client address through `trusted_proxy_hops` proxies.
    pub const fn new(keys: K, clock: C, trusted_proxy_hops: usize) -> Self {
        Self {
            keys,
            clock,
            trusted_proxy_hops,
        }
    }
}

/// Refuses a valid API key presented from outside its networks with a `403`; passes everything else.
pub async fn guard<K, C>(
    State(guard): State<NetworkGuard<K, C>>,
    request: Request,
    next: Next,
) -> Response
where
    K: ApiKeyStore + Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
{
    if !request.headers().contains_key(AUTHORIZATION) {
        return next.run(request).await;
    }
    let client = crate::http::client_ip(request.headers(), guard.trusted_proxy_hops)
        .and_then(|raw| raw.trim().parse::<IpAddr>().ok());
    if let Err(refused) =
        refuse_outside_networks(&guard.keys, &guard.clock, request.headers(), client).await
    {
        tracing::info!("an API key was refused outside its allowed networks");
        return refused.into_response();
    }
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use axum::Router;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use axum::routing::get;
    use pos_fakes::FakeClock;
    use pos_proto::ids::TenantId;
    use pos_proto::time::Timestamp;
    use pos_proto::ulid::Ulid;
    use tower::ServiceExt as _;

    use super::{NetworkGuard, guard};
    use crate::auth::apikey::{
        ApiKeyId, ApiKeyStore, ApiKeyStoreError, Scope, StoredApiKey, issue,
    };

    const FAKE_SECRET: &str = "fakesecretfortestsonly";

    #[derive(Clone, Default)]
    struct Keys(HashMap<ApiKeyId, StoredApiKey>);

    impl ApiKeyStore for Keys {
        async fn lookup(&self, id: ApiKeyId) -> Result<Option<StoredApiKey>, ApiKeyStoreError> {
            Ok(self.0.get(&id).cloned())
        }

        async fn lookup_device(
            &self,
            _id: ApiKeyId,
        ) -> Result<Option<StoredApiKey>, ApiKeyStoreError> {
            Ok(None)
        }
    }

    fn pinned_key() -> (Keys, String) {
        let id = ApiKeyId::new(Ulid::from_u128(7));
        let (stored, token) = issue(
            id,
            TenantId::new(Ulid::from_u128(1)),
            None,
            [Scope::ReadRollups].into_iter().collect(),
            FAKE_SECRET,
            None,
        );
        let networks = ["192.0.2.0/24".parse()].into_iter().flatten().collect();
        let stored = stored.with_partner(Some("Acme".to_owned()), networks);
        (Keys([(id, stored)].into_iter().collect()), token)
    }

    async fn call(keys: Keys, token: Option<&str>, forwarded_for: Option<&str>) -> StatusCode {
        let clock = FakeClock::new(
            Timestamp::from_milliseconds_since_epoch(1_000).unwrap_or(Timestamp::EPOCH),
        );
        let app = Router::new()
            .route("/v1/thing", get(|| async { "ok" }))
            .layer(axum::middleware::from_fn_with_state(
                NetworkGuard::new(keys, clock, 1),
                guard,
            ));
        let mut request = Request::builder().uri("/v1/thing");
        if let Some(token) = token {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        if let Some(chain) = forwarded_for {
            request = request.header("x-forwarded-for", chain);
        }
        let request = request.body(Body::empty()).unwrap_or_default();
        app.oneshot(request)
            .await
            .map_or(StatusCode::INTERNAL_SERVER_ERROR, |response| {
                response.status()
            })
    }

    #[tokio::test]
    async fn a_pinned_key_passes_inside_and_is_refused_outside() {
        let (keys, token) = pinned_key();
        assert_eq!(
            call(keys.clone(), Some(&token), Some("192.0.2.10")).await,
            StatusCode::OK
        );
        assert_eq!(
            call(keys.clone(), Some(&token), Some("198.51.100.10")).await,
            StatusCode::FORBIDDEN
        );
        // A client cannot spoof its way in: with one trusted proxy, only the last hop counts.
        assert_eq!(
            call(
                keys.clone(),
                Some(&token),
                Some("192.0.2.10, 198.51.100.10")
            )
            .await,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            call(keys, Some(&token), None).await,
            StatusCode::FORBIDDEN,
            "an unknown address is refused for a pinned key"
        );
    }

    #[tokio::test]
    async fn requests_without_a_valid_key_are_left_to_the_handler() {
        let (keys, _) = pinned_key();
        assert_eq!(
            call(keys.clone(), None, Some("198.51.100.10")).await,
            StatusCode::OK
        );
        assert_eq!(
            call(keys, Some("pos_garbage"), Some("198.51.100.10")).await,
            StatusCode::OK
        );
    }
}
