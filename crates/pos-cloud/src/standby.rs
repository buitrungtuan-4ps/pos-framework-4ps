// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Writes are refused at once while the second server is gone
//! ([ADR-0389](../../../docs/adr/0389-a-server-joins-a-cell-with-one-command.md) decision 6).
//!
//! In a cell of two servers every commit waits for the standby. Left alone, a lost standby would fill the
//! pool with waiting commits until reads stop too. So each node asks the database every second whether
//! commits are confirmed, and while they are not it answers a request that writes with `503` and serves
//! the rest. An operator ends it on the server with `server.sh alone`; the cloud never decides it.

use core::future::Future;
use core::time::Duration;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::extract::{Request, State};
use axum::http::header::RETRY_AFTER;
use axum::http::{HeaderValue, Method};
use axum::middleware::Next;
use axum::response::Response;
use pos_ports::PortError;
use pos_proto::ErrorStatus;

use crate::http::api_error;

/// How often the database is asked.
const EVERY: Duration = Duration::from_secs(1);

/// What a refused caller is told to wait, in seconds.
const RETRY_AFTER_SECS: HeaderValue = HeaderValue::from_static("5");

/// Whether a write would be confirmed, as the last answer said.
#[derive(Debug, Clone)]
pub struct Confirmed(Arc<AtomicBool>);

impl Default for Confirmed {
    fn default() -> Self {
        Self(Arc::new(AtomicBool::new(true)))
    }
}

impl Confirmed {
    /// Asks every second, for as long as the node runs. A question the database did not answer changes
    /// nothing: a node without a database refuses by itself.
    pub async fn watch<P, F>(self, ask: P)
    where
        P: Fn() -> F,
        F: Future<Output = Result<bool, PortError>>,
    {
        loop {
            if let Ok(Ok(now)) = tokio::time::timeout(EVERY.saturating_mul(10), ask()).await
                && self.0.swap(now, Ordering::Relaxed) != now
            {
                if now {
                    tracing::warn!("commits are confirmed again; writes are taken");
                } else {
                    tracing::error!(
                        "no standby confirms commits; writes are refused until one does, or until \
                         `deploy/server.sh alone`"
                    );
                }
            }
            tokio::time::sleep(EVERY).await;
        }
    }
}

/// Whether `request` changes what the cloud holds. A store's pull of its orders does, though it is a `GET`:
/// each order is marked as handed over.
fn writes(request: &Request) -> bool {
    let path = request.uri().path();
    !matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    ) || (path.starts_with("/sync/stores/") && path.ends_with("/orders"))
}

/// Answers a request that writes with `503` while nothing would confirm it.
pub async fn refuse_unconfirmed(
    State(confirmed): State<Confirmed>,
    request: Request,
    next: Next,
) -> Response {
    if confirmed.0.load(Ordering::Relaxed) || !writes(&request) {
        return next.run(request).await;
    }
    let mut response = api_error(
        ErrorStatus::Unavailable,
        "changes are not taken while the cloud's second server is away; try again soon",
    );
    response.headers_mut().insert(RETRY_AFTER, RETRY_AFTER_SECS);
    response
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use axum::Router;
    use axum::body::Body;
    use axum::extract::Request;
    use axum::http::StatusCode;
    use axum::routing::any;
    use tower::ServiceExt as _;

    use super::{Confirmed, refuse_unconfirmed};

    async fn answers(confirmed: &Confirmed, method: &str, path: &str) -> StatusCode {
        Router::new()
            .fallback(any(|| async { "served" }))
            .layer(axum::middleware::from_fn_with_state(
                confirmed.clone(),
                refuse_unconfirmed,
            ))
            .oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
            .status()
    }

    #[tokio::test]
    async fn only_writes_are_refused_and_only_while_nothing_confirms_them() {
        let confirmed = Confirmed::default();
        let events = "/sync/stores/S1/events";
        assert_eq!(answers(&confirmed, "POST", events).await, StatusCode::OK);
        confirmed.0.store(false, Ordering::Relaxed);
        for (method, path) in [
            ("POST", events),
            ("PUT", "/admin/config"),
            ("GET", "/sync/stores/S1/orders"),
        ] {
            let status = answers(&confirmed, method, path).await;
            assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{method} {path}");
        }
        for path in ["/ready", "/admin/stores", "/sync/stores/S1/config"] {
            assert_eq!(answers(&confirmed, "GET", path).await, StatusCode::OK);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_node_follows_what_the_database_says() {
        let confirmed = Confirmed::default();
        let answer = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let asked = answer.clone();
        let watching = tokio::spawn(confirmed.clone().watch(move || {
            let now = asked.load(Ordering::Relaxed);
            async move { Ok(now) }
        }));
        tokio::time::sleep(core::time::Duration::from_millis(100)).await;
        assert!(!confirmed.0.load(Ordering::Relaxed));
        answer.store(true, Ordering::Relaxed);
        tokio::time::sleep(core::time::Duration::from_millis(1_100)).await;
        assert!(confirmed.0.load(Ordering::Relaxed));
        watching.abort();
    }
}
