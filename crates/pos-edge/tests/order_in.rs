// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `EdgeOrderIn` against the shared `OrderIn` contract suite ([ADR-0064](../../../docs/adr/0064-edge-order-in.md)).
//!
//! The suite is the specification of what a caller may rely on ([ADR-0026](../../../docs/adr/0026-port-shapes.md)
//! §5): a first submit creates the order and its total comes from the store's own menu; a retry on
//! the same `(channel, reference)` returns the same order with `created: false`; the same reference
//! on two channels is two orders; a quoted price that differs is repriced, not honoured; an unknown
//! item and an empty order are refused. Running it here proves the edge's implementation honours all
//! of that, against the in-memory store and ledger.

use std::sync::Arc;

use pos_contract_tests::harness::{OrderInHarness, Setup};
use pos_edge::{
    Edge, EdgeOrderIn, EdgeSession, InMemoryQueueNumbers, InMemoryReceipts, StoreIdentity,
};
use pos_fakes::FakeStore;
use pos_fakes::executor::run_ready;
use pos_proto::SalesChannel;
use pos_proto::ids::{DeviceId, MenuItemId, StoreId};
use pos_proto::locale::{TaxRate, TaxRateTable};
use pos_proto::menu::{MenuCatalog, MenuEntry};
use pos_proto::money::{CurrencyCode, Money};
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;

fn store() -> StoreId {
    StoreId::new(Ulid::from_u128(7))
}

fn price() -> Money {
    Money::new(CurrencyCode::VND, 120_000)
}

/// The catalog and rate table a fresh edge is seeded with: one item the store sells at [`price`], on
/// the standard class, taxed on every channel the suite exercises.
fn seeded_session() -> EdgeSession {
    let (item, unit_price) = (MenuItemId::new(Ulid::from_u128(500)), price());
    let class = EdgeSession::standard_tax_class();
    let menu = MenuCatalog::new().with(MenuEntry::new(
        item,
        DisplayName::new("Margherita"),
        unit_price,
        class,
    ));
    let rates = TaxRateTable::new()
        .with(class, SalesChannel::DineIn, TaxRate::from_percent(10))
        .with(class, SalesChannel::Takeaway, TaxRate::from_percent(10))
        .with(class, SalesChannel::Delivery, TaxRate::from_percent(10))
        // QR joined this table when the staff-confirmation cases started using the channel a
        // guest's order actually arrives on (ADR-0116). Without it intake refuses the order for
        // want of a rate, which is the correct refusal and the wrong test.
        .with(class, SalesChannel::Qr, TaxRate::from_percent(10));
    EdgeSession::bootstrap()
        .with_menu(menu)
        .with_tax_rates(rates)
}

/// Supplies a fresh `EdgeOrderIn` — a new edge over the in-memory store and a new idempotency
/// ledger — plus the known/unknown menu items and the store id the cases use.
struct EdgeIntakeHarness;

impl OrderInHarness for EdgeIntakeHarness {
    type Intake = EdgeOrderIn<FakeStore, InMemoryQueueNumbers>;

    async fn fresh(&self) -> Setup<Self::Intake> {
        let edge = Edge::new(
            FakeStore::default(),
            StoreIdentity::for_store(store()),
            seeded_session(),
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seed the id generator");
        Ok(EdgeOrderIn::new(
            Arc::new(edge),
            InMemoryQueueNumbers::new(),
            DeviceId::new(Ulid::from_u128(20)),
        ))
    }

    fn known_menu_item(&self) -> (MenuItemId, Money) {
        (MenuItemId::new(Ulid::from_u128(500)), price())
    }

    /// The menu's [`price`] with the delivery rate's 10% tax: what the order's bill charges and
    /// what the intake answers with (ADR-0248 decision 4).
    fn total_of_one(&self) -> Money {
        Money::new(CurrencyCode::VND, 132_000)
    }

    fn unknown_menu_item(&self) -> MenuItemId {
        MenuItemId::new(Ulid::from_u128(u128::MAX))
    }

    fn store_id(&self) -> StoreId {
        store()
    }
}

mod order_in {
    use super::{EdgeIntakeHarness, run_ready};
    pos_contract_tests::order_in_suite!(EdgeIntakeHarness, run_ready);
}

/// The staff hold is ONE question, answered once — and "does it get a queue number" is a DIFFERENT
/// question that must not be derived from it.
///
/// Regression. Both were once asked twice and in two ways, and the disagreement was invisible
/// because it only showed on a store that had switched the hold off:
///
/// * the durable ledger row was written as `table_id.is_some()` alone, while the acceptance
///   returned to the cloud was `table_id.is_some() && qr_staff_confirmation_required` — so with the
///   hold off, the first delivery answered "not waiting" and every replay of the same
///   at-least-once reference answered "waiting", stranding the guest's order behind a hold the
///   store had turned off (and there is no confirm route yet to release it);
/// * the replay path chose the queue number with `if awaiting { None } else { allocate() }`, which
///   only ever worked because the stored flag happened to equal `table_id.is_some()`. Correct that
///   flag and the else-branch allocates — putting a queue number on a floor order that must never
///   have one, silently, because `allocate_queue_number` is idempotent rather than fussy.
///
/// So the cases below fix a table order on a hold-off store, which is the one shape that
/// distinguishes all three predicates, and pin first-answer == replay-answer for both facts.
mod staff_confirmation {
    use std::sync::Arc;

    use pos_edge::{Edge, EdgeOrderIn, InMemoryQueueNumbers, InMemoryReceipts, StoreIdentity};
    use pos_fakes::FakeStore;
    use pos_fakes::executor::run_ready;
    use pos_ports::order_in::{
        ExternalReference, InboundOrder, InboundOrderLine, OrderAcceptance, OrderIn,
    };
    use pos_proto::SalesChannel;
    use pos_proto::ids::{DeviceId, MenuItemId, TableId};
    use pos_proto::quantity::Quantity;
    use pos_proto::ulid::Ulid;
    use pos_proto::wire_enum::Open;

    use super::{seeded_session, store};

    /// An edge whose store has published a `qr` node turning the staff hold OFF (ADR-0080, M7).
    fn intake_without_the_hold() -> EdgeOrderIn<FakeStore, InMemoryQueueNumbers> {
        let mut session = seeded_session();
        session.qr_staff_confirmation_required = false;
        let edge = Edge::new(
            FakeStore::default(),
            StoreIdentity::for_store(store()),
            session,
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seed the id generator");
        EdgeOrderIn::new(
            Arc::new(edge),
            InMemoryQueueNumbers::new(),
            DeviceId::new(Ulid::from_u128(20)),
        )
    }

    /// An edge on the default policy: the hold is ON, as ADR-0012 and ADR-0057 require.
    fn intake_with_the_hold() -> EdgeOrderIn<FakeStore, InMemoryQueueNumbers> {
        let edge = Edge::new(
            FakeStore::default(),
            StoreIdentity::for_store(store()),
            seeded_session(),
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seed the id generator");
        EdgeOrderIn::new(
            Arc::new(edge),
            InMemoryQueueNumbers::new(),
            DeviceId::new(Ulid::from_u128(20)),
        )
    }

    /// A QR order: on the QR channel, and it names a table, so it is served there rather than
    /// called back by number.
    ///
    /// The channel used to be `DineIn` here, which was wrong in a way that only became visible
    /// once the channel joined the hold predicate (ADR-0116): the fixture claimed to be a QR
    /// order, the assertions below claim to be about the QR hold, and a `DineIn` order is not
    /// held at all — so all three tests would have passed against a predicate that did nothing.
    fn at_a_table(reference: &str) -> InboundOrder {
        InboundOrder {
            external_reference: ExternalReference::parse(reference).expect("a valid reference"),
            sales_channel: Open::from_known(SalesChannel::Qr),
            store_id: store(),
            table_id: Some(TableId::new(Ulid::from_u128(42))),
            subject_id: None,
            vendor_id: None,
            lines: vec![InboundOrderLine {
                menu_item_id: MenuItemId::new(Ulid::from_u128(500)),
                quantity: Quantity::ONE,
                modifier_menu_item_ids: Vec::new(),
                quoted_unit_price: None,
                note: None,
            }],
            placed_at: pos_contract_tests::fixtures::instant(),
        }
    }

    fn submit(
        intake: &EdgeOrderIn<FakeStore, InMemoryQueueNumbers>,
        order: &InboundOrder,
    ) -> OrderAcceptance {
        run_ready(intake.submit(order)).expect("the store accepts the order")
    }

    #[test]
    fn the_hold_answer_survives_a_replay_of_the_same_reference() {
        let intake = intake_without_the_hold();
        let order = at_a_table("QR-1");

        let first = submit(&intake, &order);
        let replay = submit(&intake, &order);

        assert!(first.created, "the first delivery creates the order");
        assert!(!replay.created, "the second is recognised as a repeat");
        assert_eq!(
            first.order_id, replay.order_id,
            "a repeat resolves to the same order"
        );
        assert!(
            !first.awaiting_staff_confirmation,
            "the store switched the hold off, so nothing waits for staff"
        );
        assert_eq!(
            first.awaiting_staff_confirmation, replay.awaiting_staff_confirmation,
            "the replay must answer what the first delivery answered — the relay is \
             at-least-once, and an order that flips into a hold on retry can never be released"
        );
    }

    #[test]
    fn a_table_order_gets_no_queue_number_on_either_path() {
        let intake = intake_without_the_hold();
        let order = at_a_table("QR-2");

        let first = submit(&intake, &order);
        let replay = submit(&intake, &order);

        assert_eq!(
            first.queue_number, None,
            "a table order is served where it sits; a queue number is for a call-back"
        );
        assert_eq!(
            replay.queue_number, None,
            "and the replay must not mint one — the hold being off is not permission to allocate"
        );
    }

    #[test]
    fn a_tableless_order_keeps_its_number_across_a_replay() {
        let intake = intake_without_the_hold();
        let order = InboundOrder {
            table_id: None,
            sales_channel: Open::from_known(SalesChannel::Takeaway),
            ..at_a_table("TA-1")
        };

        let first = submit(&intake, &order);
        let replay = submit(&intake, &order);

        assert!(
            first.queue_number.is_some(),
            "a takeaway order is called back by number, so it is given one"
        );
        assert_eq!(
            first.queue_number, replay.queue_number,
            "and the replay shouts the same number rather than burning a second one"
        );
    }

    #[test]
    fn a_tabled_qr_order_is_held_when_the_policy_is_on() {
        // The default posture, and the one ADR-0012 calls the protection on a printed code.
        let intake = intake_with_the_hold();
        let accepted = submit(&intake, &at_a_table("QR-HOLD"));

        assert!(
            accepted.awaiting_staff_confirmation,
            "a guest's tabled QR order waits for staff on the default policy"
        );
    }

    #[test]
    fn a_tabled_order_on_another_channel_is_not_a_guest_submission() {
        // The distinction the channel argument buys (ADR-0116). A marketplace order that happens
        // to name a table is not somebody scanning a printed code, and holding it would leave a
        // delivery rider waiting for a confirmation nobody knows to give.
        let intake = intake_with_the_hold();
        let order = InboundOrder {
            sales_channel: Open::from_known(SalesChannel::Delivery),
            ..at_a_table("DL-1")
        };
        let accepted = submit(&intake, &order);

        assert!(
            !accepted.awaiting_staff_confirmation,
            "only a QR submission is held; a tabled delivery order is not"
        );
    }

    #[test]
    fn a_tableless_qr_order_is_not_held() {
        // A QR order taken at the counter names no table, so there is no "table they are not
        // sitting at" to protect — and it is called back by number instead.
        let intake = intake_with_the_hold();
        let order = InboundOrder {
            table_id: None,
            ..at_a_table("QR-COUNTER")
        };
        let accepted = submit(&intake, &order);

        assert!(
            !accepted.awaiting_staff_confirmation,
            "a tableless QR order has no table to protect, so it is not held"
        );
        assert!(
            accepted.queue_number.is_some(),
            "and it is called back by number"
        );
    }
}

/// An inbound order is priced from its own channel's price book (ADR-0066), not the dining room's.
mod channel_prices {
    use std::sync::Arc;

    use pos_edge::{
        Edge, EdgeOrderIn, EdgeSession, InMemoryQueueNumbers, InMemoryReceipts, StoreIdentity,
    };
    use pos_fakes::FakeStore;
    use pos_fakes::executor::run_ready;
    use pos_ports::order_in::{ExternalReference, InboundOrder, InboundOrderLine, OrderIn};
    use pos_proto::SalesChannel;
    use pos_proto::ids::{DeviceId, MenuItemId};
    use pos_proto::menu::{MenuBook, MenuCatalog, MenuEntry, PriceListCode};
    use pos_proto::money::{CurrencyCode, Money};
    use pos_proto::quantity::Quantity;
    use pos_proto::text::DisplayName;
    use pos_proto::ulid::Ulid;
    use pos_proto::wire_enum::Open;

    use std::num::NonZeroU32;

    use pos_core::Actor;
    use pos_edge::{LineDraft, OrderLineChoice};
    use pos_ports::event_store::{EventQuery, EventStore};
    use pos_proto::events::SalesOrderLineAdded;
    use pos_proto::ids::{EmployeeId, TableId, VendorId};
    use pos_proto::money::Ratio;
    use pos_proto::vendors::{PublishedVendor, PublishedVendors};

    use super::{seeded_session, store};

    fn margherita() -> MenuItemId {
        MenuItemId::new(Ulid::from_u128(500))
    }

    fn catalog_at(minor: i64) -> MenuCatalog {
        MenuCatalog::new().with(MenuEntry::new(
            margherita(),
            DisplayName::new("Margherita"),
            Money::new(CurrencyCode::VND, minor),
            EdgeSession::standard_tax_class(),
        ))
    }

    fn intake_over(book: MenuBook) -> EdgeOrderIn<FakeStore, InMemoryQueueNumbers> {
        let mut session = seeded_session().with_menu_book(book);
        session.qr_staff_confirmation_required = false;
        let edge = Edge::new(
            FakeStore::default(),
            StoreIdentity::for_store(store()),
            session,
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seed the id generator");
        EdgeOrderIn::new(
            Arc::new(edge),
            InMemoryQueueNumbers::new(),
            DeviceId::new(Ulid::from_u128(20)),
        )
    }

    fn one_margherita(reference: &str, channel: SalesChannel) -> InboundOrder {
        InboundOrder {
            external_reference: ExternalReference::parse(reference).expect("a valid reference"),
            sales_channel: Open::from_known(channel),
            store_id: store(),
            table_id: None,
            subject_id: None,
            vendor_id: None,
            lines: vec![InboundOrderLine {
                menu_item_id: margherita(),
                quantity: Quantity::ONE,
                modifier_menu_item_ids: Vec::new(),
                quoted_unit_price: None,
                note: None,
            }],
            placed_at: pos_contract_tests::fixtures::instant(),
        }
    }

    /// A delivery order is charged the delivery price, and a channel the book does not price is
    /// charged the dining room's, as every channel was before. The total answered includes the
    /// channel's tax, as the bill will.
    #[test]
    fn a_delivery_order_is_priced_from_the_delivery_book() {
        let intake = intake_over(
            MenuBook::new()
                .with(SalesChannel::DineIn, catalog_at(120_000))
                .with(SalesChannel::Delivery, catalog_at(135_000)),
        );

        let delivery = run_ready(intake.submit(&one_margherita("GRAB-1", SalesChannel::Delivery)))
            .expect("the store accepts it");
        // The delivery book's price with the delivery rate's 10% tax: what the bill will charge,
        // which is what the vendor is answered with (ADR-0248 decision 4).
        assert_eq!(delivery.total, Money::new(CurrencyCode::VND, 148_500));

        let takeaway = run_ready(intake.submit(&one_margherita("WEB-1", SalesChannel::Takeaway)))
            .expect("the store accepts it");
        assert_eq!(takeaway.total, Money::new(CurrencyCode::VND, 132_000));
    }

    /// A vendor whose entry names `list`, priced at the app's quote with a 1% tolerance.
    fn vendor(n: u128, list: Option<&str>) -> PublishedVendor {
        PublishedVendor {
            vendor_id: VendorId::new(Ulid::from_u128(n)),
            display_name: DisplayName::new("Sandbox delivery"),
            staff_confirm: false,
            prep_minutes: 20,
            kitchen_release: Open::default(),
            price_source: Open::default(),
            price_difference_bps: 100,
            payment: Open::parse("VENDOR_PAYMENT_AT_STORE"),
            commission_bps: 0,
            price_list_code: list.and_then(PriceListCode::parse),
        }
    }

    /// The newest line in `log`.
    fn last_line(log: &FakeStore) -> SalesOrderLineAdded {
        let query = EventQuery::first(store(), NonZeroU32::new(200).expect("a positive limit"));
        let events = run_ready(log.read(&query)).expect("read the log");
        events
            .iter()
            .rev()
            .find(|envelope| envelope.event_type.as_str() == "sales.order_line.added")
            .expect("a line")
            .data
            .decode()
            .expect("decodes")
    }

    /// The unit price of the newest line in `log`.
    fn last_unit_price(log: &FakeStore) -> i64 {
        last_line(log).unit_price.amount_minor
    }

    /// The price list the newest line in `log` records it was priced from (ADR-0302 decision 4).
    fn last_price_list(log: &FakeStore) -> Option<PriceListCode> {
        last_line(log).price_list_code
    }

    /// ADR-0300 decision 4: a vendor's order is priced from the list its entry names, a line the
    /// till adds to it too, and the app's quote is held to the list's price; a vendor naming a list
    /// the book does not carry, or none, is charged the delivery price. Each line records the list
    /// that priced it, or none (ADR-0302 decision 4).
    #[test]
    fn a_vendor_s_order_is_priced_from_its_price_list() {
        let code = PriceListCode::parse("APP_A").expect("a code");
        // The dining room's row is the store's own book, which a QR order and a table's line sell
        // from.
        let book = MenuBook::new()
            .with(SalesChannel::DineIn, catalog_at(120_000))
            .with(SalesChannel::Delivery, catalog_at(135_000))
            .with_price_list(SalesChannel::Delivery, code.clone(), catalog_at(140_000));
        let mut session = seeded_session().with_menu_book(book);
        session.vendors = PublishedVendors::new(vec![
            vendor(0xA1, Some("APP_A")),
            vendor(0xA2, Some("APP_Z")),
            vendor(0xA3, None),
        ]);
        let log = FakeStore::default();
        let edge = Arc::new(
            Edge::new(
                log.clone(),
                StoreIdentity::for_store(store()),
                session,
                Arc::new(InMemoryReceipts::new()),
            )
            .expect("seed the id generator"),
        );
        let intake = EdgeOrderIn::new(
            Arc::clone(&edge),
            InMemoryQueueNumbers::new(),
            DeviceId::new(Ulid::from_u128(20)),
        );
        let from = |n: u128, reference: &str, quoted: Option<i64>| {
            let mut order = one_margherita(reference, SalesChannel::Delivery);
            order.vendor_id = Some(VendorId::new(Ulid::from_u128(n)));
            for line in &mut order.lines {
                line.quoted_unit_price = quoted.map(|minor| Money::new(CurrencyCode::VND, minor));
            }
            run_ready(intake.submit(&order)).expect("the store accepts it")
        };

        let listed = from(0xA1, "CN1:1", Some(140_000));
        assert_eq!(last_unit_price(&log), 140_000);
        assert_eq!(
            last_price_list(&log),
            Some(code.clone()),
            "the line names its list"
        );
        assert!(!listed.repriced, "the app quoted the list's price");
        let actor = Actor {
            employee_id: EmployeeId::new(Ulid::from_u128(10)),
            device_id: DeviceId::new(Ulid::from_u128(20)),
        };
        run_ready(edge.add_line_to_order(actor, listed.order_id, a_margherita_choice()))
            .expect("the till adds a line");
        assert_eq!(
            last_unit_price(&log),
            140_000,
            "a line the till adds is priced from the vendor's list too"
        );
        assert_eq!(last_price_list(&log), Some(code.clone()));

        let quoted_delivery = from(0xA1, "CN1:2", Some(135_000));
        assert!(
            quoted_delivery.repriced,
            "a quote at the delivery price is beyond the tolerance of the list's"
        );
        from(0xA2, "CN2:1", None);
        assert_eq!(
            last_unit_price(&log),
            135_000,
            "a list the book does not carry"
        );
        assert_eq!(
            last_price_list(&log),
            None,
            "the channel's prices priced it"
        );
        let unlisted = from(0xA3, "CN3:1", None);
        assert_eq!(
            last_unit_price(&log),
            135_000,
            "a vendor that names no list"
        );
        assert_eq!(last_price_list(&log), None, "a vendor that names no list");
        run_ready(edge.add_line_to_order(actor, unlisted.order_id, a_margherita_choice()))
            .expect("the till adds a line");
        assert_eq!(
            last_price_list(&log),
            None,
            "a line the till adds to a channel-priced order names no list"
        );

        // A guest's QR order and a table's line are priced from the store's own book.
        run_ready(intake.submit(&one_margherita("QR-9", SalesChannel::Qr)))
            .expect("the store accepts it");
        assert_eq!(last_price_list(&log), None, "a QR order names no list");
        let table_id = TableId::new(Ulid::from_u128(42));
        run_ready(edge.seat_table(actor, table_id, None)).expect("seat the table");
        run_ready(edge.add_line(actor, table_id, a_table_line())).expect("a table's line");
        assert_eq!(last_price_list(&log), None, "a table's line names no list");
    }

    /// One margherita, as the till asks for it on an order.
    fn a_margherita_choice() -> OrderLineChoice {
        OrderLineChoice {
            menu_item_id: margherita(),
            quantity: Quantity::ONE,
            modifier_menu_item_ids: Vec::new(),
            seat: None,
            course_id: None,
            note_present: false,
            typed_unit_price: None,
            weight_source: None,
        }
    }

    /// One margherita, as a device sends it for a table; the edge prices it again (ADR-0290).
    fn a_table_line() -> LineDraft {
        LineDraft {
            menu_item_id: margherita(),
            display_name: DisplayName::new("device copy"),
            quantity: Quantity::ONE,
            unit_price: Money::new(CurrencyCode::VND, 1),
            line_total: Money::new(CurrencyCode::VND, 1),
            tax_class_id: EdgeSession::standard_tax_class(),
            tax_rate: Ratio::basis_points(1_000).expect("a valid rate"),
            seat: None,
            course_id: None,
            modifier_menu_item_ids: Vec::new(),
            note_present: false,
        }
    }

    /// ADR-0302 decision 4: a malformed code names no list, even where the book and the vendor's
    /// entry both carry it, so the order is priced from the channel's prices and records none:
    /// the catalogue and the recorded list are one decision.
    #[test]
    fn a_malformed_code_prices_and_records_no_list() {
        let bad: PriceListCode = serde_json::from_value(serde_json::json!("app-a"))
            .expect("read from the wire as any string");
        assert!(!bad.is_valid());
        let book = MenuBook::new()
            .with(SalesChannel::Delivery, catalog_at(135_000))
            .with_price_list(SalesChannel::Delivery, bad.clone(), catalog_at(140_000));
        let mut session = seeded_session().with_menu_book(book);
        let mut listing = vendor(0xA4, None);
        listing.price_list_code = Some(bad);
        session.vendors = PublishedVendors::new(vec![listing]);
        let vendor_id = Some(VendorId::new(Ulid::from_u128(0xA4)));
        let (_, code) = session.pricing_for_order(SalesChannel::Delivery, vendor_id);
        assert_eq!(code, None);
        let log = FakeStore::default();
        let edge = Edge::new(
            log.clone(),
            StoreIdentity::for_store(store()),
            session,
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seed the id generator");
        let intake = EdgeOrderIn::new(
            Arc::new(edge),
            InMemoryQueueNumbers::new(),
            DeviceId::new(Ulid::from_u128(20)),
        );
        let mut order = one_margherita("CN4:1", SalesChannel::Delivery);
        order.vendor_id = vendor_id;
        run_ready(intake.submit(&order)).expect("the store accepts it");
        assert_eq!(last_unit_price(&log), 135_000, "the channel's price");
        assert_eq!(last_price_list(&log), None);
    }
}

/// QR ordering is one switch, the `qr_ordering_enabled` capability (ADR-0160 decision 5). The intake
/// refuses a QR order where the store's configuration switches it off, and decides by the channel
/// list alone, as before the switch, where the configuration does not carry it. Each case reads its
/// configuration through the edge's own reader, as a synced document arrives.
mod qr_switch {
    use std::sync::Arc;

    use pos_edge::config_client::session_from_config;
    use pos_edge::{Edge, EdgeOrderIn, InMemoryQueueNumbers, InMemoryReceipts, StoreIdentity};
    use pos_fakes::FakeStore;
    use pos_fakes::executor::run_ready;
    use pos_ports::PortError;
    use pos_ports::order_in::{
        ExternalReference, InboundOrder, InboundOrderLine, OrderAcceptance, OrderIn,
    };
    use pos_proto::SalesChannel;
    use pos_proto::error::ErrorStatus;
    use pos_proto::ids::{DeviceId, MenuItemId, TableId};
    use pos_proto::quantity::Quantity;
    use pos_proto::ulid::Ulid;
    use pos_proto::wire_enum::Open;

    use super::{seeded_session, store};

    /// What submitting `channel`'s order does at a store whose synced configuration is `document`.
    fn submit_under(
        document: &serde_json::Value,
        channel: SalesChannel,
    ) -> Result<OrderAcceptance, PortError> {
        let edge = Edge::new(
            FakeStore::default(),
            StoreIdentity::for_store(store()),
            session_from_config(&seeded_session(), document),
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seed the id generator");
        let intake = EdgeOrderIn::new(
            Arc::new(edge),
            InMemoryQueueNumbers::new(),
            DeviceId::new(Ulid::from_u128(20)),
        );
        run_ready(intake.submit(&InboundOrder {
            external_reference: ExternalReference::parse("ORDER-1").expect("a valid reference"),
            sales_channel: Open::from_known(channel),
            store_id: store(),
            table_id: (channel == SalesChannel::Qr).then(|| TableId::new(Ulid::from_u128(42))),
            subject_id: None,
            vendor_id: None,
            lines: vec![InboundOrderLine {
                menu_item_id: MenuItemId::new(Ulid::from_u128(500)),
                quantity: Quantity::ONE,
                modifier_menu_item_ids: Vec::new(),
                quoted_unit_price: None,
                note: None,
            }],
            placed_at: pos_contract_tests::fixtures::instant(),
        }))
    }

    /// The refusal a submit under `document` met, which must be the channel list's or the switch's.
    fn refusal(document: &serde_json::Value) -> String {
        let refused = submit_under(document, SalesChannel::Qr)
            .expect_err("the store does not take this QR order");
        assert_eq!(refused.status(), ErrorStatus::FailedPrecondition);
        refused.message().to_owned()
    }

    #[test]
    fn with_no_switch_the_channel_list_alone_decides_as_before() {
        for allowing in [
            serde_json::json!({}),
            serde_json::json!({ "channels": { "enabled": ["SALES_CHANNEL_QR", "SALES_CHANNEL_DINE_IN"] } }),
        ] {
            assert!(
                submit_under(&allowing, SalesChannel::Qr)
                    .expect("an edge that updates before its cloud takes what it took")
                    .created,
                "{allowing}"
            );
        }
        let message = refusal(&serde_json::json!({
            "channels": { "enabled": ["SALES_CHANNEL_DINE_IN"] },
        }));
        assert!(
            message.contains("sales channel"),
            "the list refuses it: {message}"
        );
    }

    #[test]
    fn the_switch_published_off_refuses_it_even_where_the_list_names_qr() {
        // As a cloud that knows the switch publishes it off: `qr.enabled` follows it.
        let message = refusal(&serde_json::json!({
            "qr_ordering_enabled": false,
            "qr": { "enabled": false },
            "channels": { "enabled": ["SALES_CHANNEL_QR"] },
        }));
        assert!(
            message.contains("qr_ordering_enabled"),
            "it names the switch: {message}"
        );
    }

    #[test]
    fn the_flag_as_it_was_before_the_switch_decides_nothing() {
        // The console's capability form published every flag, this one `false`, while nothing read
        // it and the guest page took orders. A store like that keeps taking them at this edge.
        for stale in [
            serde_json::json!({ "qr_ordering_enabled": false }),
            serde_json::json!({ "qr_ordering_enabled": false, "qr": { "enabled": true } }),
        ] {
            assert!(
                submit_under(&stale, SalesChannel::Qr)
                    .expect("a flag nothing read does not refuse")
                    .created,
                "{stale}"
            );
        }
    }

    #[test]
    fn the_switch_on_still_leaves_the_channel_list_to_apply() {
        assert!(
            submit_under(
                &serde_json::json!({ "qr_ordering_enabled": true, "qr": { "enabled": true } }),
                SalesChannel::Qr,
            )
            .expect("the switch is on and nothing restricts the channel")
            .created
        );
        let message = refusal(&serde_json::json!({
            "qr_ordering_enabled": true,
            "channels": { "enabled": ["SALES_CHANNEL_DINE_IN"] },
        }));
        assert!(
            message.contains("sales channel"),
            "the list refuses it: {message}"
        );
    }

    #[test]
    fn the_switch_off_decides_nothing_about_another_channel() {
        let switched_off = serde_json::json!({
            "qr_ordering_enabled": false,
            "qr": { "enabled": false },
        });
        assert!(
            submit_under(&switched_off, SalesChannel::Takeaway)
                .expect("a takeaway order does not ask the QR switch")
                .created
        );
    }
}

/// ADR-0215 decision 1: a delivery order names its vendor, an opaque id, on the order it opens;
/// any other order names none.
mod vendor {
    use std::num::NonZeroU32;
    use std::sync::Arc;

    use pos_edge::{Edge, EdgeOrderIn, InMemoryQueueNumbers, InMemoryReceipts, StoreIdentity};
    use pos_fakes::FakeStore;
    use pos_fakes::executor::run_ready;
    use pos_ports::event_store::{EventQuery, EventStore};
    use pos_ports::order_in::{ExternalReference, InboundOrder, InboundOrderLine, OrderIn};
    use pos_proto::SalesChannel;
    use pos_proto::events::SalesOrderOpened;
    use pos_proto::ids::{DeviceId, MenuItemId, VendorId};
    use pos_proto::quantity::Quantity;
    use pos_proto::ulid::Ulid;
    use pos_proto::wire_enum::Open;

    use super::{seeded_session, store};

    fn order(reference: &str, channel: SalesChannel, vendor_id: Option<VendorId>) -> InboundOrder {
        InboundOrder {
            external_reference: ExternalReference::parse(reference).expect("a valid reference"),
            sales_channel: Open::from_known(channel),
            store_id: store(),
            table_id: None,
            subject_id: None,
            vendor_id,
            lines: vec![InboundOrderLine {
                menu_item_id: MenuItemId::new(Ulid::from_u128(500)),
                quantity: Quantity::ONE,
                modifier_menu_item_ids: Vec::new(),
                quoted_unit_price: None,
                note: None,
            }],
            placed_at: pos_contract_tests::fixtures::instant(),
        }
    }

    #[test]
    fn a_delivery_order_names_its_vendor_on_the_order_it_opens() {
        let log = FakeStore::default();
        let edge = Edge::new(
            log.clone(),
            StoreIdentity::for_store(store()),
            seeded_session(),
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seed the id generator");
        let intake = EdgeOrderIn::new(
            Arc::new(edge),
            InMemoryQueueNumbers::new(),
            DeviceId::new(Ulid::from_u128(20)),
        );
        let vendor = VendorId::new(Ulid::from_u128(77));
        for submitted in [
            order(
                "01J0000000000000000000CN01:A1",
                SalesChannel::Delivery,
                Some(vendor),
            ),
            order("TAKE-1", SalesChannel::Takeaway, None),
        ] {
            run_ready(intake.submit(&submitted)).expect("accepted");
        }
        let query = EventQuery::first(store(), NonZeroU32::new(100).expect("a positive limit"));
        let vendors: Vec<Option<VendorId>> = run_ready(log.read(&query))
            .expect("read the log")
            .into_iter()
            .filter(|envelope| envelope.event_type.as_str() == "sales.order.opened")
            .map(|envelope| {
                let opened: SalesOrderOpened = envelope.data.decode().expect("decodes");
                opened.vendor_id
            })
            .collect();
        assert_eq!(vendors, [Some(vendor), None]);
    }
}

/// An inbound order's choices are checked as a till's line is (ADR-0127 decision 5).
///
/// Regression: the table and counter paths refused a pizza with no size, but a QR guest, a
/// marketplace or a partner could send the same line — or name any priced item as a modifier — and
/// it was made and charged, because only those paths ran the group check.
mod modifier_groups {
    use std::sync::Arc;

    use pos_edge::{
        Edge, EdgeOrderIn, EdgeSession, InMemoryQueueNumbers, InMemoryReceipts, StoreIdentity,
    };
    use pos_fakes::FakeStore;
    use pos_fakes::executor::run_ready;
    use pos_ports::order_in::{ExternalReference, InboundOrder, InboundOrderLine, OrderIn};
    use pos_proto::SalesChannel;
    use pos_proto::error::ErrorStatus;
    use pos_proto::ids::{DeviceId, MenuItemId, ModifierGroupId};
    use pos_proto::locale::{TaxRate, TaxRateTable};
    use pos_proto::menu::{MenuCatalog, MenuEntry, MenuModifierGroup};
    use pos_proto::money::{CurrencyCode, Money};
    use pos_proto::quantity::Quantity;
    use pos_proto::text::DisplayName;
    use pos_proto::ulid::Ulid;
    use pos_proto::wire_enum::Open;

    use super::store;

    fn item(n: u128) -> MenuItemId {
        MenuItemId::new(Ulid::from_u128(n))
    }

    /// A pizza (500) that requires one size from 30 cm (601) or 40 cm (602); a cheese (600) that
    /// the store sells but no group of the pizza offers.
    fn intake() -> EdgeOrderIn<FakeStore, InMemoryQueueNumbers> {
        let class = EdgeSession::standard_tax_class();
        let vnd = |minor| Money::new(CurrencyCode::VND, minor);
        let size = ModifierGroupId::new(Ulid::from_u128(9));
        let menu = MenuCatalog::new()
            .with(
                MenuEntry::new(
                    item(500),
                    DisplayName::new("Margherita"),
                    vnd(120_000),
                    class,
                )
                .with_modifier_groups(vec![size]),
            )
            .with(MenuEntry::new(
                item(601),
                DisplayName::new("30 cm"),
                vnd(0),
                class,
            ))
            .with(MenuEntry::new(
                item(602),
                DisplayName::new("40 cm"),
                vnd(40_000),
                class,
            ))
            .with(MenuEntry::new(
                item(600),
                DisplayName::new("Cheese"),
                vnd(20_000),
                class,
            ))
            .with_modifier_group(MenuModifierGroup::new(
                size,
                DisplayName::new("Size"),
                (1, 1),
                vec![item(601), item(602)],
            ));
        let rates = TaxRateTable::new().with(class, SalesChannel::Qr, TaxRate::from_percent(10));
        let session = EdgeSession::bootstrap()
            .with_menu(menu)
            .with_tax_rates(rates);
        let edge = Edge::new(
            FakeStore::default(),
            StoreIdentity::for_store(store()),
            session,
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seed the id generator");
        EdgeOrderIn::new(
            Arc::new(edge),
            InMemoryQueueNumbers::new(),
            DeviceId::new(Ulid::from_u128(20)),
        )
    }

    fn order(reference: &str, modifiers: Vec<MenuItemId>) -> InboundOrder {
        InboundOrder {
            external_reference: ExternalReference::parse(reference).expect("a valid reference"),
            sales_channel: Open::from_known(SalesChannel::Qr),
            store_id: store(),
            table_id: None,
            subject_id: None,
            vendor_id: None,
            lines: vec![InboundOrderLine {
                menu_item_id: item(500),
                quantity: Quantity::ONE,
                modifier_menu_item_ids: modifiers,
                quoted_unit_price: None,
                note: None,
            }],
            placed_at: pos_contract_tests::fixtures::instant(),
        }
    }

    #[test]
    fn a_pizza_with_no_size_is_refused_on_the_inbound_path_too() {
        let refused = run_ready(intake().submit(&order("QR-M1", Vec::new())))
            .expect_err("a required group left empty is refused");
        assert_eq!(refused.status(), ErrorStatus::InvalidArgument);
    }

    #[test]
    fn a_modifier_no_group_offers_is_refused_on_the_inbound_path_too() {
        let refused = run_ready(intake().submit(&order("QR-M2", vec![item(601), item(600)])))
            .expect_err("a modifier the pizza does not offer is refused");
        assert_eq!(refused.status(), ErrorStatus::InvalidArgument);
    }

    #[test]
    fn a_choice_inside_the_rules_is_accepted_and_priced() {
        let accepted = run_ready(intake().submit(&order("QR-M3", vec![item(602)])))
            .expect("a pizza with one size is accepted");
        assert!(accepted.created);
    }
}
