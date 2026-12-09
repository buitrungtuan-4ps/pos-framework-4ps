// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Voiding a line and a bill, with the manager PIN the permission registry has always demanded
//! ([ADR-0115](../../../docs/adr/0115-reason-codes-are-a-managed-list.md), roadmap B2.2).
//!
//! `docs/pos-spec.md` §11 item 2 makes a mandatory reason from a cloud-managed list one of the six
//! fraud controls, and §11.4 makes the manager-PIN override another. Both were declared and neither
//! ran: `Permission::VoidFiredLine` and `Permission::VoidBill` carried `pin: true`,
//! `pos_core::decide_line` checked `Grant::pin_required` against a `pin_verified` argument — and
//! **nothing in the tree ever called it**, so the only act that could reach the check was one that
//! never happened. `security.permission.overridden`, declared precisely because the override "had no
//! auditable record at all", had no producer either.
//!
//! These cases are the enforcement: the reason must come from the synced list, the fired line needs
//! a manager, the manager's approval is recorded as its own event, and a void survives a restart.

use std::num::NonZeroU32;
use std::sync::Arc;

use pos_core::decision::Actor;
use pos_core::permission::{Permission, PermissionSet};
use pos_edge::{
    AppError, Approval, Edge, EdgeSession, InMemoryReceipts, StaffAuth, StaffRoster, StoreIdentity,
};
use pos_fakes::FakeStore;
use pos_fakes::executor::run_ready;
use pos_ports::event_store::{EventQuery, EventStore};
use pos_proto::ids::{
    BillId, DeviceId, EmployeeId, MenuItemId, OrderLineId, ReasonCodeId, StationId, StoreId,
    TableId, TaxClassId,
};
use pos_proto::locale::{TaxRate, TaxRateTable};
use pos_proto::menu::{MenuCatalog, MenuEntry};
use pos_proto::money::{CurrencyCode, Money, Ratio};
use pos_proto::quantity::Quantity;
use pos_proto::reason_codes::{
    PublishedReasonCode, PublishedReasonCodes, ReasonAction, ReasonCode,
};
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;
use pos_proto::{BillState, OrderLineState, SalesChannel, TableState};

/// A fixed 16-byte salt, so a hashed fixture is deterministic. Never used in production.
const SALT: &[u8] = b"a-fixed-test-slt";

/// The signed-in server: they may take an order, and their role does **not** grant a fired-line
/// void. That is the whole point — a void they could do alone would not be a control.
fn server() -> Actor {
    Actor {
        employee_id: EmployeeId::new(Ulid::from_u128(10)),
        device_id: DeviceId::new(Ulid::from_u128(20)),
    }
}

fn manager_id() -> EmployeeId {
    EmployeeId::new(Ulid::from_u128(11))
}

fn vnd(minor: i64) -> Money {
    Money::new(CurrencyCode::VND, minor)
}

fn item() -> MenuItemId {
    MenuItemId::new(Ulid::from_u128(500))
}

fn table() -> TableId {
    TableId::new(Ulid::from_u128(42))
}

fn station() -> StationId {
    StationId::new(Ulid::from_u128(900))
}

fn class() -> TaxClassId {
    EdgeSession::standard_tax_class()
}

/// The reason a void cites, valid for both a line and a bill.
fn keyed_wrong() -> ReasonCodeId {
    ReasonCodeId::new(Ulid::from_u128(9_001))
}

/// A reason valid only for a *rejection* — the near miss that proves the list is per-action.
fn out_of_stock() -> ReasonCodeId {
    ReasonCodeId::new(Ulid::from_u128(9_002))
}

/// The manager's badge and PIN, as the till would collect them. Obviously fake.
const MANAGER_CODE: &str = "MGR-1";
const MANAGER_PIN: &str = "4417";

/// An Argon2id PHC for a test PIN, on a fixed salt — the same helper the other edge suites use.
fn hash_of(pin: &str) -> String {
    use argon2::Argon2;
    use argon2::password_hash::PasswordHasher as _;
    Argon2::default()
        .hash_password_with_salt(pin.as_bytes(), SALT)
        .expect("hash")
        .to_string()
}

fn approval() -> Approval {
    Approval {
        code: MANAGER_CODE.to_owned(),
        pin: MANAGER_PIN.to_owned(),
    }
}

/// A store that can price a dine-in line, holds two authored reasons, and has one manager on the
/// roster who may void a fired line and a bill.
fn session() -> EdgeSession {
    let menu = MenuCatalog::new().with(MenuEntry::new(
        item(),
        DisplayName::new("Margherita"),
        vnd(150_000),
        class(),
    ));
    let rates = TaxRateTable::new().with(class(), SalesChannel::DineIn, TaxRate::from_percent(10));
    let reasons = PublishedReasonCodes::from_parts(vec![
        PublishedReasonCode::new(
            keyed_wrong(),
            ReasonCode::new("KEYED_WRONG"),
            DisplayName::new("Keyed in error"),
            vec![ReasonAction::VoidLine, ReasonAction::VoidBill],
        ),
        PublishedReasonCode::new(
            out_of_stock(),
            ReasonCode::new("OUT_OF_STOCK"),
            DisplayName::new("Out of stock"),
            vec![ReasonAction::RejectOrder],
        ),
    ]);
    let mut staff = StaffRoster::new();
    staff.insert(
        MANAGER_CODE,
        StaffAuth {
            employee_id: Some(manager_id()),
            permissions: PermissionSet::EMPTY
                .with(Permission::VoidFiredLine)
                .with(Permission::VoidBill),
            permissions_with_approval: PermissionSet::EMPTY,
            discount_ceiling: None,
            pin_phc: Some(hash_of(MANAGER_PIN)),
        },
    );
    let mut session = EdgeSession::bootstrap()
        .with_menu(menu)
        .with_tax_rates(rates);
    session.reason_codes = reasons;
    session.staff = staff;
    session
}

fn edge_over(store: FakeStore) -> Edge<FakeStore> {
    Edge::new(
        store,
        StoreIdentity::for_store(StoreId::new(Ulid::from_u128(1))),
        session(),
        Arc::new(InMemoryReceipts::new()),
    )
    .expect("seed the id generator")
}

fn a_line() -> pos_edge::LineDraft {
    pos_edge::LineDraft {
        menu_item_id: item(),
        display_name: DisplayName::new("Margherita"),
        quantity: Quantity::ONE,
        unit_price: vnd(150_000),
        line_total: vnd(150_000),
        tax_class_id: class(),
        tax_rate: Ratio::basis_points(1_000).expect("a valid rate"),
        seat: None,
        course_id: None,
        modifier_menu_item_ids: Vec::new(),
        note_present: false,
    }
}

/// Seats a table and adds one line, returning it.
async fn a_seated_line(edge: &Edge<FakeStore>) -> OrderLineId {
    edge.seat_table(server(), table(), None)
        .await
        .expect("seats");
    edge.add_line(server(), table(), a_line())
        .await
        .expect("adds")
        .order_line_id
}

/// Every event type the store holds, in order — so a case can say what the log records.
async fn logged(store: &FakeStore) -> Vec<String> {
    let query = EventQuery::first(
        StoreId::new(Ulid::from_u128(1)),
        NonZeroU32::new(100).expect("a positive limit"),
    );
    store
        .read(&query)
        .await
        .expect("read the log")
        .into_iter()
        .map(|envelope| envelope.event_type.as_str().to_owned())
        .collect()
}

#[test]
fn an_unfired_line_is_an_ordinary_cancel_and_needs_no_manager() {
    // Nothing was made and no stock moved, so the person who took the order can take it back off.
    // Demanding a manager here would put a queue behind every mis-tap.
    run_ready(async {
        let edge = edge_over(FakeStore::default());
        let line = a_seated_line(&edge).await;

        let voided = edge
            .void_line(server(), line, keyed_wrong(), None)
            .await
            .expect("a server may cancel a line the kitchen never saw");

        assert_eq!(voided.state, OrderLineState::Voided);
    });
}

#[test]
fn a_fired_line_needs_a_manager_and_the_approval_is_its_own_event() {
    run_ready(async {
        let store = FakeStore::default();
        let edge = edge_over(store.clone());
        let line = a_seated_line(&edge).await;
        edge.fire_line(server(), line, Some(station()))
            .await
            .expect("fires");

        // Without a PIN: refused. This is the first time in the tree that `pin: true` has meant
        // anything — before roadmap B2.2 the flag was set, the domain checked it, and no caller
        // ever reached the check.
        let refused = edge.void_line(server(), line, keyed_wrong(), None).await;
        assert!(
            matches!(refused, Err(AppError::ApprovalRequired)),
            "a fired line needs a manager's PIN, got {refused:?}"
        );

        // A wrong PIN is refused the same way an unknown code is: the till learns nothing about who
        // could have approved.
        let wrong = edge
            .void_line(
                server(),
                line,
                keyed_wrong(),
                Some(&Approval {
                    code: MANAGER_CODE.to_owned(),
                    pin: "0000".to_owned(),
                }),
            )
            .await;
        assert!(matches!(wrong, Err(AppError::ApprovalRefused)));

        // The right PIN releases it, and the line is voided.
        let voided = edge
            .void_line(server(), line, keyed_wrong(), Some(&approval()))
            .await
            .expect("the manager authorises the void");
        assert_eq!(voided.state, OrderLineState::Voided);

        // Both events land, in one transaction: the void, and the override that authorised it. A log
        // holding the void alone would show an act nobody could have performed — which is exactly
        // what `security.permission.overridden` was declared for and had no producer of until now.
        let types = logged(&store).await;
        assert!(
            types.contains(&"sales.order_line.voided".to_owned()),
            "got {types:?}"
        );
        assert!(
            types.contains(&"security.permission.overridden".to_owned()),
            "the manager-PIN override is on the record, got {types:?}"
        );

        // And the refused attempts wrote nothing.
        assert_eq!(
            types
                .iter()
                .filter(|kind| *kind == "sales.order_line.voided")
                .count(),
            1,
            "the two refusals left no trace of a void, got {types:?}"
        );
    });
}

#[test]
fn a_void_must_cite_a_reason_the_store_holds_for_voiding() {
    // The near miss: `OUT_OF_STOCK` is a real, active, published entry — for *rejecting* a guest's
    // order. `applies_to` is what makes the list per-action, and a void that could cite any entry
    // would make the per-action tagging decorative.
    run_ready(async {
        let edge = edge_over(FakeStore::default());
        let line = a_seated_line(&edge).await;

        let refused = edge.void_line(server(), line, out_of_stock(), None).await;
        assert!(
            matches!(refused, Err(AppError::VoidReasonNotValid)),
            "got {refused:?}"
        );

        // An id the store's list does not hold at all is refused too.
        let unknown = edge
            .void_line(
                server(),
                line,
                ReasonCodeId::new(Ulid::from_u128(u128::MAX)),
                None,
            )
            .await;
        assert!(matches!(unknown, Err(AppError::VoidReasonNotValid)));
    });
}

#[test]
fn voiding_a_bill_always_needs_a_manager_and_a_settled_one_cannot_be_voided() {
    run_ready(async {
        let store = FakeStore::default();
        let edge = edge_over(store.clone());
        let line = a_seated_line(&edge).await;
        edge.fire_line(server(), line, Some(station()))
            .await
            .expect("fires");
        let bill = edge
            .open_bill(server(), table())
            .await
            .expect("opens a bill")
            .bill_id;

        // No unfired shape for a bill: it is money either way, so the PIN is required every time.
        let refused = edge.void_bill(server(), bill, keyed_wrong(), None).await;
        assert!(
            matches!(refused, Err(AppError::ApprovalRequired)),
            "got {refused:?}"
        );

        let state = edge
            .void_bill(server(), bill, keyed_wrong(), Some(&approval()))
            .await
            .expect("the manager authorises the void");
        assert_eq!(state, BillState::Voided);

        // A second void is refused by the bill machine — `Voided` is terminal — rather than
        // recording a second void of the same money.
        let again = edge
            .void_bill(server(), bill, keyed_wrong(), Some(&approval()))
            .await;
        assert!(
            matches!(again, Err(AppError::Domain(_))),
            "a voided bill cannot be voided twice, got {again:?}"
        );

        let types = logged(&store).await;
        assert_eq!(
            types
                .iter()
                .filter(|kind| *kind == "billing.bill.voided")
                .count(),
            1
        );
        assert!(types.contains(&"security.permission.overridden".to_owned()));
    });
}

#[test]
fn a_void_survives_a_restart() {
    // Both void events had no fold arm at all before this slice, so a box that restarted after a
    // void came back believing the line was still fired and the bill still open — it would have
    // re-fired the line to the kitchen and charged for it.
    run_ready(async {
        let store = FakeStore::default();
        let (line, bill) = {
            let edge = edge_over(store.clone());
            let line = a_seated_line(&edge).await;
            edge.fire_line(server(), line, Some(station()))
                .await
                .expect("fires");
            let bill = edge
                .open_bill(server(), table())
                .await
                .expect("opens a bill")
                .bill_id;
            edge.void_line(server(), line, keyed_wrong(), Some(&approval()))
                .await
                .expect("voids the line");
            edge.void_bill(server(), bill, keyed_wrong(), Some(&approval()))
                .await
                .expect("voids the bill");
            (line, bill)
        };

        let edge = edge_over(store.clone());
        edge.rebuild().await.expect("rebuilds from the log");
        assert_eq!(
            edge.line_state(line),
            Some(OrderLineState::Voided),
            "the voided line came back voided, not fired"
        );
        // The bill came back voided: settling it is refused by the machine rather than taking money
        // for a bill somebody cancelled.
        let settle = edge
            .void_bill(server(), bill, keyed_wrong(), Some(&approval()))
            .await;
        assert!(matches!(settle, Err(AppError::Domain(_))), "got {settle:?}");
        let _ = BillId::new(Ulid::from_u128(0));
    });
}

/// A void cancels the bill, **not the meal**: the table goes back to occupied and the order bills
/// again. The table used to stay `AWAITING_PAYMENT` for good, a state only a settle leaves, and a
/// voided bill cannot settle, so a cashier who voided the wrong bill had a table nobody could
/// bill, clean or seat again. A restart brought it back the same way.
#[test]
fn a_voided_bill_gives_the_table_back_and_the_order_bills_again() {
    run_ready(async {
        let store = FakeStore::default();
        let edge = edge_over(store.clone());
        a_seated_line(&edge).await;
        let first = edge
            .open_bill(server(), table())
            .await
            .expect("opens a bill")
            .bill_id;
        edge.void_bill(server(), first, keyed_wrong(), Some(&approval()))
            .await
            .expect("the manager voids it");

        assert_eq!(edge.table_state(table()), TableState::Occupied);
        assert_eq!(edge.live_orders().len(), 1, "the meal is still owed");
        let rebuilt = edge_over(store.clone());
        rebuilt.rebuild().await.expect("rebuilds from the log");
        assert_eq!(rebuilt.table_state(table()), TableState::Occupied);
        assert_eq!(rebuilt.live_orders().len(), 1);

        let second = edge
            .open_bill(server(), table())
            .await
            .expect("a fresh bill on the same table");
        assert_ne!(second.bill_id, first);
        let settled = edge
            .settle_bill(
                server(),
                second.bill_id,
                vec![pos_core::billing::Payment {
                    method: pos_proto::PaymentMethod::Cash,
                    tendered: vnd(165_000),
                    applied_to_bill: vnd(165_000),
                    tip: Money::zero(CurrencyCode::VND),
                }],
                None,
            )
            .await
            .expect("and it settles");
        assert_eq!(settled.table_state, Some(TableState::NeedsCleaning));
        assert!(edge.live_orders().is_empty());
    });
}

/// **A bill covers the lines it opened on, and no line after it.** A bill names what it covers when
/// it opens (ADR-0128 decision 9), so a line rung onto the table afterwards was on no bill: the
/// guest paid the old total, the line left with the table, and nobody was charged for it. The
/// counter has refused that since ADR-0146, and the floor refuses it now too. The way to order more
/// is the one a mistaken bill already had: void it, ring the dish, and the next bill covers both.
#[test]
fn a_table_whose_bill_is_open_takes_no_new_line_until_the_bill_is_voided() {
    run_ready(async {
        let store = FakeStore::default();
        let edge = edge_over(store.clone());
        a_seated_line(&edge).await;
        let bill = edge
            .open_bill(server(), table())
            .await
            .expect("opens a bill")
            .bill_id;
        let owed = edge.check_totals(table()).expect("the check reads");

        let refused = edge.add_line(server(), table(), a_line()).await;
        assert!(
            matches!(refused, Err(AppError::BillAlreadyOpen)),
            "a line after the bill is refused, got {refused:?}"
        );
        assert_eq!(
            edge.check_totals(table()).expect("reads"),
            owed,
            "the bill still says what it said"
        );
        let added = logged(&store)
            .await
            .iter()
            .filter(|event| *event == "sales.order_line.added")
            .count();
        assert_eq!(added, 1, "the refused line was never written");

        edge.void_bill(server(), bill, keyed_wrong(), Some(&approval()))
            .await
            .expect("the manager voids the bill");
        edge.add_line(server(), table(), a_line())
            .await
            .expect("and the second round goes on");
        let second = edge
            .open_bill(server(), table())
            .await
            .expect("a fresh bill")
            .bill_id;
        assert_eq!(
            edge.bill_totals(second).expect("reads").total_due,
            vnd(330_000),
            "which covers both pizzas, with their tax"
        );
    });
}

fn wrong_pin() -> Approval {
    Approval {
        code: MANAGER_CODE.to_owned(),
        pin: "0000".to_owned(),
    }
}

/// An instant long before any lockout the edge sets, which it sets from its own clock: a failure
/// counts whenever it happened, and a lockout set just now has not ended by then.
fn long_ago() -> pos_proto::time::Timestamp {
    pos_proto::time::Timestamp::from_milliseconds_since_epoch(1).expect("a valid instant")
}

/// Five wrong approval PINs in a row lock the manager out, as five wrong sign-in PINs do
/// (ADR-0030), and the right PIN is refused until the lockout ends. An approval prompt was the one
/// place a PIN could be guessed without limit.
#[test]
fn five_wrong_approval_pins_lock_the_manager_out() {
    run_ready(async {
        let edge = edge_over(FakeStore::default());
        let line = a_seated_line(&edge).await;
        edge.fire_line(server(), line, Some(station()))
            .await
            .expect("fires");

        for attempt in 1..=4 {
            let wrong = edge
                .void_line(server(), line, keyed_wrong(), Some(&wrong_pin()))
                .await;
            assert!(
                matches!(wrong, Err(AppError::ApprovalRefused)),
                "attempt {attempt}: {wrong:?}"
            );
        }
        let fifth = edge
            .void_line(server(), line, keyed_wrong(), Some(&wrong_pin()))
            .await;
        assert!(
            matches!(fifth, Err(AppError::ApproverLockedOut)),
            "the fifth wrong PIN locks: {fifth:?}"
        );

        let right = edge
            .void_line(server(), line, keyed_wrong(), Some(&approval()))
            .await;
        assert!(
            matches!(right, Err(AppError::ApproverLockedOut)),
            "the right PIN waits out the lockout too: {right:?}"
        );
        assert_eq!(edge.line_state(line), Some(OrderLineState::Fired));
    });
}

/// The approval prompt and the sign-in screen count against the same person: failures at one
/// lock the other, so neither is a way round the limit the other sets.
#[test]
fn approvals_and_sign_ins_share_one_count() {
    run_ready(async {
        let edge = edge_over(FakeStore::default());
        let line = a_seated_line(&edge).await;
        edge.fire_line(server(), line, Some(station()))
            .await
            .expect("fires");

        // Four wrong PINs at the sign-in screen...
        let lockout = edge.pin_lockout();
        for _ in 0..4 {
            let _ = lockout.record(
                manager_id(),
                false,
                long_ago(),
                pos_edge::LockoutPolicy::default(),
            );
        }
        // ...and the fifth at an approval prompt locks the manager out of both.
        let fifth = edge
            .void_line(server(), line, keyed_wrong(), Some(&wrong_pin()))
            .await;
        assert!(
            matches!(fifth, Err(AppError::ApproverLockedOut)),
            "got {fifth:?}"
        );
        assert!(matches!(
            lockout.authenticate(
                manager_id(),
                &hash_of(MANAGER_PIN),
                MANAGER_PIN,
                long_ago(),
                pos_edge::LockoutPolicy::default(),
            ),
            pos_edge::SignIn::LockedOut { .. }
        ));
    });
}

/// The right PIN clears the count, as a sign-in does, so a manager who mistypes once a shift is
/// never locked out by the fifth slip of the week.
#[test]
fn a_right_approval_pin_clears_the_count() {
    run_ready(async {
        let edge = edge_over(FakeStore::default());
        let first = a_seated_line(&edge).await;
        edge.fire_line(server(), first, Some(station()))
            .await
            .expect("fires");
        for _ in 0..4 {
            let wrong = edge
                .void_line(server(), first, keyed_wrong(), Some(&wrong_pin()))
                .await;
            assert!(matches!(wrong, Err(AppError::ApprovalRefused)));
        }
        edge.void_line(server(), first, keyed_wrong(), Some(&approval()))
            .await
            .expect("the right PIN still works on the fourth miss");

        let next = edge
            .add_line(server(), table(), a_line())
            .await
            .expect("adds")
            .order_line_id;
        edge.fire_line(server(), next, Some(station()))
            .await
            .expect("fires");
        let wrong = edge
            .void_line(server(), next, keyed_wrong(), Some(&wrong_pin()))
            .await;
        assert!(
            matches!(wrong, Err(AppError::ApprovalRefused)),
            "a fresh count: one miss is not a lockout, got {wrong:?}"
        );
    });
}

/// ADR-0263: a line the kitchen never saw comes off the order with no reason and no manager, as
/// its own event; a restart keeps it off; and a sent line is never removable, only voided.
#[test]
fn an_unsent_line_is_removed_without_a_reason_and_a_sent_one_is_not() {
    run_ready(async {
        let store = FakeStore::default();
        let (removed, sent) = {
            let edge = edge_over(store.clone());
            let removed = a_seated_line(&edge).await;
            let gone = edge
                .remove_line(server(), removed)
                .await
                .expect("the person who took the order takes it back off");
            assert_eq!(gone.state, OrderLineState::Voided);

            let sent = edge
                .add_line(server(), table(), a_line())
                .await
                .expect("adds")
                .order_line_id;
            edge.fire_line(server(), sent, Some(station()))
                .await
                .expect("fires");
            let refused = edge.remove_line(server(), sent).await;
            assert!(
                matches!(refused, Err(AppError::Domain(_))),
                "a sent line is a void, with its reason, got {refused:?}"
            );
            (removed, sent)
        };

        let types = logged(&store).await;
        assert!(
            types.contains(&"sales.order_line.removed".to_owned()),
            "got {types:?}"
        );
        assert!(
            !types.contains(&"sales.order_line.voided".to_owned()),
            "a removal is not a void, got {types:?}"
        );

        let edge = edge_over(store.clone());
        edge.rebuild().await.expect("rebuilds from the log");
        assert_eq!(edge.line_state(removed), Some(OrderLineState::Voided));
        assert_eq!(edge.line_state(sent), Some(OrderLineState::Fired));
    });
}

/// The ids of the lines the live read lists, across every open order.
fn live_line_ids(edge: &Edge<FakeStore>) -> Vec<OrderLineId> {
    edge.live_orders()
        .into_iter()
        .flat_map(|order| order.lines.into_iter().map(|line| line.order_line_id))
        .collect()
}

/// A removed line was never on the order for anyone, so the live read a till rebuilds from leaves
/// it out, before a restart and after; a void of an unsent line, with its reason, stays listed
/// as `VOIDED` for the till to strike through.
#[test]
fn the_live_read_leaves_a_removed_line_out_and_keeps_a_void() {
    run_ready(async {
        let store = FakeStore::default();
        let (removed, voided, kept) = {
            let edge = edge_over(store.clone());
            let removed = a_seated_line(&edge).await;
            let voided = edge
                .add_line(server(), table(), a_line())
                .await
                .expect("adds")
                .order_line_id;
            let kept = edge
                .add_line(server(), table(), a_line())
                .await
                .expect("adds")
                .order_line_id;
            edge.remove_line(server(), removed).await.expect("removes");
            edge.void_line(server(), voided, keyed_wrong(), None)
                .await
                .expect("an unsent line can still be voided with a reason");
            (removed, voided, kept)
        };

        let edge = edge_over(store.clone());
        edge.rebuild().await.expect("rebuilds from the log");
        let listed = live_line_ids(&edge);
        assert!(!listed.contains(&removed), "got {listed:?}");
        assert!(listed.contains(&voided), "got {listed:?}");
        assert!(listed.contains(&kept), "got {listed:?}");
    });
}

/// The same on the live path, with no restart between the removal and the read.
#[test]
fn a_line_removed_now_leaves_the_live_read_at_once() {
    run_ready(async {
        let edge = edge_over(FakeStore::default());
        let removed = a_seated_line(&edge).await;
        assert!(live_line_ids(&edge).contains(&removed));
        edge.remove_line(server(), removed).await.expect("removes");
        assert!(!live_line_ids(&edge).contains(&removed));
    });
}
