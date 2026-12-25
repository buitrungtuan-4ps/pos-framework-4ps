// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A discount entered as a rate
//! ([ADR-0314](../../../../docs/adr/0314-a-discount-may-be-entered-as-a-rate-and-is-applied-as-an-amount.md)):
//! turned into an amount once, of what is left to reduce, by the store's rounding; checked against
//! the same ceiling as an amount; and recorded with the rate beside the amount.

use std::num::{NonZeroI64, NonZeroU32};

use pos_core::error::DomainError;
use pos_edge::app::DiscountAsked;
use pos_edge::{AppError, EdgeSession};
use pos_fakes::FakeStore;
use pos_fakes::executor::run_ready;
use pos_ports::event_store::{EventQuery, EventStore};
use pos_proto::billing::{DiscountEntry, DiscountRounding, PublishedBilling};
use pos_proto::ids::StoreId;
use pos_proto::money::Ratio;
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::Open;

use super::{a_bill, approval, edge_with, goodwill, server, session_with_a_server_ceiling, vnd};

fn rate(numerator: i64, denominator: i64) -> DiscountAsked {
    DiscountAsked::Rate(Ratio::new(
        numerator,
        NonZeroI64::new(denominator).expect("not zero"),
    ))
}

/// The server's store, with a 30,000 ceiling and the `billing` node `with` says.
fn store_where(with: impl FnOnce(&mut PublishedBilling)) -> EdgeSession {
    let mut session = session_with_a_server_ceiling(vnd(30_000));
    with(&mut session.billing);
    session
}

/// Every `billing.discount.applied` the store holds, as JSON.
async fn discounts(store: &FakeStore) -> Vec<serde_json::Value> {
    let query = EventQuery::first(
        StoreId::new(Ulid::from_u128(1)),
        NonZeroU32::new(100).expect("a positive limit"),
    );
    store
        .read(&query)
        .await
        .expect("read the log")
        .into_iter()
        .filter(|envelope| envelope.event_type.as_str() == "billing.discount.applied")
        .filter_map(|envelope| serde_json::to_value(&envelope.data).ok())
        .collect()
}

/// 10% of a 150,000 bill is 15,000, within the 30,000 ceiling, so the server gives it alone; the
/// event records the amount and the rate it was entered as. A second 10% is of what is left.
#[test]
fn a_rate_is_of_what_is_left_and_recorded_beside_its_amount() {
    run_ready(async {
        let store = FakeStore::default();
        let edge = edge_with(store.clone(), store_where(|_| {}));
        let bill = a_bill(&edge).await;

        let totals = edge
            .discount_bill_as(server(), bill, rate(10, 100), goodwill(), None)
            .await
            .expect("15,000 is within the ceiling");
        assert_eq!(totals.discount_total, vnd(15_000));
        assert_eq!(
            totals.tax_total,
            vnd(13_500),
            "the tax follows the reduced base"
        );

        let totals = edge
            .discount_bill_as(server(), bill, rate(10, 100), goodwill(), None)
            .await
            .expect("13,500 is within the ceiling");
        assert_eq!(
            totals.discount_total,
            vnd(28_500),
            "10% of the 135,000 left"
        );

        let recorded = discounts(&store).await;
        assert_eq!(recorded.len(), 2);
        assert_eq!(recorded[0]["amount"]["amount_minor"], 15_000);
        assert_eq!(
            recorded[0]["rate"],
            serde_json::json!({ "numerator": 10, "denominator": 100 })
        );
        assert_eq!(recorded[1]["amount"]["amount_minor"], 13_500);
        // An amount entered as one carries no rate.
        edge.discount_bill(server(), bill, vnd(1_000), goodwill(), None)
            .await
            .expect("within the ceiling");
        let recorded = discounts(&store).await;
        assert!(recorded[2].get("rate").is_none(), "{}", recorded[2]);
    });
}

/// The store's mode rounds the figure: 1/3 of 150,000 is 50,000 exactly, so 1/7 (21,428.57…) shows
/// it — half-up and up give 21,429, down 21,428.
#[test]
fn the_stores_mode_rounds_the_rate() {
    for (mode, expected) in [
        (None, 21_429),
        (Some(DiscountRounding::Down), 21_428),
        (Some(DiscountRounding::Up), 21_429),
        (Some(DiscountRounding::HalfEven), 21_429),
    ] {
        run_ready(async {
            let edge = edge_with(
                FakeStore::default(),
                store_where(|billing| {
                    if let Some(mode) = mode {
                        billing.discount_rate_rounding = Open::from_known(mode);
                    }
                }),
            );
            let bill = a_bill(&edge).await;
            let totals = edge
                .discount_bill_as(server(), bill, rate(1, 7), goodwill(), None)
                .await
                .expect("within the ceiling");
            assert_eq!(totals.discount_total, vnd(expected), "{mode:?}");
        });
    }
}

/// A rate is held to the same ceiling as an amount once it is converted: 50% is 75,000, over the
/// server's 30,000, so it needs the manager, and with one it goes through.
#[test]
fn a_rate_over_the_ceiling_needs_a_manager() {
    run_ready(async {
        let edge = edge_with(FakeStore::default(), store_where(|_| {}));
        let bill = a_bill(&edge).await;
        let refused = edge
            .discount_bill_as(server(), bill, rate(1, 2), goodwill(), None)
            .await;
        assert!(
            matches!(
                refused,
                Err(AppError::Domain(DomainError::PermissionDenied {
                    permission: "billing.discount.override_ceiling"
                }))
            ),
            "{refused:?}"
        );
        let totals = edge
            .discount_bill_as(server(), bill, rate(1, 2), goodwill(), Some(&approval()))
            .await
            .expect("the manager approves");
        assert_eq!(totals.discount_total, vnd(75_000));
    });
}

/// A rate that rounds to nothing is refused, and so is a form the store does not take.
#[test]
fn a_rate_that_comes_to_nothing_or_a_form_the_store_does_not_take_is_refused() {
    run_ready(async {
        let edge = edge_with(
            FakeStore::default(),
            store_where(|billing| {
                billing.discount_rate_rounding = Open::from_known(DiscountRounding::Down);
            }),
        );
        let bill = a_bill(&edge).await;
        let nothing = edge
            .discount_bill_as(server(), bill, rate(1, 1_000_000), goodwill(), None)
            .await;
        assert!(
            matches!(
                nothing,
                Err(AppError::Domain(DomainError::DiscountRoundsToNothing))
            ),
            "{nothing:?}"
        );
    });
    for (entry, asked) in [
        (DiscountEntry::Amount, rate(10, 100)),
        (DiscountEntry::Rate, DiscountAsked::Amount(vnd(1_000))),
    ] {
        run_ready(async {
            let edge = edge_with(
                FakeStore::default(),
                store_where(|billing| billing.discount_entry = Open::from_known(entry)),
            );
            let bill = a_bill(&edge).await;
            let refused = edge
                .discount_bill_as(server(), bill, asked, goodwill(), None)
                .await;
            assert!(
                matches!(refused, Err(AppError::DiscountEntryOff)),
                "{entry:?}: {refused:?}"
            );
        });
    }
}
