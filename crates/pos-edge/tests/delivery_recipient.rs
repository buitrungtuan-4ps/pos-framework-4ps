// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A delivery order's recipient, typed at the till
//! ([ADR-0265](../../../docs/adr/0265-a-delivery-recipient-typed-at-the-till-stays-on-the-store.md)):
//! refused unless the store turned `counter.delivery_recipient` on, kept in the subject store and in
//! no event, only for an open delivery order, hidden once the setting is off, cleared by an empty
//! recipient, and masked on its own expiry, which an edit does not extend. Fake data only.

use std::num::NonZeroU32;
use std::sync::Arc;

use pos_core::decision::Actor;
use pos_edge::app::{AppError, Recipient};
use pos_edge::{Edge, EdgeSession, InMemoryReceipts, StoreIdentity};
use pos_fakes::FakeStore;
use pos_fakes::executor::run_ready;
use pos_ports::event_store::{EventQuery, EventStore};
use pos_ports::subject_store::SubjectStore;
use pos_proto::SalesChannel;
use pos_proto::counter::{DeliveryRecipient, PublishedCounter};
use pos_proto::ids::{DeviceId, EmployeeId, OrderId, StoreId, SubjectId};
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::Open;

/// A fake recipient; no real person, phone or address.
const FAKE_NAME: &str = "Fake Recipient 9";
const FAKE_PHONE: &str = "0900 000 000";
const FAKE_ADDRESS: &str = "1 Fake Street, Demo Ward";

fn cashier() -> Actor {
    Actor {
        employee_id: EmployeeId::new(Ulid::from_u128(10)),
        device_id: DeviceId::new(Ulid::from_u128(20)),
    }
}

fn store_id() -> StoreId {
    StoreId::new(Ulid::from_u128(1))
}

fn counter(store: FakeStore, recipient: DeliveryRecipient, days: u16) -> Edge<FakeStore> {
    let mut session = EdgeSession::bootstrap();
    session.counter = PublishedCounter {
        delivery_recipient: Open::from_known(recipient),
        delivery_recipient_retention_days: Some(days),
        ..PublishedCounter::default()
    };
    Edge::new(
        store,
        StoreIdentity::for_store(store_id()),
        session,
        Arc::new(InMemoryReceipts::new()),
    )
    .expect("seed the id generator")
}

async fn open(edge: &Edge<FakeStore>, channel: SalesChannel) -> OrderId {
    edge.open_counter_order(cashier(), channel)
        .await
        .expect("opens a counter order")
        .order_id
}

fn fake() -> Recipient {
    Recipient::parse(Some(FAKE_NAME), Some(FAKE_PHONE), Some(FAKE_ADDRESS)).expect("within bounds")
}

#[test]
fn a_recipient_is_refused_where_the_store_keeps_none() {
    run_ready(async {
        let edge = counter(FakeStore::default(), DeliveryRecipient::Off, 30);
        let order = open(&edge, SalesChannel::Delivery).await;
        let refused = edge.set_recipient(cashier(), order, fake()).await;
        assert!(
            matches!(refused, Err(AppError::RecipientOff)),
            "{refused:?}"
        );
    });
}

#[test]
fn a_recipient_is_bounded_and_never_shown_by_debug() {
    assert!(Recipient::parse(Some(&"x".repeat(121)), None, None).is_err());
    assert!(Recipient::parse(None, Some(&"1".repeat(33)), None).is_err());
    assert!(Recipient::parse(None, None, Some(&"x".repeat(501))).is_err());
    assert!(Recipient::parse(None, None, Some("line one\nline two")).is_err());
    assert!(
        Recipient::parse(Some("  "), None, None)
            .expect("blank")
            .is_empty()
    );
    assert_eq!(format!("{:?}", fake()), "Recipient(..)");
}

#[test]
fn a_recipient_stays_on_the_store_for_an_open_delivery_order_only() {
    run_ready(async {
        let store = FakeStore::default();
        let edge = counter(store.clone(), DeliveryRecipient::On, 7);
        let takeaway = open(&edge, SalesChannel::Takeaway).await;
        let refused = edge.set_recipient(cashier(), takeaway, fake()).await;
        assert!(
            matches!(refused, Err(AppError::UnknownOrder)),
            "{refused:?}"
        );

        let order = open(&edge, SalesChannel::Delivery).await;
        edge.set_recipient(cashier(), order, fake())
            .await
            .expect("writes");
        let read = edge.recipient(cashier(), order).await.expect("reads");
        assert_eq!(read, fake());

        let query = EventQuery::first(store_id(), NonZeroU32::new(200).expect("a positive limit"));
        let events = store.read(&query).await.expect("reads the log");
        assert!(!events.is_empty());
        for value in [FAKE_NAME, FAKE_PHONE, FAKE_ADDRESS] {
            assert!(
                events
                    .iter()
                    .all(|event| !event.data.as_json().contains(value)),
                "no event carries {value}"
            );
        }

        // Kept for the store's seven days from the first write; an edit keeps that expiry.
        let subject = SubjectId::new(order.as_ulid());
        let kept = store
            .fetch(store_id(), subject)
            .await
            .expect("fetches")
            .expect("kept");
        let week = 7 * 24 * 60 * 60 * 1_000;
        assert_eq!(
            kept.retain_until
                .map(Timestamp::as_milliseconds_since_epoch),
            Some(kept.collected_at.as_milliseconds_since_epoch() + week)
        );
        let edited = Recipient::parse(Some(FAKE_NAME), None, None).expect("within bounds");
        edge.set_recipient(cashier(), order, edited.clone())
            .await
            .expect("edits");
        let after = store
            .fetch(store_id(), subject)
            .await
            .expect("fetches")
            .expect("kept");
        assert_eq!(
            after.retain_until, kept.retain_until,
            "an edit does not extend it"
        );
        assert_eq!(
            edge.recipient(cashier(), order).await.expect("reads"),
            edited
        );

        let hidden = counter(store.clone(), DeliveryRecipient::Off, 7);
        assert!(
            hidden
                .recipient(cashier(), order)
                .await
                .expect("reads")
                .is_empty(),
            "off hides it"
        );

        edge.set_recipient(cashier(), order, Recipient::default())
            .await
            .expect("clears");
        assert!(
            edge.recipient(cashier(), order)
                .await
                .expect("reads")
                .is_empty(),
            "cleared"
        );

        edge.set_recipient(cashier(), order, fake())
            .await
            .expect("writes again");
        let due = after.retain_until.expect("an expiry");
        store
            .mask_before(store_id(), kept.collected_at, due)
            .await
            .expect("sweeps");
        assert!(
            edge.recipient(cashier(), order)
                .await
                .expect("reads")
                .is_empty(),
            "masked on its own day"
        );
    });
}
