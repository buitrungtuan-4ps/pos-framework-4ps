// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A device the composed edge admits, revokes or does not know.

use axum::http::StatusCode;
use pos_core::permission::{Permission, PermissionSet};
use pos_edge::StaffAuth;
use pos_proto::ClockSource;
use pos_proto::ulid::Ulid;
use serde_json::{Value, json};

use super::{STAFF_CODE, STAFF_PIN, Store, a_store_where, hash_of, post, send};

/// The PIN lockout counts against the store's own numbers from its `session` node
/// ([ADR-0160](../../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)),
/// read from the live configuration at each attempt: a number published while the store trades
/// applies from the next attempt, with no restart.
#[tokio::test]
async fn sign_in_locks_out_after_the_stores_own_number_of_wrong_pins() {
    let store = a_store_where(|session| session).await;
    let wrong = || {
        post(
            store.app.clone(),
            Some(&store.token),
            "/api/session/sign-in",
            Some(json!({ "code": STAFF_CODE, "pin": "1357" })),
        )
    };

    // Nothing published: five attempts, as every store had.
    let (status, refused) = wrong().await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(refused, json!({ "outcome": "wrong", "remaining": 4 }));

    // The console publishes three. The one failure already counted is weighed against it.
    let mut strict = (*store.edge.session()).clone();
    strict.session_settings = pos_proto::session::PublishedSession {
        lockout_attempts: Some(3),
        lockout_minutes: Some(10),
        ..pos_proto::session::PublishedSession::default()
    };
    store.edge.apply_session(strict);

    let (_, refused) = wrong().await;
    assert_eq!(refused, json!({ "outcome": "wrong", "remaining": 1 }));
    let (status, locked) = wrong().await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        locked["outcome"],
        json!("locked_out"),
        "the third wrong PIN locks the badge out"
    );

    // Locked for the store's ten minutes, and the right PIN does not get through meanwhile.
    let until = locked["locked_until_ms"].as_i64().expect("an instant");
    let now = pos_edge::SystemClock.now().as_milliseconds_since_epoch();
    assert!(
        (9 * 60_000..=10 * 60_000).contains(&(until - now)),
        "locked for ten minutes from now, not five: {until} - {now}"
    );
    let (status, still) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/session/sign-in",
        Some(json!({ "code": STAFF_CODE, "pin": STAFF_PIN })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(still["outcome"], json!("locked_out"));
}

/// A store with a manager — somebody who may manage devices — signed in on its one device.
async fn a_store_with_a_manager_signed_in() -> Store {
    const MANAGER_CODE: &str = "M01";
    let store = a_store_where(|mut session| {
        session.staff.insert(
            MANAGER_CODE,
            StaffAuth {
                employee_id: Some(pos_proto::ids::EmployeeId::new(Ulid::from_u128(12))),
                permissions: PermissionSet::EMPTY.with(Permission::ManageDevices),
                permissions_with_approval: PermissionSet::EMPTY,
                discount_ceiling: None,
                pin_phc: Some(hash_of(STAFF_PIN)),
            },
        );
        session
    })
    .await;
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/session/sign-in",
        Some(json!({ "code": MANAGER_CODE, "pin": STAFF_PIN })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the manager signs in");
    store
}

/// Retiring a device is reachable on the composed router, and a retired token stops working
/// immediately (ADR-0091). Retiring needs a signed-in person who may manage devices (ADR-0158
/// decision 8), so a manager signs in first.
#[tokio::test]
async fn a_revoked_device_is_refused_by_the_composed_edge() {
    let store = a_store_with_a_manager_signed_in().await;

    let (status, devices) = send(
        store.app.clone(),
        Some(&store.token),
        "GET",
        "/api/pair/devices",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the devices route is mounted");
    assert_eq!(devices["devices"], 1, "one device is paired");
    // O1: the list, not just the count — `revoke` takes a device id, and this is the only surface
    // that hands one out. The caller's own row is marked so an operator does not retire the tablet
    // in their hand while looking for the one that walked out.
    let paired = devices["paired"]
        .as_array()
        .expect("the paired devices are listed");
    assert_eq!(paired.len(), 1, "the one paired device is named");
    assert_eq!(
        paired[0]["this_device"], true,
        "the requesting device is marked as itself"
    );
    assert!(
        paired[0]["device_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty()),
        "the device id is what revoke takes back"
    );
    assert!(
        paired[0]["paired_at_ms"].as_i64().is_some(),
        "and when it paired, which is how an operator tells the tills apart"
    );

    // Retiring by id is the ordinary path: name the lost tablet, leave everyone else trading.
    let this_device = paired[0]["device_id"]
        .as_str()
        .expect("a device id")
        .to_owned();
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/pair/revoke",
        Some(json!({ "device_id": "00000000000000000000000000" })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "revoking a device that is not paired is a no-op, not an error"
    );
    let (status, devices) = send(
        store.app.clone(),
        Some(&store.token),
        "GET",
        "/api/pair/devices",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "this device is untouched");
    assert_eq!(
        devices["paired"][0]["device_id"], this_device,
        "retiring a stranger did not retire the caller"
    );

    // Break glass: retire every device.
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/pair/revoke",
        Some(json!({})),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "the revoke route is mounted"
    );

    let (status, _) = send(
        store.app.clone(),
        Some(&store.token),
        "GET",
        "/api/pair/devices",
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "the retired token stops working at once"
    );
}

/// Pairs a second device on `store` the way a till is paired — the signed-in manager mints a code
/// and the new device redeems it — and returns its token. Nobody signs in on it.
async fn a_second_device(store: &Store) -> String {
    let (status, minted) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/pair/codes",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the manager mints a code");
    let code = Some(json!({ "code": minted["code"] }));
    let (_, paired) = post(store.app.clone(), None, "/api/pair", code).await;
    paired["device_token"]
        .as_str()
        .expect("the code pairs a second device")
        .to_owned()
}

/// Asks POS Station's token probe, `GET /api/pair/this_device`, with `token`.
async fn probe(store: &Store, token: &str) -> (StatusCode, Value) {
    send(
        store.app.clone(),
        Some(token),
        "GET",
        "/api/pair/this_device",
        None,
    )
    .await
}

/// POS Station's token probe answers for the calling token alone, with nobody signed in
/// ([ADR-0158](../../../../docs/adr/0158-the-till-enforces-each-persons-own-permissions.md) decision 8,
/// step 1).
///
/// Two devices are paired and nobody signs in on the second. Each probe names its caller and no
/// other device, which is what lets the list be gated later without taking away a Station's way to
/// ask about itself. The second device's `200` shows the probe is not behind the signed-in gate on
/// the composed edge, where it would answer `403`.
#[tokio::test]
async fn the_token_probe_answers_for_the_caller_alone_with_nobody_signed_in() {
    let store = a_store_with_a_manager_signed_in().await;
    let second_token = a_second_device(&store).await;

    // Each device's id and pairing instant, from the list.
    let (_, devices) = send(
        store.app.clone(),
        Some(&store.token),
        "GET",
        "/api/pair/devices",
        None,
    )
    .await;
    let rows = devices["paired"]
        .as_array()
        .expect("the devices are listed");
    assert_eq!(rows.len(), 2, "two devices are paired");
    let row = |this_device: bool| {
        rows.iter()
            .find(|row| row["this_device"] == this_device)
            .expect("each device has a row")
    };
    let (first_row, second_row) = (row(true), row(false));

    for (token, own, other) in [
        (store.token.as_str(), first_row, second_row),
        (second_token.as_str(), second_row, first_row),
    ] {
        let (status, answer) = probe(&store, token).await;
        assert_eq!(status, StatusCode::OK, "accepted, signed in or not");
        let fields: Vec<&str> = answer
            .as_object()
            .expect("a JSON object")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            fields,
            ["accepted", "device_id", "pair_time"],
            "the caller and nothing else"
        );
        assert_eq!(answer["accepted"], true);
        assert_eq!(answer["device_id"], own["device_id"], "the caller's own id");
        let pair_time: pos_proto::time::Timestamp = answer["pair_time"]
            .as_str()
            .and_then(|text| text.parse().ok())
            .expect("pair_time is RFC 3339");
        assert_eq!(
            Some(pair_time.as_milliseconds_since_epoch()),
            own["paired_at_ms"].as_i64(),
            "the instant the list gives for the same device"
        );
        let other_id = other["device_id"].as_str().expect("a device id");
        assert!(
            !answer.to_string().contains(other_id),
            "no other device: {answer}"
        );
    }
}

/// The probe refuses `401` a token the edge never issued, well-formed or not, and one it retired —
/// at once, and without touching the device that retired it.
#[tokio::test]
async fn the_token_probe_refuses_an_unknown_or_retired_token() {
    let store = a_store_with_a_manager_signed_in().await;
    let second_token = a_second_device(&store).await;

    for unknown in ["0123456789abcdef0123456789abcdef", "not-a-token"] {
        assert_eq!(
            probe(&store, unknown).await.0,
            StatusCode::UNAUTHORIZED,
            "{unknown} is refused"
        );
    }

    let (_, answer) = probe(&store, &second_token).await;
    let retire = Some(json!({ "device_id": answer["device_id"] }));
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/pair/revoke",
        retire,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "the manager retires the second device"
    );
    assert_eq!(
        probe(&store, &second_token).await.0,
        StatusCode::UNAUTHORIZED,
        "a retired token"
    );
    assert_eq!(
        probe(&store, &store.token).await.0,
        StatusCode::OK,
        "the device that retired it"
    );
}
