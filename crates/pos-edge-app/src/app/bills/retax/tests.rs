// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A rate that changes under an open bill (ADR-0355 decisions 5 and 6).

use std::sync::Arc;

use pos_fakes::FakeStore;
use pos_proto::SalesChannel;
use pos_proto::ids::{BillId, TableId, TaxClassId};
use pos_proto::locale::{TaxPoint, TaxRate, TaxRateTable};
use pos_proto::ulid::Ulid;

use crate::app::tests::{a_line, actor, cash, identity, vnd};
use crate::app::{AppError, Edge, EdgeSession, TillScope};
use crate::receipt::InMemoryReceipts;

const DISH: u128 = 0;
/// A class nothing on the bill is in.
const OTHER: u128 = 77;

/// A store taxing its dishes at `percent` and another class at `other`.
fn session(tax_point: TaxPoint, percent: u32, other: u32) -> EdgeSession {
    let class = |n| {
        if n == DISH {
            EdgeSession::standard_tax_class()
        } else {
            TaxClassId::new(Ulid::from_u128(n))
        }
    };
    let rates = TaxRateTable::new()
        .with(
            class(DISH),
            SalesChannel::DineIn,
            TaxRate::from_percent(percent),
        )
        .with(
            class(OTHER),
            SalesChannel::DineIn,
            TaxRate::from_percent(other),
        );
    EdgeSession {
        tax_point,
        ..EdgeSession::bootstrap().with_tax_rates(rates)
    }
}

fn edge_over(store: FakeStore, session: EdgeSession) -> Edge<FakeStore> {
    let receipts = Arc::new(InMemoryReceipts::new());
    Edge::new(store, identity(), session, receipts).expect("seeds")
}

/// A bill for one dish of 150,000.
async fn a_bill(edge: &Edge<FakeStore>) -> BillId {
    let table = TableId::new(Ulid::from_u128(40));
    edge.seat_table(actor(), table, None).await.expect("seats");
    edge.add_line(actor(), table, a_line()).await.expect("adds");
    edge.open_bill(actor(), table).await.expect("opens").bill_id
}

fn due(edge: &Edge<FakeStore>, bill: BillId) -> i64 {
    edge.bill_totals(bill)
        .expect("totals")
        .total_due
        .amount_minor
}

#[test]
fn under_settled_a_changed_rate_refuses_payment_until_the_bill_is_retaxed() {
    pos_fakes::executor::run_ready(async {
        let store = FakeStore::default();
        let edge = edge_over(store.clone(), session(TaxPoint::Settled, 10, 5));
        let bill = a_bill(&edge).await;
        edge.apply_session(session(TaxPoint::Settled, 8, 5));

        let whole = edge
            .settle_bill(actor(), bill, vec![cash(165_000)], None)
            .await;
        assert!(
            matches!(whole, Err(AppError::BillRatesChanged)),
            "{whole:?}"
        );
        let part = edge
            .take_payment_at(
                actor(),
                TillScope::default(),
                bill,
                cash(50_000),
                None,
                None,
            )
            .await;
        assert!(matches!(part, Err(AppError::BillRatesChanged)), "{part:?}");
        assert_eq!(due(&edge, bill), 165_000, "nothing changed by itself");

        let retaxed = edge.retax_bill(actor(), bill).await.expect("retaxes");
        assert_eq!(retaxed.total_due, vnd(162_000));
        let restarted = edge_over(store, session(TaxPoint::Settled, 8, 5));
        restarted.rebuild().await.expect("replays");
        assert_eq!(due(&restarted, bill), 162_000);
        restarted
            .settle_bill(actor(), bill, vec![cash(162_000)], None)
            .await
            .expect("settles at the new rate");
    });
}

#[test]
fn a_part_paid_bill_keeps_its_rates() {
    pos_fakes::executor::run_ready(async {
        let edge = edge_over(FakeStore::default(), session(TaxPoint::Settled, 10, 5));
        let bill = a_bill(&edge).await;
        edge.take_payment_at(
            actor(),
            TillScope::default(),
            bill,
            cash(100_000),
            None,
            None,
        )
        .await
        .expect("takes a part");
        edge.apply_session(session(TaxPoint::Settled, 8, 5));
        let kept = edge.retax_bill(actor(), bill).await.expect("answers");
        assert_eq!(kept.total_due, vnd(165_000));
        edge.settle_bill(actor(), bill, vec![cash(65_000)], None)
            .await
            .expect("settles what remained");
    });
}

#[test]
fn a_rate_that_does_not_reach_the_bill_refuses_nothing() {
    pos_fakes::executor::run_ready(async {
        for later in [
            // The store taxes a bill as it opens.
            (TaxPoint::BillOpened, session(TaxPoint::BillOpened, 8, 5)),
            // Only a class nothing on the bill is in has changed.
            (TaxPoint::Settled, session(TaxPoint::Settled, 10, 6)),
            // The dish has no rate any more, which is nothing to tax it by.
            (
                TaxPoint::Settled,
                EdgeSession::bootstrap().with_tax_rates(TaxRateTable::new()),
            ),
        ] {
            let edge = edge_over(FakeStore::default(), session(later.0, 10, 5));
            let bill = a_bill(&edge).await;
            edge.apply_session(later.1);
            edge.settle_bill(actor(), bill, vec![cash(165_000)], None)
                .await
                .expect("settles at the rate it opened with");
        }
    });
}
