// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The ceiling bounds the sum of a bill's discounts
//! ([ADR-0325](../../../../docs/adr/0325-the-discount-ceiling-bounds-the-sum-of-a-bills-discounts.md)):
//! a discount that would take the bill past it is refused whole, never clipped; a manager lets the
//! whole of it through; and the override records the part above the bill's headroom.

use std::num::NonZeroI64;

use pos_core::error::DomainError;
use pos_edge::app::DiscountAsked;
use pos_edge::{AppError, Edge};
use pos_fakes::FakeStore;
use pos_fakes::executor::run_ready;
use pos_proto::ids::BillId;
use pos_proto::money::{Money, Ratio};

use super::{
    a_bill, approval, edge_with, goodwill, overrides, server, session_with_a_server_ceiling, vnd,
};

/// Whether `outcome` is the refusal that asks for a manager.
fn wants_a_manager<T: std::fmt::Debug>(outcome: &Result<T, AppError>) -> bool {
    matches!(
        outcome,
        Err(AppError::Domain(DomainError::PermissionDenied {
            permission: "billing.discount.override_ceiling"
        }))
    )
}

/// The server discounts `amount` off `bill` alone, and answers with the bill's discount total.
async fn alone(edge: &Edge<FakeStore>, bill: BillId, amount: i64) -> Result<Money, AppError> {
    edge.discount_bill(server(), bill, vnd(amount), goodwill(), None)
        .await
        .map(|totals| totals.discount_total)
}

/// Under a 30,000 ceiling, 20,000 then 20,000 is one discount within it and one that is not,
/// although each alone is. The refused one changes nothing; 10,000 takes the bill exactly to the
/// ceiling; after that even 1 needs a manager.
#[test]
fn the_ceiling_bounds_the_sum_of_the_discounts_on_a_bill() {
    run_ready(async {
        let edge = edge_with(
            FakeStore::default(),
            session_with_a_server_ceiling(vnd(30_000)),
        );
        let bill = a_bill(&edge).await;

        assert_eq!(alone(&edge, bill, 20_000).await.ok(), Some(vnd(20_000)));
        let second = alone(&edge, bill, 20_000).await;
        assert!(wants_a_manager(&second), "{second:?}");
        assert_eq!(
            alone(&edge, bill, 10_000).await.ok(),
            Some(vnd(30_000)),
            "the refusal was not clipped to the 10,000 left and applied"
        );
        let past = alone(&edge, bill, 1).await;
        assert!(wants_a_manager(&past), "{past:?}");
    });
}

/// With a manager the whole discount goes on, and `exceeded_by` is the part above the headroom:
/// 15,000 with 10,000 left is 5,000 over. Once past, every further discount on the bill needs a
/// manager, and all of it is over.
#[test]
fn an_override_records_the_part_above_the_bills_headroom() {
    run_ready(async {
        let store = FakeStore::default();
        let edge = edge_with(store.clone(), session_with_a_server_ceiling(vnd(30_000)));
        let bill = a_bill(&edge).await;

        alone(&edge, bill, 20_000)
            .await
            .expect("within the ceiling");
        let totals = edge
            .discount_bill(server(), bill, vnd(15_000), goodwill(), Some(&approval()))
            .await
            .expect("a manager approves");
        assert_eq!(totals.discount_total, vnd(35_000), "applied whole");

        let refused = alone(&edge, bill, 2_000).await;
        assert!(wants_a_manager(&refused), "{refused:?}");
        edge.discount_bill(server(), bill, vnd(2_000), goodwill(), Some(&approval()))
            .await
            .expect("a manager approves");

        let recorded = overrides(&store).await;
        let exceeded: Vec<_> = recorded
            .iter()
            .map(|record| record["exceeded_by"]["amount_minor"].clone())
            .collect();
        assert_eq!(exceeded, [5_000, 2_000], "{recorded:?}");
    });
}

/// A rate is converted to an amount by the store's rounding before it is counted: with 20,000 on
/// the bill, 10% of the 130,000 left is 13,000 and passes the 30,000 ceiling, 5% is 6,500 and does
/// not.
#[test]
fn a_rate_is_counted_as_its_amount() {
    run_ready(async {
        let edge = edge_with(
            FakeStore::default(),
            session_with_a_server_ceiling(vnd(30_000)),
        );
        let bill = a_bill(&edge).await;
        let rate = |percent| {
            DiscountAsked::Rate(Ratio::new(percent, NonZeroI64::new(100).expect("not zero")))
        };

        alone(&edge, bill, 20_000)
            .await
            .expect("within the ceiling");
        let ten = edge
            .discount_bill_as(server(), bill, rate(10), goodwill(), None)
            .await;
        assert!(wants_a_manager(&ten), "{ten:?}");
        let five = edge
            .discount_bill_as(server(), bill, rate(5), goodwill(), None)
            .await
            .expect("6,500 fits the 10,000 left");
        assert_eq!(five.discount_total, vnd(26_500));
    });
}
