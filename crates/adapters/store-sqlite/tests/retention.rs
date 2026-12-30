// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Retention: an event goes only once it is synced **and** old, and what stays still verifies
//! ([ADR-0145](../../../../docs/adr/0145-the-edge-keeps-events-until-synced-and-n-days-old.md)).
//!
//! The rules the store itself enforces are the ones tested here: an event the link has not
//! acknowledged stays however old it is, the chain head always stays, deletion is a prefix in
//! commit order, and the chain walk starts from the checkpoint so the kept log is still checked
//! link by link. The caller's part, moving `before` back past anything still open, is the edge's
//! and is tested there.

#![allow(
    clippy::expect_used,
    reason = "test scaffolding: a failed temp dir, runtime, or writer reply is an unrecoverable fault"
)]

use core::future::Future;
use core::num::NonZeroU32;

use pos_ports::event_store::{EventQuery, EventStore, OutboxPosition};
use pos_ports::{Transactional, TxContext};
use pos_proto::chain::ChainStatus;
use pos_proto::envelope::{EventEnvelope, EventTypeRef, RawPayload};
use pos_proto::events::EventType;
use pos_proto::ids::{BrandId, DeviceId, EventId, StoreId, TenantId};
use pos_proto::time::{BusinessDate, Timestamp};
use pos_proto::ulid::Ulid;
use store_sqlite::SqliteStore;
use tempfile::TempDir;

/// 2026-01-01T00:00:00Z. Event `n` happens `n` minutes after it.
const BASE_MS: i64 = 1_767_225_600_000;

fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("build a current-thread tokio runtime")
        .block_on(future)
}

fn store_id() -> StoreId {
    StoreId::new(Ulid::from_u128(0xB00))
}

fn minute(n: i64) -> Timestamp {
    Timestamp::from_milliseconds_since_epoch(BASE_MS + n * 60_000).expect("instant")
}

fn far_future() -> Timestamp {
    minute(1_000_000)
}

fn envelope(n: u128) -> EventEnvelope<RawPayload> {
    EventEnvelope {
        event_id: EventId::new(Ulid::from_u128(0x1000 + n)),
        event_type: EventTypeRef::from_known(EventType::BillingBillSettled),
        event_time: minute(i64::try_from(n).expect("small")),
        business_date: BusinessDate::from_ymd(2026, 1, 1).expect("date"),
        schema_version: 1,
        tenant_id: TenantId::new(Ulid::from_u128(1)),
        brand_id: BrandId::new(Ulid::from_u128(2)),
        store_id: store_id(),
        device_id: DeviceId::new(Ulid::from_u128(3)),
        employee_id: None,
        shift_id: None,
        chain: None,
        data: RawPayload::encode(&serde_json::json!({ "n": n })).expect("payload"),
    }
}

struct Fixture {
    _dir: TempDir,
    store: SqliteStore,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = SqliteStore::open(dir.path().join("store.db")).expect("open");
        Self { _dir: dir, store }
    }

    /// Events `first..=last`, in batches, the way an edge commits them.
    fn append(&self, first: u128, last: u128) {
        block_on(async {
            let mut next = first;
            while next <= last {
                let upto = (next + 250).min(last + 1);
                let batch: Vec<_> = (next..upto).map(envelope).collect();
                let mut tx = self.store.begin().await.expect("begin");
                self.store.append(&mut tx, &batch).await.expect("append");
                tx.commit().await.expect("commit");
                next = upto;
            }
        });
    }

    /// The link acknowledges the oldest `count` unacknowledged events.
    fn acknowledge(&self, count: u32) {
        block_on(async {
            let batch = self
                .store
                .outbox_batch(
                    store_id(),
                    OutboxPosition::START,
                    NonZeroU32::new(count).expect("positive"),
                )
                .await
                .expect("read the outbox");
            let through = batch.last().expect("something to acknowledge").position;
            self.store
                .acknowledge_outbox(store_id(), through)
                .await
                .expect("acknowledge");
        });
    }

    fn prune(&self, before: Timestamp) -> u64 {
        block_on(self.store.prune_events(store_id(), before)).expect("prune")
    }

    fn kept(&self) -> usize {
        let query = EventQuery::first(store_id(), NonZeroU32::new(10_000).expect("positive"));
        block_on(self.store.read(&query)).expect("read").len()
    }

    fn verify(&self) -> ChainStatus {
        block_on(self.store.verify_chain(store_id())).expect("verify")
    }
}

fn intact_with(status: &ChainStatus, expected: u64) {
    assert!(
        matches!(status, ChainStatus::Intact { checked, .. } if *checked == expected),
        "the kept log must verify, with {expected} records checked from the checkpoint: {status:?}"
    );
}

/// However old, an event the link has not acknowledged stays. This is the rule that lets a store
/// be offline for months and lose nothing.
#[test]
fn an_unsynced_event_is_never_deleted() {
    let fixture = Fixture::new();
    fixture.append(1, 10);
    assert_eq!(fixture.prune(far_future()), 0);
    assert_eq!(fixture.kept(), 10);
}

/// Only the synced prefix goes, and what stays verifies from the checkpoint.
#[test]
fn the_synced_prefix_goes_and_the_rest_still_verifies() {
    let fixture = Fixture::new();
    fixture.append(1, 10);
    fixture.acknowledge(6);

    assert_eq!(fixture.prune(far_future()), 6);
    assert_eq!(fixture.kept(), 4);
    intact_with(&fixture.verify(), 4);
    assert_eq!(
        fixture.prune(far_future()),
        0,
        "a second sweep finds nothing"
    );
}

/// A synced event that is not yet old stays: `before` is exclusive.
#[test]
fn a_young_event_stays_even_when_synced() {
    let fixture = Fixture::new();
    fixture.append(1, 10);
    fixture.acknowledge(10);

    // Events 1 and 2 are before minute 3; event 3 is at it.
    assert_eq!(fixture.prune(minute(3)), 2);
    assert_eq!(fixture.kept(), 8);
    intact_with(&fixture.verify(), 8);
}

/// The chain head always stays, so the next record continues the chain instead of restarting it
/// at `seq` 1, which would reuse positions the cloud already holds.
#[test]
fn the_head_stays_and_the_chain_continues() {
    let fixture = Fixture::new();
    fixture.append(1, 10);
    fixture.acknowledge(10);

    assert_eq!(fixture.prune(far_future()), 9);
    assert_eq!(fixture.kept(), 1);
    intact_with(&fixture.verify(), 1);

    fixture.append(11, 12);
    intact_with(&fixture.verify(), 3);
    let anchor = block_on(fixture.store.chain_head(store_id()))
        .expect("head")
        .expect("a chained store");
    assert_eq!(anchor.seq, 12, "the chain went on from where it was");
}

/// A sweep bigger than one chunk finishes, chunk by chunk.
#[test]
fn a_long_sweep_runs_in_chunks() {
    let fixture = Fixture::new();
    fixture.append(1, 2_100);
    fixture.acknowledge(2_100);

    assert_eq!(fixture.prune(far_future()), 2_099);
    assert_eq!(fixture.kept(), 1);
    intact_with(&fixture.verify(), 1);
}

/// An invoice under `symbol`, or one still waiting for the vendor's number at sequence 0.
fn invoice(n: u128, symbol: &str, sequence: u32) -> EventEnvelope<RawPayload> {
    let source = if sequence == 0 {
        "EINVOICE_NUMBER_SOURCE_VENDOR"
    } else {
        "EINVOICE_NUMBER_SOURCE_POS"
    };
    EventEnvelope {
        event_type: EventTypeRef::from_known(EventType::FiscalInvoiceIssued),
        data: RawPayload::encode(&serde_json::json!({
            "bill_id": Ulid::from_u128(n).to_string(),
            "invoice": {
                "kind": "EINVOICE_KIND_ORIGINAL",
                "invoice_symbol": symbol,
                "invoice_sequence": sequence,
                "issued_on": "2026-01-01",
                "total": { "currency_code": "VND", "amount_minor": 1 },
                "number_source": source,
            },
        }))
        .expect("payload"),
        ..envelope(n)
    }
}

/// ADR-0347: what a delete is about to lose, it keeps, and a later, lower one never lowers it.
#[test]
fn a_deleted_invoice_leaves_its_symbols_last_number() {
    let fixture = Fixture::new();
    let batch = [
        invoice(1, "1C26TAA", 41),
        invoice(2, "1C26TAB", 7),
        invoice(3, "1C26TAA", 42),
        invoice(4, "1C26TAC", 0),
        envelope(5),
        invoice(6, "1C26TAA", 40),
        envelope(7),
    ];
    block_on(async {
        let mut tx = fixture.store.begin().await.expect("begin");
        fixture.store.append(&mut tx, &batch).await.expect("append");
        tx.commit().await.expect("commit");
    });
    let counters = || {
        let mut all = block_on(fixture.store.invoice_counters(store_id())).expect("reads");
        all.sort();
        all.into_iter()
            .map(|(symbol, last)| (symbol.as_str().to_owned(), last))
            .collect::<Vec<_>>()
    };
    assert_eq!(counters(), [], "nothing deleted, nothing to keep");
    fixture.acknowledge(7);
    assert_eq!(fixture.prune(minute(5)), 4);
    let kept = [("1C26TAA".to_owned(), 42), ("1C26TAB".to_owned(), 7)];
    assert_eq!(counters(), kept);
    assert_eq!(fixture.prune(far_future()), 2);
    assert_eq!(counters(), kept);
}

fn numbered(n: u128, number: &str) -> EventEnvelope<RawPayload> {
    EventEnvelope {
        event_type: EventTypeRef::from_known(EventType::FiscalInvoiceNumbered),
        data: RawPayload::encode(&serde_json::json!({
            "number": { "bill_id": Ulid::from_u128(n).to_string(), "invoice_number": number },
        }))
        .expect("payload"),
        ..envelope(n)
    }
}

fn append(fixture: &Fixture, batch: &[EventEnvelope<RawPayload>]) {
    block_on(async {
        let mut tx = fixture.store.begin().await.expect("begin");
        fixture.store.append(&mut tx, batch).await.expect("append");
        tx.commit().await.expect("commit");
    });
}

/// ADR-0347 decision 2: a number the vendor gave counts, in the shape the store can read.
#[test]
fn a_deleted_vendor_number_leaves_its_symbols_last_number() {
    let fixture = Fixture::new();
    append(
        &fixture,
        &[
            numbered(1, "1C26TAA/00000042"),
            numbered(2, "no-number-of-ours"),
            envelope(3),
        ],
    );
    fixture.acknowledge(3);
    assert_eq!(fixture.prune(far_future()), 2);
    let kept = block_on(fixture.store.invoice_counters(store_id())).expect("reads");
    let kept: Vec<_> = kept
        .iter()
        .map(|(symbol, last)| (symbol.as_str(), *last))
        .collect();
    assert_eq!(kept, [("1C26TAA", 42)]);
}

/// ADR-0347 decision 1: a number that cannot be read is never deleted, nor anything with it.
#[test]
fn an_unreadable_invoice_stops_the_delete() {
    let fixture = Fixture::new();
    let broken = EventEnvelope {
        data: RawPayload::encode(&serde_json::json!({ "bill_id": "not an id" })).expect("payload"),
        ..invoice(2, "1C26TAA", 1)
    };
    append(&fixture, &[envelope(1), broken, envelope(3)]);
    fixture.acknowledge(3);
    block_on(fixture.store.prune_events(store_id(), far_future())).expect_err("refused");
    assert_eq!(fixture.kept(), 3);
}

/// ADR-0381: each business day is counted with its commit, a repeat is not, and the total outlives the events.
#[test]
fn a_business_days_total_outlives_its_events() {
    let fixture = Fixture::new();
    let day = |day| BusinessDate::from_ymd(2026, 1, day).expect("date");
    let on = |n: u128, date| EventEnvelope {
        business_date: date,
        ..envelope(n)
    };
    let commit = |events: Vec<EventEnvelope<RawPayload>>| {
        block_on(async {
            let mut tx = fixture.store.begin().await.expect("begin");
            fixture
                .store
                .append(&mut tx, &events)
                .await
                .expect("append");
            tx.commit().await.expect("commit");
        });
    };
    let totals = |before, limit| {
        block_on(fixture.store.day_totals(store_id(), before, limit)).expect("totals")
    };
    // An event of the first day arrives after the second has begun, and one is committed twice.
    commit(vec![on(1, day(1)), on(2, day(1))]);
    commit(vec![on(3, day(2)), on(4, day(1)), on(4, day(1))]);
    assert_eq!(totals(day(3), 100), None, "events wait to be sent");
    fixture.acknowledge(4);
    let brief = |days: Option<Vec<store_sqlite::DayTotal>>| -> Vec<_> {
        let days = days.expect("nothing waits");
        let of = |day: &store_sqlite::DayTotal| (day.business_date, day.events, day.last_event_id);
        days.iter().map(of).collect()
    };
    let (first, second) = (
        (day(1), 3, envelope(4).event_id),
        (day(2), 1, envelope(3).event_id),
    );
    let all = totals(day(3), 100);
    assert_eq!(brief(all.clone()), [second, first], "newest first");
    assert_eq!(brief(totals(day(2), 100)), [first], "the days before one");
    assert_eq!(brief(totals(day(3), 1)), [second], "the newest of them");

    let held = |date| {
        block_on(fixture.store.day_events(store_id(), date, 0))
            .expect("the day's events")
            .event_ids
    };
    assert_eq!(held(day(1)), [1, 2, 4].map(|n| envelope(n).event_id));
    assert_eq!(fixture.prune(far_future()), 3, "all but the head");
    assert_eq!(totals(day(3), 100), all, "the totals stay");
    assert_eq!(held(day(1)), [envelope(4).event_id]);
    assert!(held(day(2)).is_empty());
    let kept = block_on(
        fixture
            .store
            .events_by_id(store_id(), vec![envelope(1).event_id, envelope(4).event_id]),
    );
    let kept: Vec<_> = kept
        .expect("read")
        .iter()
        .map(|event| event.event_id)
        .collect();
    assert_eq!(kept, [envelope(4).event_id], "only what it still holds");
}

/// A long day is read a part at a time, and every part of it.
#[test]
fn a_long_days_events_are_read_in_parts() {
    let fixture = Fixture::new();
    fixture.append(1, 2_300);
    let day = BusinessDate::from_ymd(2026, 1, 1).expect("date");
    let (mut ids, mut parts, mut after) = (Vec::new(), 0, Some(0));
    while let Some(from) = after {
        let part = block_on(fixture.store.day_events(store_id(), day, from)).expect("a part");
        ids.extend(part.event_ids);
        after = part.next;
        parts += 1;
    }
    assert_eq!(parts, 3);
    let committed: Vec<_> = (1..=2_300).map(|n| envelope(n).event_id).collect();
    assert_eq!(ids, committed);
}
