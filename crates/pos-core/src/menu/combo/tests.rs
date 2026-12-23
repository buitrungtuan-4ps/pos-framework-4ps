// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

use pos_proto::locale::ComboTaxMode;
use pos_proto::money::{CurrencyCode, Money};
use pos_proto::{TaxClassId, Ulid};
use proptest::prelude::*;

use super::{
    ComboComponent, ComboError, ComboTaxPart, MAX_COMBO_COMPONENTS, allocate_by_weight,
    combo_shares, combo_tax_parts, component_void, split_by_shares,
};

fn vnd(minor: i64) -> Money {
    Money::new(CurrencyCode::VND, minor)
}

fn class(n: u128) -> TaxClassId {
    TaxClassId::new(Ulid::from_u128(n))
}

fn component(tax_class: u128, weight: i64, extras: i64) -> ComboComponent {
    ComboComponent {
        tax_class_id: class(tax_class),
        weight,
        extras,
    }
}

/// The owner's example (ADR-0295 context): Pizza 100,000 + Coca 50,000 sold as a combo at 75,000.
#[test]
fn the_owners_combo_splits_fifty_and_twenty_five() {
    let components = [component(1, 100_000, 0), component(2, 50_000, 0)];
    let shares = combo_shares(vnd(75_000), &components).unwrap();
    assert_eq!(shares, vec![vnd(50_000), vnd(25_000)]);
    assert_eq!(
        combo_tax_parts(
            ComboTaxMode::AllocateByStandalonePrice,
            class(9),
            vnd(75_000),
            &components,
            &shares
        ),
        vec![
            ComboTaxPart {
                tax_class_id: class(1),
                line_total: vnd(50_000)
            },
            ComboTaxPart {
                tax_class_id: class(2),
                line_total: vnd(25_000)
            },
        ]
    );
}

/// ADR-0295 decision 1's remainder example: 100,001 over 100,000 and 50,000.
#[test]
fn the_remainder_goes_to_the_dearest_component() {
    let components = [component(1, 50_000, 0), component(2, 100_000, 0)];
    let shares = combo_shares(vnd(100_001), &components).unwrap();
    assert_eq!(shares, vec![vnd(33_333), vnd(66_668)]);
}

#[test]
fn equal_weights_give_the_remainder_to_the_first() {
    assert_eq!(allocate_by_weight(10, &[1, 1, 1]).unwrap(), vec![4, 3, 3]);
}

#[test]
fn extras_come_off_the_top_and_return_to_their_component() {
    // Pizza with a 20,000 cheese extra: 95,000 - 20,000 = 75,000 split, then the extra added back.
    let components = [component(1, 100_000, 20_000), component(2, 50_000, 0)];
    let shares = combo_shares(vnd(95_000), &components).unwrap();
    assert_eq!(shares, vec![vnd(70_000), vnd(25_000)]);
}

#[test]
fn combo_item_rate_taxes_the_whole_line_at_the_combos_class() {
    let components = [component(1, 100_000, 0), component(2, 50_000, 0)];
    let shares = combo_shares(vnd(75_000), &components).unwrap();
    assert_eq!(
        combo_tax_parts(
            ComboTaxMode::ComboItemRate,
            class(9),
            vnd(75_000),
            &components,
            &shares
        ),
        vec![ComboTaxPart {
            tax_class_id: class(9),
            line_total: vnd(75_000)
        }]
    );
}

#[test]
fn unspecified_reads_as_allocation_and_no_component_is_taxed_at_the_combos_class() {
    let components = [component(1, 100_000, 0)];
    let shares = combo_shares(vnd(80_000), &components).unwrap();
    assert_eq!(
        combo_tax_parts(
            ComboTaxMode::Unspecified,
            class(9),
            vnd(80_000),
            &components,
            &shares
        ),
        vec![ComboTaxPart {
            tax_class_id: class(1),
            line_total: vnd(80_000)
        }]
    );
    assert_eq!(
        combo_tax_parts(
            ComboTaxMode::AllocateByStandalonePrice,
            class(9),
            vnd(80_000),
            &[],
            &[]
        ),
        vec![ComboTaxPart {
            tax_class_id: class(9),
            line_total: vnd(80_000)
        }]
    );
}

#[test]
fn a_component_without_a_weight_or_extras_above_the_total_is_refused() {
    assert_eq!(
        combo_shares(vnd(75_000), &[component(1, 0, 0)]),
        Err(ComboError::NonPositiveWeight)
    );
    assert_eq!(
        combo_shares(vnd(75_000), &[component(1, 100, 80_000)]),
        Err(ComboError::ExtrasOutOfRange)
    );
    assert_eq!(
        combo_shares(
            vnd(75_000),
            &vec![component(1, 1, 0); MAX_COMBO_COMPONENTS + 1]
        ),
        Err(ComboError::TooManyComponents)
    );
}

#[test]
fn a_discount_splits_by_the_shares_and_a_comp_zeroes_them() {
    let shares = [vnd(50_000), vnd(25_000)];
    assert_eq!(
        split_by_shares(vnd(7_501), &shares).unwrap(),
        vec![vnd(5_001), vnd(2_500)]
    );
    let comp = split_by_shares(vnd(75_000), &shares).unwrap();
    assert_eq!(comp, shares.to_vec());
    assert_eq!(
        split_by_shares(vnd(75_001), &shares),
        Err(ComboError::DiscountOutOfRange)
    );
    assert_eq!(
        split_by_shares(vnd(-1), &shares),
        Err(ComboError::DiscountOutOfRange)
    );
}

#[test]
fn a_discount_remainder_never_takes_a_share_below_zero() {
    // 2 over three shares of 1: the rule gives both units to the first, which has room for one.
    let shares = [vnd(1), vnd(1), vnd(1)];
    assert_eq!(
        split_by_shares(vnd(2), &shares).unwrap(),
        vec![vnd(1), vnd(1), vnd(0)]
    );
}

#[test]
fn voiding_a_component_takes_off_its_current_share() {
    let void = component_void(&[vnd(50_000), vnd(25_000)], 1).unwrap();
    assert_eq!(void.amount_delta, vnd(-25_000));
    assert!(!void.voids_line);
    let last = component_void(&[vnd(50_000)], 0).unwrap();
    assert!(last.voids_line);
    assert_eq!(
        component_void(&[vnd(1)], 3),
        Err(ComboError::UnknownComponent)
    );
}

fn components_strategy() -> impl Strategy<Value = Vec<(i64, i64)>> {
    prop::collection::vec((1_i64..=500_000, 0_i64..=30_000), 1..=6)
}

proptest! {
    /// The shares sum exactly to the line total, are deterministic, and the remainder handed to
    /// the dearest component is below the number of components.
    #[test]
    fn shares_sum_exactly_and_the_remainder_is_small(
        pieces in components_strategy(), headroom in 0_i64..=1_000_000,
    ) {
        let components: Vec<_> = pieces.iter().map(|(w, e)| component(1, *w, *e)).collect();
        let extras: i64 = pieces.iter().map(|(_, e)| *e).sum();
        let total = vnd(extras + headroom);
        let shares = combo_shares(total, &components).unwrap();
        prop_assert_eq!(shares.iter().map(|s| s.amount_minor).sum::<i64>(), total.amount_minor);
        prop_assert_eq!(&combo_shares(total, &components).unwrap(), &shares);
        let weights: Vec<i64> = pieces.iter().map(|(w, _)| *w).collect();
        let parts = allocate_by_weight(headroom, &weights).unwrap();
        let floor_sum: i64 = weights
            .iter()
            .map(|w| i64::try_from(i128::from(headroom) * i128::from(*w) / weights.iter().map(|x| i128::from(*x)).sum::<i128>()).unwrap())
            .sum();
        let remainder = headroom - floor_sum;
        prop_assert!(remainder >= 0);
        prop_assert!(usize::try_from(remainder).unwrap() < weights.len());
        prop_assert_eq!(parts.iter().sum::<i64>(), headroom);
    }

    /// A discount's parts sum to it, and no net share goes below zero.
    #[test]
    fn a_discount_split_sums_and_keeps_shares_whole(
        raw in prop::collection::vec(0_i64..=200_000, 1..=6), fraction in 0_i64..=1_000,
    ) {
        let shares: Vec<Money> = raw.iter().map(|m| vnd(*m)).collect();
        let total: i64 = raw.iter().sum();
        let discount = vnd(total * fraction / 1_000);
        match split_by_shares(discount, &shares) {
            Ok(parts) => {
                prop_assert_eq!(parts.iter().map(|p| p.amount_minor).sum::<i64>(), discount.amount_minor);
                for (part, share) in parts.iter().zip(&shares) {
                    prop_assert!(part.amount_minor >= 0 && part.amount_minor <= share.amount_minor);
                }
            }
            Err(error) => prop_assert!(total == 0 && discount.amount_minor == 0, "{error}"),
        }
    }
}
