// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A store runs one command at a time and finishes what it starts
//! ([ADR-0346](../../../docs/adr/0346-a-store-runs-one-command-at-a-time-and-finishes-what-it-starts.md)):
//! two settles of one bill at the same moment record one sale, a log that already holds two counts one,
//! and a request whose device goes away is carried to its end.
//!
//! Against the real SQLite store, whose commits suspend: over the fakes no command ever waits, so two
//! never overlap.

use std::num::NonZeroU32;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::Request;
use axum::routing::post;
use pos_core::billing::Payment;
use pos_core::decision::Actor;
use pos_edge::http::{finish_writes, writes_finished};
use pos_edge::{Edge, EdgeSession, InMemoryReceipts, StoreIdentity};
use pos_fakes::FakeStore;
use pos_ports::event_store::{EventQuery, EventStore};
use pos_ports::subject_store::SubjectStore;
use pos_ports::{Transactional, TxContext as _};
use pos_proto::ids::{BillId, DeviceId, EmployeeId, EventId, MenuItemId, StoreId, TableId};
use pos_proto::locale::{TaxRate, TaxRateTable};
use pos_proto::money::{CurrencyCode, Money, Ratio};
use pos_proto::quantity::Quantity;
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;
use pos_proto::{PaymentMethod, SalesChannel};
use store_sqlite::SqliteStore;
use tower::ServiceExt as _;

const BILLS: u128 = 25;

fn server() -> Actor {
    Actor {
        employee_id: EmployeeId::new(Ulid::from_u128(10)),
        device_id: DeviceId::new(Ulid::from_u128(20)),
    }
}

fn vnd(minor: i64) -> Money {
    Money::new(CurrencyCode::VND, minor)
}

fn store_id() -> StoreId {
    StoreId::new(Ulid::from_u128(1))
}

fn edge_over<S: pos_edge_app::store::EdgeStore>(store: S) -> Edge<S> {
    let session = EdgeSession::bootstrap().with_tax_rates(TaxRateTable::new().with(
        EdgeSession::standard_tax_class(),
        SalesChannel::DineIn,
        TaxRate::from_percent(10),
    ));
    Edge::new(
        store,
        StoreIdentity::for_store(store_id()),
        session,
        Arc::new(InMemoryReceipts::new()),
    )
    .expect("seed the id generator")
}

/// Seats table `n`, sells one 150,000 dish and opens its bill: 165,000 with tax.
async fn a_bill<S: pos_edge_app::store::EdgeStore>(edge: &Edge<S>, n: u128) -> BillId {
    let table = TableId::new(Ulid::from_u128(100 + n));
    edge.seat_table(server(), table, None).await.expect("seats");
    let dish = pos_edge::LineDraft {
        menu_item_id: MenuItemId::new(Ulid::from_u128(500)),
        display_name: DisplayName::new("Fake dish"),
        quantity: Quantity::ONE,
        unit_price: vnd(150_000),
        line_total: vnd(150_000),
        tax_class_id: EdgeSession::standard_tax_class(),
        tax_rate: Ratio::basis_points(1_000).expect("a valid rate"),
        seat: None,
        course_id: None,
        modifier_menu_item_ids: Vec::new(),
        note_present: false,
    };
    edge.add_line(server(), table, dish).await.expect("adds");
    edge.open_bill(server(), table)
        .await
        .expect("opens the bill")
        .bill_id
}

async fn pay<S: pos_edge_app::store::EdgeStore + SubjectStore>(
    edge: &Edge<S>,
    bill: BillId,
) -> bool {
    let cash = Payment {
        method: PaymentMethod::Cash,
        tendered: vnd(165_000),
        applied_to_bill: vnd(165_000),
        tip: vnd(0),
    };
    edge.settle_bill(server(), bill, vec![cash], None)
        .await
        .is_ok()
}

/// The cash the store's one shift expects, once counted and closed.
async fn expected_cash<S: pos_edge_app::store::EdgeStore>(
    edge: &Edge<S>,
    shift: pos_proto::ids::ShiftId,
) -> Money {
    edge.count_shift(server(), shift, 0).await.expect("counts");
    let closed = edge.close_shift(server(), shift).await.expect("closes");
    closed.expected_amount.expect("an expected figure")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_settles_of_one_bill_at_the_same_moment_record_one_sale() {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = SqliteStore::open(dir.path().join("store.db")).expect("open");
    let edge = Arc::new(edge_over(store.clone()));
    let shift = edge.open_shift(server(), vnd(0)).await.expect("opens");
    for n in 0..BILLS {
        let bill = a_bill(&edge, n).await;
        let till = || {
            let edge = Arc::clone(&edge);
            tokio::spawn(async move { pay(&edge, bill).await })
        };
        let (one, other) = tokio::join!(till(), till());
        let paid = [one.expect("answers"), other.expect("answers")];
        assert_eq!(paid.iter().filter(|paid| **paid).count(), 1, "bill {n}");
    }
    let query = EventQuery::first(store_id(), NonZeroU32::new(5_000).expect("positive"));
    let settled = store.read(&query).await.expect("reads").into_iter();
    let settled = settled.filter(|event| event.event_type.as_str() == "billing.bill.settled");
    assert_eq!(settled.count(), 25);
    assert_eq!(
        expected_cash(&edge, shift.shift_id).await,
        vnd(25 * 165_000)
    );
}

/// Decision 6: a log from before this rule may hold one bill paid twice. It counts once on replay.
#[tokio::test]
async fn a_bill_recorded_paid_twice_is_counted_once_on_replay() {
    let store = FakeStore::default();
    let edge = edge_over(store.clone());
    let shift = edge.open_shift(server(), vnd(0)).await.expect("opens");
    let bill = a_bill(&edge, 1).await;
    assert!(pay(&edge, bill).await);
    let query = EventQuery::first(store_id(), NonZeroU32::new(100).expect("positive"));
    let log = store.read(&query).await.expect("reads");
    let last = log.last().expect("events").event_id.as_ulid().to_u128();
    let again: Vec<_> = log
        .iter()
        .filter(|event| {
            ["billing.payment.captured", "billing.bill.settled"]
                .contains(&event.event_type.as_str())
        })
        .zip(1..)
        .map(|(event, n)| {
            let mut copy = event.clone();
            copy.event_id = EventId::new(Ulid::from_u128(last + n));
            copy
        })
        .collect();
    assert_eq!(again.len(), 2);
    let mut tx = store.begin().await.expect("begins");
    store.append(&mut tx, &again).await.expect("appends");
    tx.commit().await.expect("commits");

    let restarted = edge_over(store);
    restarted.rebuild().await.expect("replays");
    assert_eq!(
        expected_cash(&restarted, shift.shift_id).await,
        vnd(165_000)
    );
}

/// Decision 5: giving up on the request gives up on the answer, not on the work.
#[tokio::test]
async fn a_request_whose_device_goes_away_is_carried_to_its_end() {
    static DONE: AtomicBool = AtomicBool::new(false);
    let app = finish_writes(Router::new().route(
        "/act",
        post(|| async {
            tokio::time::sleep(Duration::from_millis(60)).await;
            DONE.store(true, Ordering::SeqCst);
        }),
    ));
    let request = Request::post("/act")
        .body(Body::empty())
        .expect("a request");
    let gone = tokio::time::timeout(Duration::from_millis(10), app.oneshot(request)).await;
    assert!(gone.is_err(), "the device went away first");
    assert!(!DONE.load(Ordering::SeqCst));
    writes_finished(Duration::from_secs(5)).await;
    assert!(DONE.load(Ordering::SeqCst), "and the act still finished");
}
