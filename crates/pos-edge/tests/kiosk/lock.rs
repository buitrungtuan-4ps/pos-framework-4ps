// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A kiosk is locked to its network address (ADR-0283 decision 2, finding K2).

use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt;

use super::{KIOSK_TERMINAL, MANAGER_PIN, Store, id, store};

/// `send`, from the TCP peer `last` on the store's LAN.
async fn from(
    store: &Store,
    last: u8,
    token: &str,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Option<String>) {
    let mut request = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"))
        .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
        .expect("request builds");
    let peer = std::net::SocketAddr::from(([192, 168, 1, last], 50_000));
    request
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(peer));
    let response = store
        .app
        .clone()
        .oneshot(request)
        .await
        .expect("router responds");
    let reason = response
        .headers()
        .get("pos-error-reason")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    (response.status(), reason)
}

/// ADR-0283 decision 2 (finding K2): a kiosk acts only from its first address; its token copied to
/// another machine is refused; a manager binding it again moves the lock.
#[tokio::test]
async fn a_kiosk_is_locked_to_its_address_until_a_manager_binds_it_again() {
    let store = store().await;
    let moved = (StatusCode::FORBIDDEN, Some("KIOSK_DEVICE_MOVED".to_owned()));
    assert_eq!(
        from(&store, 20, &store.kiosk, "POST", "/api/session/kiosk", None)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        from(&store, 20, &store.kiosk, "GET", "/api/menu", None)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        from(&store, 99, &store.kiosk, "GET", "/api/menu", None).await,
        moved
    );
    assert_eq!(
        from(&store, 99, &store.kiosk, "POST", "/api/session/kiosk", None).await,
        moved
    );
    // Another device is not locked by the kiosk's lock.
    assert_eq!(
        from(&store, 99, &store.counter, "GET", "/api/session", None)
            .await
            .0,
        StatusCode::OK
    );

    // A manager is not locked out: they sign in on the kiosk and bind it again where it now is.
    let leave = json!({ "code": "MGR-1", "pin": MANAGER_PIN });
    assert_eq!(
        from(
            &store,
            99,
            &store.kiosk,
            "POST",
            "/api/session/sign-in",
            Some(leave)
        )
        .await
        .0,
        StatusCode::OK
    );
    let bind = json!({ "agent_device_id": id(KIOSK_TERMINAL).to_string() });
    assert_eq!(
        from(
            &store,
            99,
            &store.kiosk,
            "POST",
            "/api/print/agent",
            Some(bind)
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        from(
            &store,
            99,
            &store.kiosk,
            "POST",
            "/api/session/sign-out",
            None
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        from(&store, 99, &store.kiosk, "POST", "/api/session/kiosk", None)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        from(&store, 20, &store.kiosk, "GET", "/api/menu", None).await,
        moved
    );
}
