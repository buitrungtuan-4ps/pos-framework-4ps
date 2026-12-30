// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The edge order-relay client ([ADR-0061](../../../docs/adr/0061-order-relay.md)): pull the cloud
//! queue, make each order through the real `EdgeOrderIn`, ack the outcome.
//!
//! The transport is faked (no socket); the intake is the genuine `EdgeOrderIn` over the in-memory
//! store, so a pulled order really reprices, opens in the log, and dedupes — the same path a guest QR
//! order or a marketplace order takes. Two things are proven: the pull→make→ack round trip lands one
//! order and reports it Accepted, and the re-declared wire shapes deserialize the cloud's JSON.

use std::sync::{Arc, Mutex};

use core::future::Future;
use std::collections::BTreeMap;

use pos_edge::delivery_answers::{
    AnswerBody, AnswerQueue, AnswerTransport, DeliveryAnswers, Posted,
};
use pos_edge::relay_client::{
    PendingOrderDto, QueuedOrderLine, QueuedOrderPayload, RelayClient, RelayTransport,
    RelayTransportError, StoreOutcome, TakenOrders,
};
use pos_edge::{
    Edge, EdgeOrderIn, EdgeSession, InMemoryQueueNumbers, InMemoryReceipts, StoreIdentity,
};
use pos_fakes::FakeStore;
use pos_fakes::executor::run_ready;
use pos_ports::subject_store::SubjectRecord;
use pos_proto::SalesChannel;
use pos_proto::ids::{DeviceId, MenuItemId, StoreId};
use pos_proto::ids::{OrderId, ReasonCodeId, SubjectId, VendorId};
use pos_proto::locale::{TaxRate, TaxRateTable};
use pos_proto::menu::{MenuCatalog, MenuEntry};
use pos_proto::money::{CurrencyCode, Money};
use pos_proto::text::DisplayName;
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;
use pos_proto::vendors::{PublishedVendor, PublishedVendors};

fn store() -> StoreId {
    StoreId::new(Ulid::from_u128(7))
}

fn known_item() -> MenuItemId {
    MenuItemId::new(Ulid::from_u128(500))
}

/// A fresh `EdgeOrderIn` over the in-memory store, seeded with one item at 120 000 VND on the
/// standard class (taxed on every channel), the same seed the `OrderIn` suite uses.
fn intake() -> EdgeOrderIn<FakeStore, InMemoryQueueNumbers> {
    intake_over(edge())
}

/// The intake over `edge`, so a test can read the edge it opened orders on.
fn intake_over(edge: Arc<Edge<FakeStore>>) -> EdgeOrderIn<FakeStore, InMemoryQueueNumbers> {
    EdgeOrderIn::new(
        edge,
        InMemoryQueueNumbers::new(),
        DeviceId::new(Ulid::from_u128(20)),
    )
}

/// The seeded edge.
fn edge() -> Arc<Edge<FakeStore>> {
    edge_taking(PublishedVendors::default())
}

/// The seeded edge, taking orders from `vendors`.
fn edge_taking(vendors: PublishedVendors) -> Arc<Edge<FakeStore>> {
    let class = EdgeSession::standard_tax_class();
    let menu = MenuCatalog::new().with(MenuEntry::new(
        known_item(),
        DisplayName::new("Margherita"),
        Money::new(CurrencyCode::VND, 120_000),
        class,
    ));
    let rates = TaxRateTable::new()
        .with(class, SalesChannel::DineIn, TaxRate::from_percent(10))
        .with(class, SalesChannel::Qr, TaxRate::from_percent(10))
        .with(class, SalesChannel::Delivery, TaxRate::from_percent(10));
    let mut session = EdgeSession::bootstrap()
        .with_menu(menu)
        .with_tax_rates(rates);
    session.vendors = vendors;
    let edge = Edge::new(
        FakeStore::default(),
        StoreIdentity::for_store(store()),
        session,
        Arc::new(InMemoryReceipts::new()),
    )
    .expect("seed the id generator");
    Arc::new(edge)
}

/// An in-memory relay transport: it hands out its pending orders on pull and removes an order from
/// the pending set when it is acked, so a re-pull after a full pump is empty — the cloud's
/// at-least-once-until-acked contract, faked.
#[derive(Clone, Default)]
struct FakeTransport {
    pending: Arc<Mutex<Vec<PendingOrderDto>>>,
    acks: Arc<Mutex<Vec<(String, StoreOutcome)>>>,
    /// The recipients the cloud kept, by subject; `None` while the cloud cannot be reached.
    recipients: Arc<Mutex<Option<Kept>>>,
}

impl FakeTransport {
    fn with(orders: Vec<PendingOrderDto>) -> Self {
        Self {
            pending: Arc::new(Mutex::new(orders)),
            acks: Arc::new(Mutex::new(Vec::new())),
            recipients: Arc::new(Mutex::new(Some(Vec::new()))),
        }
    }

    fn acks(&self) -> Vec<(String, StoreOutcome)> {
        self.acks.lock().expect("acks lock").clone()
    }
}

impl RelayTransport for FakeTransport {
    async fn pull(&self) -> Result<Vec<PendingOrderDto>, RelayTransportError> {
        Ok(self.pending.lock().expect("pending lock").clone())
    }

    async fn ack(
        &self,
        queued_id: &str,
        outcome: &StoreOutcome,
    ) -> Result<(), RelayTransportError> {
        self.pending
            .lock()
            .expect("pending lock")
            .retain(|entry| entry.queued_id != queued_id);
        self.acks
            .lock()
            .expect("acks lock")
            .push((queued_id.to_owned(), outcome.clone()));
        Ok(())
    }

    async fn recipient(
        &self,
        subject_id: SubjectId,
    ) -> Result<Option<SubjectRecord>, RelayTransportError> {
        match &*self.recipients.lock().expect("recipients lock") {
            Some(kept) => Ok(kept
                .iter()
                .find(|(id, _)| *id == subject_id)
                .map(|(_, record)| record.clone())),
            None => Err(RelayTransportError::new("the cloud is unreachable")),
        }
    }
}

/// The orders the relay told of, as the delivery slips hear of them.
#[derive(Clone, Default)]
struct Told(Arc<Mutex<Vec<OrderId>>>);

impl TakenOrders for Told {
    async fn taken(&self, order_id: OrderId) {
        self.0.lock().expect("told lock").push(order_id);
    }
}

fn recipient_subject() -> SubjectId {
    SubjectId::new(Ulid::from_u128(0x005B_1EC7))
}

/// A recipient with fake data only, expiring on the store's retention as the cloud set it.
fn fake_recipient() -> SubjectRecord {
    let at = |ms| Timestamp::from_milliseconds_since_epoch(ms).expect("an instant");
    SubjectRecord::new(
        at(1_000),
        BTreeMap::from([
            ("name".to_owned(), "Test Guest".to_owned()),
            ("phone".to_owned(), "000-0000".to_owned()),
            ("address".to_owned(), "1 Example Street".to_owned()),
        ]),
    )
    .retained_until(at(9_000_000_000_000))
}

/// One pending delivery order naming its recipient's subject.
fn pending_delivery_order(queued_id: &str, reference: &str) -> PendingOrderDto {
    let mut order = pending_qr_order(queued_id, reference);
    "SALES_CHANNEL_DELIVERY".clone_into(&mut order.order.sales_channel);
    order.order.table_id = None;
    order.order.subject_id = Some(recipient_subject().to_string());
    order
}

/// A delivery order's recipient is read from the cloud and kept in the store's subject store with
/// the order that names it; the order names it by id only, and the relay tells the slip printer
/// of the order the store took (ADR-0215 decision 3).
#[test]
fn a_delivery_order_keeps_its_recipient_with_the_order_and_tells_its_slip() {
    let transport = FakeTransport::with(vec![pending_delivery_order("q-d", "relay-d")]);
    *transport.recipients.lock().expect("lock") =
        Some(vec![(recipient_subject(), fake_recipient())]);
    let edge = edge();
    let told = Told::default();
    let client =
        RelayClient::new(transport.clone(), intake_over(Arc::clone(&edge))).telling(told.clone());

    assert_eq!(run_ready(client.pump_once()).expect("pump"), 1);
    let order_id = match &transport.acks()[0].1 {
        StoreOutcome::Accepted(record) => {
            assert!(
                !record.awaiting_staff_confirmation,
                "a delivery order waits for no one"
            );
            record.order_id.parse::<OrderId>().expect("an order id")
        }
        StoreOutcome::Rejected { status, message } => panic!("refused: {status} {message}"),
    };
    assert_eq!(
        *told.0.lock().expect("lock"),
        vec![order_id],
        "its slip was told once"
    );
    assert_eq!(edge.order_recipient(order_id), Some(recipient_subject()));
    let kept = run_ready(edge.delivery_recipient(order_id))
        .expect("read")
        .expect("kept");
    assert_eq!(
        kept,
        fake_recipient(),
        "kept as the cloud kept it, expiry and all"
    );
}

/// A recipient the cloud cannot be asked for leaves the order un-acked and unmade, so it comes back
/// with the next pull rather than being made without its slip.
#[test]
fn an_unreachable_recipient_leaves_the_order_for_the_next_pull() {
    let transport = FakeTransport::with(vec![pending_delivery_order("q-u", "relay-u")]);
    *transport.recipients.lock().expect("lock") = None;
    let client = RelayClient::new(transport.clone(), intake());
    assert!(run_ready(client.pump_once()).is_err());
    assert!(transport.acks().is_empty(), "nothing was acked");
    assert_eq!(transport.pending.lock().expect("lock").len(), 1);
}

/// The recipients a fake cloud kept, by subject.
type Kept = Vec<(SubjectId, SubjectRecord)>;

/// One pending QR order for the seeded item, at a table.
fn pending_qr_order(queued_id: &str, reference: &str) -> PendingOrderDto {
    PendingOrderDto {
        queued_id: queued_id.to_owned(),
        order: QueuedOrderPayload {
            external_reference: reference.to_owned(),
            sales_channel: "SALES_CHANNEL_QR".to_owned(),
            store_id: store().to_string(),
            table_id: Some(Ulid::from_u128(0x7AB1E).to_string()),
            subject_id: None,
            vendor_id: None,
            lines: vec![QueuedOrderLine {
                menu_item_id: known_item().to_string(),
                quantity_milli: 1000,
                modifier_menu_item_ids: Vec::new(),
                quoted_unit_price: None,
                note: None,
            }],
            placed_at_ms: 1_700_000_000_000,
        },
        late: false,
    }
}

/// ADR-0348 decision 4: an order handed over before and expired since is looked for, never made. The one
/// the store holds is reported again, and the one it does not hold is refused as expired.
#[test]
fn a_late_order_is_looked_for_and_never_made() {
    let edge = edge();
    let first = FakeTransport::with(vec![pending_qr_order("q-1", "held")]);
    let client = RelayClient::new(first.clone(), intake_over(Arc::clone(&edge)));
    assert_eq!(run_ready(client.pump_once()).expect("pump"), 1);
    let StoreOutcome::Accepted(made) = first.acks()[0].1.clone() else {
        panic!("the first is made");
    };

    let late = |queued_id: &str, reference: &str| PendingOrderDto {
        late: true,
        ..pending_qr_order(queued_id, reference)
    };
    let again = FakeTransport::with(vec![late("q-1", "held"), late("q-2", "never-seen")]);
    let told = Told::default();
    let client = RelayClient::new(again.clone(), intake_over(edge)).telling(told.clone());
    assert_eq!(run_ready(client.pump_once()).expect("pump"), 2);
    let acks = again.acks();
    match &acks[0].1 {
        StoreOutcome::Accepted(record) => {
            assert_eq!(record.order_id, made.order_id);
            assert!(!record.created);
        }
        StoreOutcome::Rejected { status, .. } => panic!("refused: {status}"),
    }
    match &acks[1].1 {
        StoreOutcome::Rejected { status, .. } => assert_eq!(status, "expired"),
        StoreOutcome::Accepted(record) => panic!("made {}", record.order_id),
    }
    assert!(told.0.lock().expect("lock").is_empty());
}

#[test]
fn a_pulled_order_is_made_and_acked_accepted() {
    let transport = FakeTransport::with(vec![pending_qr_order("q-1", "relay-1")]);
    let client = RelayClient::new(transport.clone(), intake());

    let processed = run_ready(client.pump_once()).expect("pump");
    assert_eq!(processed, 1, "one pulled order was processed");

    let acks = transport.acks();
    assert_eq!(acks.len(), 1);
    let (queued_id, outcome) = &acks[0];
    assert_eq!(queued_id, "q-1");
    match outcome {
        StoreOutcome::Accepted(record) => {
            assert!(record.created, "the store created the order");
            assert_eq!(
                record.total.amount_minor, 132_000,
                "the store's own price is authoritative, with the QR rate's 10% tax as the bill \
                 charges it (ADR-0248 decision 4)"
            );
            assert!(
                record.awaiting_staff_confirmation,
                "a QR (table) order awaits staff confirmation"
            );
        }
        StoreOutcome::Rejected { status, message } => {
            panic!("expected acceptance, got rejected: {status} {message}");
        }
    }

    // Once acked, the order is gone from the queue: a second pump processes nothing.
    let again = run_ready(client.pump_once()).expect("second pump");
    assert_eq!(again, 0, "the acked order is not re-pulled");
}

#[test]
fn a_malformed_payload_is_acked_as_invalid_argument_not_dropped() {
    let mut bad = pending_qr_order("q-bad", "relay-bad");
    bad.order.lines[0].menu_item_id = "not-a-ulid".to_owned();
    // A vendor that is not an opaque id is refused the same way (ADR-0215 decision 1).
    let mut bad_vendor = pending_qr_order("q-bad-vendor", "relay-bad-vendor");
    bad_vendor.order.vendor_id = Some("Grab".to_owned());
    let transport = FakeTransport::with(vec![bad, bad_vendor]);
    let client = RelayClient::new(transport.clone(), intake());

    let processed = run_ready(client.pump_once()).expect("pump");
    assert_eq!(processed, 2);
    for (_, outcome) in transport.acks() {
        match outcome {
            StoreOutcome::Rejected { status, .. } => assert_eq!(status, "invalid_argument"),
            StoreOutcome::Accepted(_) => panic!("a malformed order must not be accepted"),
        }
    }
}

#[test]
fn the_wire_shapes_deserialize_the_clouds_pull_json() {
    // A batch shaped exactly as `pos_cloud::relay`'s `PendingOrderDto` serialises it.
    let json = r#"[
        {
          "queued_id": "01ARZ3NDEKTSV4RRFFQ69G5FAV",
          "order": {
            "external_reference": "grab-42",
            "sales_channel": "SALES_CHANNEL_DELIVERY",
            "store_id": "01ARZ3NDEKTSV4RRFFQ69G5FAV",
            "lines": [
              { "menu_item_id": "01ARZ3NDEKTSV4RRFFQ69G5FAV", "quantity_milli": 2000 }
            ],
            "placed_at_ms": 1700000000000
          }
        }
      ]"#;
    let pending: Vec<PendingOrderDto> = serde_json::from_str(json).expect("deserialize the batch");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].order.external_reference, "grab-42");
    assert_eq!(pending[0].order.lines[0].quantity_milli, 2000);
    assert!(
        pending[0].order.table_id.is_none(),
        "an absent optional field is None"
    );

    // And the ack serialises to the tagged shape the cloud's `StoreOutcome` parser expects.
    let outcome = StoreOutcome::Rejected {
        status: "invalid_argument".to_owned(),
        message: "no such item".to_owned(),
    };
    let value = serde_json::to_value(&outcome).expect("serialize");
    assert_eq!(value["outcome"], "rejected");
    assert_eq!(value["status"], "invalid_argument");
}

/// The fake vendor every delivery order in these tests comes through.
fn fake_vendor(staff_confirm: bool) -> PublishedVendors {
    PublishedVendors::new(vec![PublishedVendor {
        vendor_id: VendorId::new(Ulid::from_u128(0x0EE1)),
        display_name: DisplayName::new("Sandbox delivery"),
        staff_confirm,
        prep_minutes: 20,
        kitchen_release: pos_proto::Open::default(),
        price_source: pos_proto::Open::default(),
        price_difference_bps: 0,
        payment: pos_proto::Open::default(),
        commission_bps: 0,
        price_list_code: None,
    }])
}

/// A pending delivery order from [`fake_vendor`], naming no recipient.
fn pending_vendor_order(queued_id: &str, reference: &str) -> PendingOrderDto {
    let mut order = pending_delivery_order(queued_id, reference);
    order.order.subject_id = None;
    order.order.vendor_id = Some(Ulid::from_u128(0x0EE1).to_string());
    order
}

/// Every answer `answers` was handed, drained through a transport that takes them all.
fn answered(answers: DeliveryAnswers, queue: AnswerQueue) -> Vec<serde_json::Value> {
    #[derive(Default)]
    struct Taken(Mutex<Vec<serde_json::Value>>);
    impl AnswerTransport for Taken {
        async fn post(&self, body: &AnswerBody) -> Result<Posted, RelayTransportError> {
            self.0
                .lock()
                .expect("lock")
                .push(serde_json::to_value(body).expect("json"));
            Ok(Posted::Taken)
        }
    }
    drop(answers);
    let taken = Arc::new(Taken::default());
    let transport = Arc::clone(&taken);
    run_ready(async move {
        pos_edge::delivery_answers::run(queue, ArcTransport(transport), core::future::pending())
            .await;
    });
    taken.0.lock().expect("lock").clone()
}

/// A transport shared with the test that reads what it was sent.
struct ArcTransport<T>(Arc<T>);

impl<T: AnswerTransport> AnswerTransport for ArcTransport<T> {
    fn post(
        &self,
        body: &AnswerBody,
    ) -> impl Future<Output = Result<Posted, RelayTransportError>> + Send {
        self.0.post(body)
    }
}

/// ADR-0215 decision 5: an order from a vendor whose orders staff confirm waits in the guests'
/// queue, as a QR order does, and is accepted with its vendor, by the store's own order id, only
/// when staff confirm it; an order from a vendor whose orders go straight to the kitchen is
/// accepted as the store takes it.
#[test]
fn a_vendor_s_orders_wait_for_staff_where_it_says_and_are_accepted_when_taken() {
    let held_edge = edge_taking(fake_vendor(true));
    let transport = FakeTransport::with(vec![pending_vendor_order("q-h", "relay-h")]);
    let told = Told::default();
    let client = RelayClient::new(transport.clone(), intake_over(Arc::clone(&held_edge)))
        .telling(told.clone());
    assert_eq!(run_ready(client.pump_once()).expect("pump"), 1);
    let StoreOutcome::Accepted(record) = &transport.acks()[0].1 else {
        panic!("refused");
    };
    assert!(record.awaiting_staff_confirmation, "it waits for staff");
    assert!(told.0.lock().expect("lock").is_empty(), "not taken yet");
    let order_id = record.order_id.parse::<OrderId>().expect("an order id");
    assert!(held_edge.awaits_staff_confirmation(order_id));
    assert_eq!(
        held_edge.orders_awaiting_staff_confirmation(),
        vec![order_id],
        "in the guests' queue"
    );
    let (answers, queue) = pos_edge::delivery_answers::channel();
    run_ready(pos_edge::delivery_slips::confirmed(
        None,
        Some(&answers),
        &held_edge,
        order_id,
    ));
    let posted = answered(answers, queue);
    assert_eq!(posted.len(), 1);
    assert_eq!(posted[0]["answer"], "DELIVERY_ANSWER_ACCEPT");
    assert_eq!(posted[0]["order_id"], order_id.to_string());
    assert_eq!(posted[0]["prep_minutes"], 20);
    assert_eq!(posted[0]["vendor_id"], Ulid::from_u128(0x0EE1).to_string());

    let straight_edge = edge_taking(fake_vendor(false));
    let transport = FakeTransport::with(vec![pending_vendor_order("q-s", "relay-s")]);
    let told = Told::default();
    let client = RelayClient::new(transport.clone(), intake_over(Arc::clone(&straight_edge)))
        .telling(told.clone());
    assert_eq!(run_ready(client.pump_once()).expect("pump"), 1);
    let StoreOutcome::Accepted(record) = &transport.acks()[0].1 else {
        panic!("refused");
    };
    assert!(
        !record.awaiting_staff_confirmation,
        "straight to the kitchen"
    );
    assert_eq!(told.0.lock().expect("lock").len(), 1, "taken at once");
    assert!(
        straight_edge
            .orders_awaiting_staff_confirmation()
            .is_empty()
    );
}

/// A refused order is rejected with its vendor citing the reason, an order of no vendor the store
/// takes answers no one, and a made order is ready.
#[test]
fn a_store_rejects_and_readies_only_orders_of_its_vendors() {
    let edge = edge_taking(fake_vendor(true));
    let transport = FakeTransport::with(vec![
        pending_vendor_order("q-1", "relay-1"),
        pending_qr_order("q-2", "relay-2"),
    ]);
    let client = RelayClient::new(transport.clone(), intake_over(Arc::clone(&edge)));
    assert_eq!(run_ready(client.pump_once()).expect("pump"), 2);
    let order = |index: usize| match &transport.acks()[index].1 {
        StoreOutcome::Accepted(record) => record.order_id.parse::<OrderId>().expect("an id"),
        StoreOutcome::Rejected { .. } => panic!("refused"),
    };
    let (delivery, qr) = (order(0), order(1));
    let reason = ReasonCodeId::new(Ulid::from_u128(0x0BAD));
    let (answers, queue) = pos_edge::delivery_answers::channel();
    let vendor = edge.order_vendor(delivery);
    assert!(vendor.is_some());
    pos_edge::delivery_slips::refused(Some(&answers), vendor.as_ref(), delivery, reason);
    pos_edge::delivery_slips::refused(Some(&answers), edge.order_vendor(qr).as_ref(), qr, reason);
    pos_edge::delivery_slips::made(Some(&answers), &edge, delivery);
    pos_edge::delivery_slips::made(Some(&answers), &edge, qr);
    let posted = answered(answers, queue);
    let codes: Vec<&str> = posted
        .iter()
        .filter_map(|answer| answer["answer"].as_str())
        .collect();
    assert_eq!(
        codes,
        vec!["DELIVERY_ANSWER_REJECT", "DELIVERY_ANSWER_READY"]
    );
    assert_eq!(posted[0]["reason_code_id"], reason.to_string());
}

/// ADR-0248 decision 5: the counter's list and the kitchen's read name the vendor a delivery order
/// came through, by the store's name for it, and name none on any other order.
#[test]
fn a_delivery_order_is_badged_with_its_vendor_on_the_counter_and_the_board() {
    let edge = edge_taking(fake_vendor(false));
    let transport = FakeTransport::with(vec![
        pending_vendor_order("q-v", "relay-v"),
        pending_delivery_order("q-n", "relay-n"),
    ]);
    let client = RelayClient::new(transport.clone(), intake_over(Arc::clone(&edge)));
    assert_eq!(run_ready(client.pump_once()).expect("pump"), 2);
    let id_of = |index: usize| match &transport.acks()[index].1 {
        StoreOutcome::Accepted(record) => record.order_id.parse::<OrderId>().expect("an order id"),
        StoreOutcome::Rejected { message, .. } => panic!("refused: {message}"),
    };
    let (badged, plain) = (id_of(0), id_of(1));

    let counter = run_ready(edge.open_counter_orders(&InMemoryQueueNumbers::default()))
        .expect("the counter list");
    let counter_badge = |order_id: OrderId| {
        counter
            .iter()
            .find(|order| order.order_id == order_id)
            .expect("listed")
            .vendor_name
            .clone()
    };
    assert_eq!(
        counter_badge(badged),
        Some(DisplayName::new("Sandbox delivery"))
    );
    assert_eq!(counter_badge(plain), None);

    let board = edge.kitchen_orders();
    let board_badge = |order_id: OrderId| {
        board
            .iter()
            .find(|order| order.order_id == order_id)
            .expect("on the board")
            .vendor_name
            .clone()
    };
    assert_eq!(
        board_badge(badged),
        Some(DisplayName::new("Sandbox delivery"))
    );
    assert_eq!(board_badge(plain), None);
}

/// A vendor's order quoting `quote` minor units for its one line (the menu sells it at 120,000).
fn quoted_vendor_order(queued_id: &str, quote: i64) -> PendingOrderDto {
    let mut order = pending_vendor_order(queued_id, queued_id);
    order.order.lines[0].quoted_unit_price = Some(pos_edge::relay_client::MoneyPayload {
        currency_code: "VND".to_owned(),
        amount_minor: quote,
    });
    order
}

/// ADR-0248 decision 1: a vendor's order is priced at the app's quote by default, at the store's
/// menu where its connection says so, and flagged for staff when the two differ past the vendor's
/// tolerance.
#[test]
fn a_vendor_s_order_is_priced_at_its_source_and_flagged_past_its_tolerance() {
    let priced = |source: &str, tolerance_bps: u32| {
        let mut vendors = fake_vendor(true);
        let mut vendor = vendors.vendors()[0].clone();
        vendor.price_source = pos_proto::Open::parse(source);
        vendor.price_difference_bps = tolerance_bps;
        vendors = PublishedVendors::new(vec![vendor]);
        let edge = edge_taking(vendors);
        let transport = FakeTransport::with(vec![quoted_vendor_order("q-p", 100_000)]);
        let client = RelayClient::new(transport.clone(), intake_over(Arc::clone(&edge)));
        assert_eq!(run_ready(client.pump_once()).expect("pump"), 1);
        let StoreOutcome::Accepted(record) = &transport.acks()[0].1 else {
            panic!("refused");
        };
        let order_id = record.order_id.parse::<OrderId>().expect("an order id");
        assert_eq!(record.repriced, edge.order_price_differs(order_id));
        let counter = run_ready(edge.open_counter_orders(&InMemoryQueueNumbers::default()))
            .expect("the counter list");
        assert_eq!(
            counter[0].price_differs, record.repriced,
            "the counter flags it too"
        );
        (record.total.amount_minor, record.repriced)
    };
    // The app sold it at 100,000, 16.7% under the menu's 120,000; the bill adds 10% tax.
    assert_eq!(priced("VENDOR_PRICE_SOURCE_APP", 0), (110_000, true));
    assert_eq!(priced("", 0), (110_000, true), "absent reads as the app");
    assert_eq!(priced("VENDOR_PRICE_SOURCE_MENU", 0), (132_000, true));
    assert_eq!(priced("VENDOR_PRICE_SOURCE_MENU", 2_000), (132_000, false));
    assert_eq!(priced("VENDOR_PRICE_SOURCE_APP", 2_000), (110_000, false));
}
