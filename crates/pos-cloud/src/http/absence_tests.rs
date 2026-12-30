// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The two refusals that are *not* the caller's fault, and the one property that separates them.
//!
//! Unlike the ULID and closed-set refusals, nothing here was wrong before — sixty-one absences
//! and forty-two outages were simply written out one at a time. So this earns two tests, not six:
//! the status codes, because `NotFound` and `Unavailable` differ in whether a client should
//! **retry**, and that is the distinction deriving the code from [`ErrorStatus::http_code`]
//! exists to keep. A `503` answered as a `400` would stop a client retrying something that would
//! have succeeded on its own.
//!
//! That neither carries a `details` array is asserted over HTTP in `tests/cloud.rs`, where the
//! body can be read.

use super::{no_published_configuration, not_found, service_unavailable};
use axum::http::StatusCode;

/// An absent entity is the caller's answer, not its fault, and it is terminal.
#[test]
fn an_absence_is_a_terminal_404() {
    assert_eq!(not_found("employee").status(), StatusCode::NOT_FOUND);
    assert_eq!(
        no_published_configuration().status(),
        StatusCode::NOT_FOUND,
        "the store exists; what is missing is a published version"
    );
}

/// An outage is **retryable**, which is the whole reason it is a different `ErrorStatus`.
#[test]
fn an_outage_is_a_retryable_503() {
    assert_eq!(
        service_unavailable("configuration").status(),
        StatusCode::SERVICE_UNAVAILABLE,
        "not 400: the request was fine and retrying it may work"
    );
}
