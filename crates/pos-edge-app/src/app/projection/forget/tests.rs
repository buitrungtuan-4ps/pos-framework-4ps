// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Ended orders leave memory and nothing else does: what is still open, in an open shift, or waiting
//! for an invoice or for HQ stays, and a replay of an old log holds what the store held then.

use std::num::NonZeroU32;
use std::sync::Arc;

use pos_fakes::FakeStore;
use pos_ports::event_store::EventStore as _;
use pos_ports::{Transactional as _, TxContext as _};
use pos_proto::ClockSource as _;
use pos_proto::einvoice::{CorrectionRequest, EInvoiceKind};
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::ids::{BillId, TableId};
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::Open;
use serde_json::Value;

use crate::app::tests::{a_line, actor, cash, edge, identity, vnd};
use crate::app::{Edge, EdgeSession, Projection};
use crate::clock::SystemClock;
use crate::receipt::InMemoryReceipts;

const DAY_MS: i64 = 86_400_000;

fn table(number: u128) -> TableId {
    TableId::new(Ulid::from_u128(number))
}

fn in_days(days: i64) -> Timestamp {
    let now = SystemClock.now().as_milliseconds_since_epoch();
    Timestamp::from_milliseconds_since_epoch(now + days * DAY_MS).expect("an instant")
}

/// A table seated, served, bumped, paid and cleaned.
async fn a_paid_table(edge: &Edge<FakeStore>, at: TableId) -> BillId {
    edge.seat_table(actor(), at, None).await.expect("seats");
    let line = edge.add_line(actor(), at, a_line()).await.expect("adds");
    {
        let mut held = edge.lock_projection();
        held.mark_bumped(&[line.order_line_id], SystemClock.now());
        held.told_ready.insert(line.order_id);
    }
    let bill = edge.open_bill(actor(), at).await.expect("bills");
    edge.settle_bill(actor(), bill.bill_id, vec![cash(165_000)], None)
        .await
        .expect("settles");
    edge.clean_table(actor(), at).await.expect("cleans");
    bill.bill_id
}

/// How many entries each collection that every order adds to holds.
fn sizes(projection: &Projection) -> [usize; 9] {
    [
        projection.orders.len(),
        projection.order_lines.len(),
        projection.lines.len(),
        projection.bumped_lines.len(),
        projection.order_bill_ids.len(),
        projection.bills.len(),
        projection.settled.len(),
        projection.paid.len(),
        projection.told_ready.len(),
    ]
}

#[test]
fn orders_that_ended_days_ago_leave_memory() {
    pos_fakes::executor::run_ready(async {
        let edge = edge();
        for _ in 0..20 {
            a_paid_table(&edge, table(400)).await;
        }
        assert_eq!(sizes(&edge.lock_projection()), [20; 9]);

        // Yesterday's are kept: today's reads and yesterday's late work still find them.
        assert_eq!(
            edge.forget_ended_orders(in_days(1)).await.expect("forgets"),
            0
        );
        assert_eq!(sizes(&edge.lock_projection()), [20; 9]);

        // Days on, only the order its table still names is held: one a table.
        assert_eq!(
            edge.forget_ended_orders(in_days(3)).await.expect("forgets"),
            19
        );
        assert_eq!(sizes(&edge.lock_projection()), [1; 9]);

        // And the table trades on.
        a_paid_table(&edge, table(400)).await;
        assert_eq!(edge.takings_today().expect("reads").bill_count, 2);
    });
}

#[test]
fn an_order_still_owing_stays_however_old() {
    pos_fakes::executor::run_ready(async {
        let edge = edge();
        edge.seat_table(actor(), table(401), None)
            .await
            .expect("seats");
        edge.add_line(actor(), table(401), a_line())
            .await
            .expect("adds");
        let billed = table(402);
        edge.seat_table(actor(), billed, None).await.expect("seats");
        edge.add_line(actor(), billed, a_line())
            .await
            .expect("adds");
        let bill = edge.open_bill(actor(), billed).await.expect("bills");
        let live = edge.live_orders();

        assert_eq!(
            edge.forget_ended_orders(in_days(90))
                .await
                .expect("forgets"),
            0
        );
        assert_eq!(edge.live_orders(), live);
        edge.settle_bill(actor(), bill.bill_id, vec![cash(165_000)], None)
            .await
            .expect("still settles");
    });
}

#[test]
fn a_bill_in_an_open_shift_stays_until_the_shift_closes() {
    pos_fakes::executor::run_ready(async {
        let edge = edge();
        let shift = edge.open_shift(actor(), vnd(0)).await.expect("opens");
        for number in [403, 403, 404] {
            a_paid_table(&edge, table(number)).await;
        }
        assert_eq!(
            edge.forget_ended_orders(in_days(5)).await.expect("forgets"),
            0
        );

        edge.count_shift(actor(), shift.shift_id, 495_000)
            .await
            .expect("counts");
        let closed = edge
            .close_shift(actor(), shift.shift_id)
            .await
            .expect("closes");
        assert_eq!(
            closed.variance,
            Some(vnd(0)),
            "every bill's cash was counted"
        );
        assert_eq!(
            edge.forget_ended_orders(in_days(5)).await.expect("forgets"),
            1
        );

        // The drawer's last closed shift stays for a handover, without its per-bill rows; the next
        // one to close takes its place.
        let next = edge.open_shift(actor(), vnd(0)).await.expect("opens");
        edge.count_shift(actor(), next.shift_id, 0)
            .await
            .expect("counts");
        edge.close_shift(actor(), next.shift_id)
            .await
            .expect("closes");
        edge.forget_ended_orders(in_days(5)).await.expect("forgets");
        let projection = edge.lock_projection();
        assert_eq!(
            projection.shifts.keys().copied().collect::<Vec<_>>(),
            [next.shift_id]
        );
    });
}

/// HQ may allow the void of an invoiced bill days after it was asked (ADR-0250), and the till needs
/// the bill then.
#[test]
fn a_bill_hq_was_asked_to_correct_stays() {
    pos_fakes::executor::run_ready(async {
        let edge = edge();
        let asked = a_paid_table(&edge, table(405)).await;
        let other = a_paid_table(&edge, table(405)).await;
        a_paid_table(&edge, table(405)).await;
        edge.lock_projection()
            .invoices
            .fold_requested(&CorrectionRequest {
                bill_id: asked,
                amount: vnd(165_000),
                kind: Open::from_known(EInvoiceKind::Unspecified),
                reason_code_id: None,
            });
        edge.forget_ended_orders(in_days(10))
            .await
            .expect("forgets");
        let projection = edge.lock_projection();
        assert!(projection.settled.contains_key(&asked));
        assert!(!projection.settled.contains_key(&other));
    });
}

/// `value` with every id minted lately moved `days` earlier, as though it had been minted then.
fn aged(value: Value, days: i64) -> Value {
    match value {
        Value::String(text) => Value::String(match text.parse::<Ulid>() {
            Ok(id) if id.timestamp_ms() > 0 => {
                let back = u64::try_from(days * DAY_MS).expect("positive");
                Ulid::from_parts(id.timestamp_ms() - back, id.to_u128() & ((1 << 80) - 1))
                    .to_string()
            }
            _ => text,
        }),
        Value::Array(items) => items.into_iter().map(|item| aged(item, days)).collect(),
        Value::Object(fields) => fields
            .into_iter()
            .map(|(key, item)| (key, aged(item, days)))
            .collect(),
        other => other,
    }
}

/// What `edge` logged, as though the store had traded it `days` ago.
async fn log_of(edge: &Edge<FakeStore>, days: i64) -> Vec<EventEnvelope<RawPayload>> {
    let limit = NonZeroU32::new(10_000).expect("positive");
    let events = edge
        .store()
        .read_committed(edge.store_id(), None, limit)
        .await
        .expect("reads");
    events
        .into_iter()
        .map(|event| {
            let mut envelope = event.envelope;
            envelope.chain = None;
            let json = serde_json::to_value(&envelope).expect("encodes");
            let mut envelope: EventEnvelope<RawPayload> =
                serde_json::from_value(aged(json, days)).expect("decodes");
            let then = envelope.event_time.as_milliseconds_since_epoch() - days * DAY_MS;
            envelope.event_time = Timestamp::from_milliseconds_since_epoch(then).expect("instant");
            let session = EdgeSession::bootstrap();
            envelope.business_date = pos_core::business_date::derive_business_date(
                envelope.event_time,
                &session.timezone,
                session.cutoff,
            )
            .expect("a day");
            envelope
        })
        .collect()
}

/// A restart replays the whole log, days longer than memory keeps, and ends with what the store that
/// never restarted holds: today, and a shift left open since the old day with its figures.
#[test]
fn a_replay_of_an_old_log_holds_only_the_last_days() {
    pos_fakes::executor::run_ready(async {
        let store = FakeStore::default();
        let mut tx = store.begin().await.expect("begins");
        for (days, tables) in [(40, 410), (9, 420), (0, 430)] {
            let day = edge();
            if days == 9 {
                day.open_shift(actor(), vnd(0)).await.expect("opens");
            }
            for number in 0..3 {
                a_paid_table(&day, table(tables)).await;
                a_paid_table(&day, table(tables + number)).await;
            }
            store
                .append(&mut tx, &log_of(&day, days).await)
                .await
                .expect("appends");
        }
        tx.commit().await.expect("commits");

        let restarted = Edge::new(
            store,
            identity(),
            EdgeSession::bootstrap(),
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seeds");
        restarted.rebuild().await.expect("rebuilds");

        assert_eq!(restarted.takings_today().expect("reads").bill_count, 6);
        assert_eq!(restarted.settled_bills().expect("reads").len(), 6);
        let shift = restarted.current_shift().expect("the shift is still open");
        let x = restarted.shift_x(actor(), shift.shift_id).expect("reads");
        assert_eq!((x.figures.bills, x.figures.sales), (6, vnd(990_000)));
        assert_eq!(
            sizes(&restarted.lock_projection())[6],
            // Today's, the open shift's, and the last order of each table of the oldest day.
            6 + 6 + 3,
        );
    });
}
