// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A discount entered as a rate, turned into the amount it takes off
//! ([ADR-0314](../../../docs/adr/0314-a-discount-may-be-entered-as-a-rate-and-is-applied-as-an-amount.md)).
//!
//! A person may type "10%"; the bill only ever takes off an amount. The conversion happens once,
//! here, when the discount is applied: the rate times what is left to reduce on the bill, rounded to
//! the currency's minor unit by the store's mode. From then on the result is an ordinary amount,
//! checked against the person's ceiling, approved, recorded and allocated as any other, and it does
//! not move if the bill changes afterwards.
//!
//! No floating point anywhere: the rate is an exact [`Ratio`] and the product goes through
//! [`Money::mul_ratio`], which works in 128-bit integers and rounds once.

use pos_proto::money::{Money, Ratio, Rounding};

use crate::error::DomainError;

/// The amount a discount of `rate` takes off a bill that has `remaining` left to reduce: its
/// pre-tax base less every discount and comp already on it (ADR-0314 decision 2).
///
/// `rate` is above 0% and at most 100%, so the result is never more than `remaining`, and 100% is
/// exactly `remaining`. `mode` is the store's `billing.discount_rate_rounding`; whatever it is, the
/// result is within one minor unit of the exact figure.
///
/// # Errors
///
/// [`DomainError::DiscountRateOutOfRange`] for a rate that is not above zero and at most one;
/// [`DomainError::DiscountRoundsToNothing`] when the rounded result is zero or less (a bill with
/// nothing left to reduce, or a rate too small for the currency); [`DomainError::Money`] if the
/// product leaves `i64`, which a rate of at most one cannot do for an amount that fits.
pub fn discount_from_rate(
    remaining: Money,
    rate: Ratio,
    mode: Rounding,
) -> Result<Money, DomainError> {
    let (numerator, denominator) = (rate.numerator(), rate.denominator().get());
    if numerator <= 0 || denominator <= 0 || numerator > denominator {
        return Err(DomainError::DiscountRateOutOfRange);
    }
    let amount = remaining.mul_ratio(rate, mode)?;
    if amount.amount_minor <= 0 {
        return Err(DomainError::DiscountRoundsToNothing);
    }
    Ok(amount)
}

#[cfg(test)]
mod tests {
    use core::num::NonZeroI64;

    use pos_proto::money::{CurrencyCode, Money, Ratio, Rounding};
    use proptest::prelude::*;

    use super::discount_from_rate;
    use crate::error::DomainError;

    const MODES: [Rounding; 5] = [
        Rounding::HalfUp,
        Rounding::TowardZero,
        Rounding::Ceil,
        Rounding::HalfEven,
        Rounding::Floor,
    ];

    fn vnd(minor: i64) -> Money {
        Money::new(CurrencyCode::parse("VND").expect("a code"), minor)
    }

    fn rate(numerator: i64, denominator: i64) -> Ratio {
        Ratio::new(numerator, NonZeroI64::new(denominator).expect("not zero"))
    }

    fn off(
        remaining: i64,
        numerator: i64,
        denominator: i64,
        mode: Rounding,
    ) -> Result<i64, DomainError> {
        discount_from_rate(vnd(remaining), rate(numerator, denominator), mode)
            .map(|amount| amount.amount_minor)
    }

    #[test]
    fn ten_percent_of_a_bill_is_a_tenth_of_it() {
        assert_eq!(off(245_000, 10, 100, Rounding::HalfUp), Ok(24_500));
        assert_eq!(
            off(245_000, 1, 1, Rounding::HalfUp),
            Ok(245_000),
            "100% is all that is left"
        );
    }

    /// 12.5% of 1,999 is 249.875: each mode rounds it its own way, and none moves it a whole unit.
    #[test]
    fn each_mode_rounds_the_fraction_its_own_way() {
        let eighth = |mode| off(1_999, 1_250, 10_000, mode);
        assert_eq!(eighth(Rounding::HalfUp), Ok(250));
        assert_eq!(eighth(Rounding::TowardZero), Ok(249));
        assert_eq!(eighth(Rounding::Ceil), Ok(250));
        assert_eq!(eighth(Rounding::HalfEven), Ok(250));
        // A tie: 5% of 10 is 0.5. Half up gives one; half even and down give nothing, refused.
        assert_eq!(off(10, 5, 100, Rounding::HalfUp), Ok(1));
        assert_eq!(
            off(10, 5, 100, Rounding::HalfEven),
            Err(DomainError::DiscountRoundsToNothing)
        );
        assert_eq!(
            off(10, 5, 100, Rounding::TowardZero),
            Err(DomainError::DiscountRoundsToNothing)
        );
        assert_eq!(
            off(30, 5, 100, Rounding::HalfEven),
            Ok(2),
            "1.5 to the even 2"
        );
    }

    #[test]
    fn a_rate_outside_zero_to_one_hundred_percent_is_refused() {
        for (numerator, denominator) in [(0, 100), (-5, 100), (101, 100), (5, -100), (-5, -100)] {
            assert_eq!(
                off(10_000, numerator, denominator, Rounding::HalfUp),
                Err(DomainError::DiscountRateOutOfRange),
                "{numerator}/{denominator}"
            );
        }
    }

    #[test]
    fn a_bill_with_nothing_left_to_reduce_takes_no_rate() {
        assert_eq!(
            off(0, 10, 100, Rounding::Ceil),
            Err(DomainError::DiscountRoundsToNothing)
        );
        assert_eq!(
            off(-100, 10, 100, Rounding::Ceil),
            Err(DomainError::DiscountRoundsToNothing)
        );
    }

    #[test]
    fn the_result_keeps_the_bills_currency() {
        let inr = CurrencyCode::parse("INR").expect("a code");
        let amount = discount_from_rate(Money::new(inr, 104_950), rate(10, 100), Rounding::HalfUp)
            .expect("a tenth");
        assert_eq!(amount, Money::new(inr, 10_495));
    }

    /// A rate as `(numerator, denominator)`, above zero and at most one.
    fn a_rate() -> impl Strategy<Value = (i64, i64)> {
        (1_i64..=1_000_000).prop_flat_map(|denominator| (1..=denominator, Just(denominator)))
    }

    proptest! {
        /// Whatever the mode, the result is above zero, never more than what is left, and within
        /// one minor unit of the exact product.
        #[test]
        fn the_amount_is_within_one_unit_of_the_exact_figure_and_never_above_what_is_left(
            remaining in 1_i64..=1_000_000_000_000,
            (numerator, denominator) in a_rate(),
            mode in proptest::sample::select(MODES.to_vec()),
        ) {
            let exact = i128::from(remaining) * i128::from(numerator);
            let denominator_wide = i128::from(denominator);
            match off(remaining, numerator, denominator, mode) {
                Ok(amount) => {
                    prop_assert!(amount > 0);
                    prop_assert!(amount <= remaining);
                    let scaled = i128::from(amount) * denominator_wide;
                    prop_assert!((scaled - exact).abs() < denominator_wide);
                }
                Err(error) => {
                    prop_assert_eq!(error, DomainError::DiscountRoundsToNothing);
                    prop_assert!(exact < denominator_wide, "only a product under one unit rounds to nothing");
                }
            }
        }

        /// Down never gives more than the exact figure, up never less, and the two halves sit
        /// between them.
        #[test]
        fn down_is_at_most_half_up_and_half_even_which_are_at_most_up(
            remaining in 1_i64..=1_000_000_000_000,
            (numerator, denominator) in a_rate(),
        ) {
            let get = |mode| off(remaining, numerator, denominator, mode).unwrap_or(0);
            let (down, half_up, half_even, up) = (
                get(Rounding::TowardZero),
                get(Rounding::HalfUp),
                get(Rounding::HalfEven),
                get(Rounding::Ceil),
            );
            prop_assert!(down <= half_up && half_up <= up);
            prop_assert!(down <= half_even && half_even <= up);
            let exact = i128::from(remaining) * i128::from(numerator);
            prop_assert!(i128::from(down) * i128::from(denominator) <= exact);
            prop_assert!(i128::from(up) * i128::from(denominator) >= exact);
        }

        /// A larger rate never takes off less, and 100% takes off exactly what is left.
        #[test]
        fn a_larger_rate_never_takes_off_less(
            remaining in 1_i64..=1_000_000_000_000,
            denominator in 1_i64..=1_000_000,
            first in 1_i64..=1_000_000,
            second in 1_i64..=1_000_000,
            mode in proptest::sample::select(MODES.to_vec()),
        ) {
            let (low, high) = (first.min(second).min(denominator), first.max(second).min(denominator));
            let get = |numerator| off(remaining, numerator, denominator, mode).unwrap_or(0);
            prop_assert!(get(low) <= get(high));
            prop_assert_eq!(off(remaining, denominator, denominator, mode), Ok(remaining));
        }
    }
}
