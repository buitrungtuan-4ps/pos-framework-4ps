// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A bill is computed under the terms it opened with
//! ([ADR-0355](../../../docs/adr/0355-a-bill-keeps-the-terms-it-opened-with.md)): the rates, the price
//! posture and the rounding published during the meal reach the next bill, not this one.

use std::sync::Arc;

use pos_core::billing::Payment;
use pos_core::decision::Actor;
use pos_edge::{AppError, Edge, EdgeSession, InMemoryReceipts, LineDraft, StoreIdentity};
use pos_fakes::FakeStore;
use pos_fakes::executor::run_ready;
use pos_proto::ids::{BillId, DeviceId, EmployeeId, MenuItemId, OrderLineId, StoreId, TableId};
use pos_proto::locale::{TaxPoint, TaxRate, TaxRateTable, TaxRounding, TaxRoundingScope};
use pos_proto::money::{CurrencyCode, Money, Ratio};
use pos_proto::quantity::Quantity;
use pos_proto::text::DisplayName;
use pos_proto::ulid::Ulid;
use pos_proto::{PaymentMethod, SalesChannel};

fn server() -> Actor {
    Actor {
        employee_id: EmployeeId::new(Ulid::from_u128(10)),
        device_id: DeviceId::new(Ulid::from_u128(20)),
    }
}

fn vnd(minor: i64) -> Money {
    Money::new(CurrencyCode::VND, minor)
}

fn table(n: u128) -> TableId {
    TableId::new(Ulid::from_u128(40 + n))
}

fn rates(percent: u32) -> TaxRateTable {
    TaxRateTable::new().with(
        EdgeSession::standard_tax_class(),
        SalesChannel::DineIn,
        TaxRate::from_percent(percent),
    )
}

/// 10 % on top of the price, each tax rounded half up, at a store that taxes a bill as it opens.
fn before() -> EdgeSession {
    EdgeSession {
        tax_point: TaxPoint::BillOpened,
        ..EdgeSession::bootstrap().with_tax_rates(rates(10))
    }
}

/// Every term of a bill changed at once.
fn after() -> EdgeSession {
    EdgeSession {
        prices_include_tax: true,
        cash_rounding_increment: Some(1_000),
        tax_rounding: TaxRounding::Down,
        tax_rounding_scope: TaxRoundingScope::PerRate,
        ..EdgeSession::bootstrap().with_tax_rates(rates(8))
    }
}

fn edge_over(store: FakeStore, session: EdgeSession) -> Edge<FakeStore> {
    let identity = StoreIdentity::for_store(StoreId::new(Ulid::from_u128(1)));
    let receipts = Arc::new(InMemoryReceipts::new());
    Edge::new(store, identity, session, receipts).expect("seeds")
}

/// Seats `table` and sells `count` dishes of 50,005 on it.
async fn sold(edge: &Edge<FakeStore>, table: TableId, count: usize) -> Vec<OrderLineId> {
    edge.seat_table(server(), table, None).await.expect("seats");
    let mut lines = Vec::new();
    for _ in 0..count {
        let line = LineDraft {
            menu_item_id: MenuItemId::new(Ulid::from_u128(500)),
            display_name: DisplayName::new("Fake dish"),
            quantity: Quantity::ONE,
            unit_price: vnd(50_005),
            line_total: vnd(50_005),
            tax_class_id: EdgeSession::standard_tax_class(),
            tax_rate: Ratio::basis_points(1_000).expect("a valid rate"),
            seat: None,
            course_id: None,
            modifier_menu_item_ids: Vec::new(),
            note_present: false,
        };
        let added = edge.add_line(server(), table, line).await.expect("adds");
        lines.push(added.order_line_id);
    }
    lines
}

async fn opened(edge: &Edge<FakeStore>, table: TableId) -> BillId {
    let bill = edge.open_bill(server(), table).await.expect("opens");
    bill.bill_id
}

fn owes(edge: &Edge<FakeStore>, bill: BillId) -> (i64, i64) {
    let totals = edge.bill_totals(bill).expect("totals");
    (totals.tax_total.amount_minor, totals.total_due.amount_minor)
}

fn cash(minor: i64) -> Payment {
    Payment {
        method: PaymentMethod::Cash,
        tendered: vnd(minor),
        applied_to_bill: vnd(minor),
        tip: vnd(0),
    }
}

#[test]
fn a_publish_during_the_meal_does_not_change_an_open_bill() {
    run_ready(async {
        let store = FakeStore::default();
        let edge = edge_over(store.clone(), before());
        sold(&edge, table(1), 1).await;
        sold(&edge, table(2), 1).await;
        let bill = opened(&edge, table(1)).await;
        // 5,000.5 of tax, half up, on top.
        assert_eq!(owes(&edge, bill), (5_001, 55_006));

        edge.apply_session(after());
        assert_eq!(owes(&edge, bill), (5_001, 55_006));
        let order = edge.order_for_table(table(1)).expect("an order");
        let listed = edge.order_totals(order).expect("the order's total");
        assert_eq!(listed.total_due, vnd(55_006), "what its lists show");
        // The table with no bill follows the store: tax inside the price, the total to the thousand.
        let quoted = edge.check_totals(table(2)).expect("a quote");
        assert_eq!(quoted.tax_total, vnd(3_704));
        assert_eq!(quoted.total_due, vnd(50_000));

        let restarted = edge_over(store, after());
        restarted.rebuild().await.expect("replays");
        assert_eq!(owes(&restarted, bill), (5_001, 55_006));
        let settled = restarted
            .settle_bill(server(), bill, vec![cash(55_006)], None)
            .await
            .expect("settles at what it opened at");
        assert_eq!(settled.total_due, Some(vnd(55_006)));
    });
}

#[test]
fn a_part_of_a_split_keeps_its_sources_terms() {
    run_ready(async {
        let store = FakeStore::default();
        let edge = edge_over(store.clone(), before());
        let lines = sold(&edge, table(1), 2).await;
        let whole = opened(&edge, table(1)).await;
        edge.apply_session(after());
        let parts = lines.iter().map(|line| vec![*line]).collect();
        let parts = edge
            .split_bill(server(), whole, parts)
            .await
            .expect("splits");
        let restarted = edge_over(store, after());
        restarted.rebuild().await.expect("replays");
        for edge in [&edge, &restarted] {
            for part in &parts {
                assert_eq!(owes(edge, *part), (5_001, 55_006));
            }
        }
        let [kept, absorbed] = parts.as_slice() else {
            panic!("two parts");
        };
        restarted
            .merge_bills(server(), *kept, vec![*absorbed])
            .await
            .expect("the same terms");
        assert_eq!(owes(&restarted, *kept), (10_001, 110_011));
    });
}

/// A check printed before the bill opened is stale once the bill opens at another figure (decision 4).
#[test]
fn a_check_that_no_longer_shows_what_is_owed_is_stale() {
    run_ready(async {
        let edge = edge_over(FakeStore::default(), before());
        sold(&edge, table(1), 1).await;
        let order = edge.order_for_table(table(1)).expect("an order");
        let checks = edge.pre_bills_for_order(order).expect("a check");
        edge.record_checks(server(), order, &checks)
            .await
            .expect("prints");
        let stale =
            |edge: &Edge<FakeStore>| edge.check_printed(order, None).expect("printed").stale;
        assert!(!stale(&edge));
        edge.apply_session(after());
        assert!(stale(&edge), "the quote changed under it");
        edge.apply_session(before());
        opened(&edge, table(1)).await;
        edge.apply_session(after());
        assert!(!stale(&edge), "the bill still owes what it showed");
    });
}

#[test]
fn a_bill_is_not_paid_at_a_rate_published_after_it_opened() {
    run_ready(async {
        let edge = edge_over(FakeStore::default(), before());
        sold(&edge, table(1), 1).await;
        let bill = opened(&edge, table(1)).await;
        edge.apply_session(after());
        let refused = edge
            .settle_bill(server(), bill, vec![cash(50_000)], None)
            .await;
        assert!(matches!(refused, Err(AppError::Domain(_))), "{refused:?}");
    });
}
