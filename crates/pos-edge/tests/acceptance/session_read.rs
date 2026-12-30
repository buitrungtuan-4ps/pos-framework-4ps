// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What the session read tells a till of its store and of who is signed in.

use axum::http::StatusCode;
use pos_core::permission::{Permission, PermissionSet};
use pos_edge::{EdgeSession, RoleIds, StaffAuth};
use pos_proto::SalesChannel;
use pos_proto::ids::{MenuItemId, TableId};
use pos_proto::menu::{MenuBook, MenuCatalog, MenuEntry};
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;
use serde_json::{Value, json};

use super::{
    ITEM, STAFF_CODE, STAFF_PIN, Store, UNIT_PRICE, a_store, a_store_where, catalog, hash_of, post,
    read, send, vnd,
};

/// The same store with tips turned off, for the half of the tip contract that matters more: a till
/// told there is no tip to ask for.
async fn a_store_without_tips() -> Store {
    a_store_where(|session| {
        // Rebuilt from `NONE` rather than by clearing one bit, because `CapabilityContext` is a
        // bitset with no remove — and naming what stays is the honest way to say "everything except
        // tips" anyway.
        let mut capabilities = pos_core::capability::CapabilityContext::NONE;
        for capability in pos_core::capability::Capability::ALL
            .iter()
            .copied()
            .filter(|capability| *capability != pos_core::capability::Capability::Tips)
        {
            capabilities.insert(capability);
        }
        session.with_capabilities(capabilities)
    })
    .await
}

/// The till learns the two published facts it has to obey: whether the store takes tips, and which
/// tender it accepts.
///
/// Before this, both were live in `EdgeSession` and read by nobody. The consequences were not
/// symmetric. `accepted_tender` made the till offer a method the edge would refuse, so a cash-only
/// store's refusal landed as a `400` in front of the guest. Tips were worse than a bad refusal:
/// with no entry field anywhere in the till, `tip_amount` was zero on **every** payment a real
/// store took, whatever the capability said — the domain half shipped and the operator half did
/// not.
///
/// Read through the composed router rather than by calling the handler, because the question is
/// whether the shipped binary serves them.
#[tokio::test]
async fn the_till_is_told_whether_the_store_takes_tips_and_what_tender_it_accepts() {
    let store = a_store().await;
    let (status, menu) = send(
        store.app.clone(),
        Some(&store.token),
        "GET",
        "/api/menu",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // `bootstrap()` turns Tips on (pos-core `capability.rs`), so this store takes them and the till
    // is told so. The false case is the one below.
    assert_eq!(
        menu["tips_enabled"],
        Value::Bool(true),
        "the till must be told whether a tip is even allowed"
    );
    // No `tender` node published, so nothing is restricted — and `null` says exactly that, rather
    // than listing all seven methods. A store that restricts nothing keeps accepting a method added
    // to the enum later without a config change.
    assert_eq!(
        menu["accepted_tender"],
        Value::Null,
        "an unrestricted store publishes no list, and null is not an empty list"
    );
}

/// And the false case, which is the one that matters: a store with tips off says so, so the till
/// shows no tip entry instead of offering something `decide_bill` will refuse.
#[tokio::test]
async fn a_store_with_tips_off_tells_the_till_not_to_ask_for_one() {
    let store = a_store_without_tips().await;
    let (status, menu) = send(
        store.app.clone(),
        Some(&store.token),
        "GET",
        "/api/menu",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        menu["tips_enabled"],
        Value::Bool(false),
        "with the capability off the till is told there is no tip to take"
    );
}

/// The till is told the store's tip keys (ADR-0160 decision 2): five, ten and fifteen percent until
/// the store sets its own, and then its own, in order, with a key it set to `0` left out.
#[tokio::test]
async fn the_till_is_told_the_stores_tip_keys_in_order_without_the_ones_it_hid() {
    let unset = read(&a_store().await, "/api/menu").await;
    assert_eq!(unset["tip_percents"], json!([5, 10, 15]));

    let store = a_store_where(|mut session| {
        session.tender_keys.first_tip_percent = Some(10);
        session.tender_keys.second_tip_percent = Some(0);
        session.tender_keys.third_tip_percent = Some(20);
        session
    })
    .await;
    assert_eq!(
        read(&store, "/api/menu").await["tip_percents"],
        json!([10, 20])
    );
}

/// The till is told how many guests the store's even split offers (ADR-0160 decision 2): six until
/// the store sets its own, and then its own.
#[tokio::test]
async fn the_till_is_told_how_many_ways_the_store_splits_a_bill_evenly() {
    let unset = read(&a_store().await, "/api/menu").await;
    assert_eq!(unset["split_ways_max"], json!(6));

    let store = a_store_where(|mut session| {
        session.tender_keys.split_ways_max = Some(12);
        session
    })
    .await;
    assert_eq!(read(&store, "/api/menu").await["split_ways_max"], json!(12));
}

/// The till reads a channel's own price book by naming it (ADR-0066), so the counter's buttons
/// show the takeaway price its lines are charged at. With no channel named the route serves the
/// store's own, as it always has, and a channel the edge does not know is refused.
#[tokio::test]
async fn the_menu_read_serves_the_price_book_of_the_channel_it_names() {
    let takeaway = MenuCatalog::new().with(MenuEntry::new(
        MenuItemId::new(Ulid::from_u128(ITEM)),
        DisplayName::new("Margherita"),
        vnd(140_000),
        EdgeSession::standard_tax_class(),
    ));
    let book = MenuBook::new()
        .with(SalesChannel::DineIn, catalog())
        .with(SalesChannel::Takeaway, takeaway);
    let store = a_store_where(|session| session.with_menu_book(book)).await;
    let price_of = |menu: &Value| menu["items"][0]["unit_price"]["amount_minor"].clone();

    let own = read(&store, "/api/menu").await;
    assert_eq!(price_of(&own), UNIT_PRICE, "the store's own channel");
    let counter = read(&store, "/api/menu?channel=SALES_CHANNEL_TAKEAWAY").await;
    assert_eq!(price_of(&counter), 140_000, "takeaway's own price");

    for unknown in ["SALES_CHANNEL_SPACESHIP", "SALES_CHANNEL_UNSPECIFIED"] {
        let (status, body) = send(
            store.app.clone(),
            Some(&store.token),
            "GET",
            &format!("/api/menu?channel={unknown}"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{unknown}: {body}");
    }
}

/// A paired device with nobody signed in may sign someone in, and may do nothing else.
///
/// The split is the whole point of the two-gate design (ADR-0084): a till at the start of a shift
/// has a valid device token and no actor, and must not be able to sell under a forged one.
#[tokio::test]
async fn a_paired_device_with_no_one_signed_in_can_only_sign_in() {
    let store = a_store().await;
    let table = TableId::new(Ulid::from_u128(703));

    // Sign the person out again, leaving the device paired but empty-handed.
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/session/sign-out",
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "the sign-out route is mounted, and has nothing to say back"
    );

    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        &format!("/api/tables/{table}/seat"),
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "a paired but signed-out device is refused a command, not merely unauthorised"
    );

    // And the way back in is open.
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/session/sign-in",
        Some(json!({ "code": STAFF_CODE, "pin": STAFF_PIN })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the device can sign someone back in"
    );
}

const ROLE_A: &str = "01J00000000000000000000R01";

const ROLE_B: &str = "01J00000000000000000000R02";

/// The session read tells the till what the signed-in person may do, and whether the store enforces
/// it ([ADR-0158](../../../../docs/adr/0158-the-till-enforces-each-persons-own-permissions.md) decision 6),
/// so the till can hide a control and ask for an approver before it sends.
#[tokio::test]
async fn the_session_read_says_what_the_signed_in_person_may_do() {
    let store = a_store_where(|mut session| {
        session.permissions_enforced = true;
        session.staff.insert_with_roles(
            STAFF_CODE,
            StaffAuth {
                employee_id: Some(pos_proto::ids::EmployeeId::new(Ulid::from_u128(11))),
                permissions: PermissionSet::EMPTY
                    .with(Permission::ManageTables)
                    .with(Permission::AddLine),
                permissions_with_approval: PermissionSet::EMPTY.with(Permission::VoidFiredLine),
                discount_ceiling: None,
                pin_phc: Some(hash_of(STAFF_PIN)),
            },
            RoleIds::from_published(&[ROLE_B.to_owned(), ROLE_A.to_owned()]),
        );
        session
    })
    .await;

    let session = read(&store, "/api/session").await;
    assert_eq!(session["signed_in"], json!(true));
    assert_eq!(session["permissions_enforced"], json!(true));
    assert_eq!(
        session["permissions"],
        json!(["sales.line.add", "sales.table.manage"]),
        "what the person holds directly, sorted"
    );
    assert_eq!(
        session["permissions_with_approval"],
        json!(["sales.line.void_fired"])
    );
    // And which roles they hold, sorted, for the till to choose its screens by (ADR-0213).
    assert_eq!(session["role_ids"], json!([ROLE_A, ROLE_B]));

    // Signed out, the lists are empty and the switch is still said.
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/session/sign-out",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let signed_out = read(&store, "/api/session").await;
    assert_eq!(signed_out["signed_in"], json!(false));
    assert_eq!(signed_out["permissions_enforced"], json!(true));
    assert_eq!(signed_out["permissions"], json!([]));
    assert_eq!(signed_out["role_ids"], json!([]));
}

/// The session read tells the till when it locks (ADR-0160): the store's `idle_lock_seconds`,
/// whoever is signed in, and `0` — never — where the store publishes none, as every till ran before.
#[tokio::test]
async fn the_session_read_says_when_the_till_locks() {
    let store = a_store_where(|session| session).await;
    let session = read(&store, "/api/session").await;
    assert_eq!(
        session["idle_lock_seconds"],
        json!(0),
        "a store that sets none never locks"
    );

    let mut locking = (*store.edge.session()).clone();
    locking.session_settings = pos_proto::session::PublishedSession {
        idle_lock_seconds: Some(120),
        ..pos_proto::session::PublishedSession::default()
    };
    store.edge.apply_session(locking);
    let session = read(&store, "/api/session").await;
    assert_eq!(session["signed_in"], json!(true));
    assert_eq!(session["idle_lock_seconds"], json!(120));

    // Signed out, the till still learns it: the lock is the store's, not the person's.
    let (status, _) = post(
        store.app.clone(),
        Some(&store.token),
        "/api/session/sign-out",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let signed_out = read(&store, "/api/session").await;
    assert_eq!(signed_out["signed_in"], json!(false));
    assert_eq!(signed_out["idle_lock_seconds"], json!(120));
}

/// The session read tells the Shift screen what float to fill in (ADR-0160 decision 2): the
/// store's `shift.opening_float_minor`, whoever is signed in, and `0` — nothing — where the store
/// publishes none, as every Shift screen opened before.
#[tokio::test]
async fn the_session_read_says_what_float_the_shift_screen_fills_in() {
    let store = a_store_where(|session| session).await;
    let session = read(&store, "/api/session").await;
    assert_eq!(
        session["opening_float_minor"],
        json!(0),
        "a store that sets none fills in nothing"
    );

    let mut floated = (*store.edge.session()).clone();
    floated.shift = pos_proto::shift::PublishedShift {
        opening_float_minor: Some(500_000),
        ..pos_proto::shift::PublishedShift::default()
    };
    store.edge.apply_session(floated);
    let session = read(&store, "/api/session").await;
    assert_eq!(session["signed_in"], json!(true));
    assert_eq!(session["opening_float_minor"], json!(500_000));
}
