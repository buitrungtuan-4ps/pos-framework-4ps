// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A request that may change something finishes even if its device goes away
//! ([ADR-0346](../../../../docs/adr/0346-a-store-runs-one-command-at-a-time-and-finishes-what-it-starts.md)
//! decision 5).
//!
//! A handler runs inside its connection, so a device that disconnects, or the deadline
//! ([`super::time_out`]), used to stop it at whatever it was waiting for, a commit included: the event
//! was stored and the running store never knew. Here the handler runs in a task of its own, which the
//! request waits for. Giving up on the request gives up on the answer and nothing else.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::extract::Request;
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use tracing::Instrument as _;

/// The requests that may change something and have not finished. One count for the process, which
/// serves one store.
static RUNNING: AtomicUsize = AtomicUsize::new(0);

/// How long a stop waits for them: far past a payment's commit, receipt and drawer, and short enough
/// that the last drain still fits in the time a service manager gives a stop.
pub const STOP_WAITS: Duration = Duration::from_secs(10);

/// Counts one running request for as long as it lives, a panic included.
struct Counted;

impl Counted {
    fn new() -> Self {
        RUNNING.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Runs every request that may change something to its end. Applied to the **fully merged**
/// application, inside [`super::time_out`], so the deadline cuts off the wait and not the work.
pub fn finish_writes(app: Router) -> Router {
    app.layer(axum::middleware::from_fn(to_its_end))
}

async fn to_its_end(request: Request, next: Next) -> Response {
    if matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    ) {
        return next.run(request).await;
    }
    let counted = Counted::new();
    let work = async move {
        let _counted = counted;
        next.run(request).await
    };
    match tokio::spawn(work.in_current_span()).await {
        Ok(response) => response,
        Err(error) => {
            tracing::error!(%error, "a request's handler stopped before it answered");
            super::refusal(
                StatusCode::INTERNAL_SERVER_ERROR,
                "INTERNAL",
                "the edge could not finish the request".to_owned(),
            )
        }
    }
}

/// Waits, at most `limit`, for the requests still running after the server stopped taking new ones:
/// a stop right after a payment waits for its commit, its receipt and its drawer.
pub async fn writes_finished(limit: Duration) {
    let all_done = async {
        while RUNNING.load(Ordering::SeqCst) > 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    if tokio::time::timeout(limit, all_done).await.is_err() {
        tracing::warn!("the edge stopped with a request still running");
    }
}
