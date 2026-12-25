// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The discount ceiling, measured against the whole bill
//! ([ADR-0325](../../../../docs/adr/0325-the-discount-ceiling-bounds-the-sum-of-a-bills-discounts.md)).
//!
//! A person's ceiling (ADR-0303) bounds **the sum of the person-given discounts on one bill**, not
//! each discount on its own: under a 20,000 ceiling, five discounts of 20,000 on one bill are one
//! discount within it and four that need a manager. The caller passes **D**, what the bill's
//! person-given discounts already come to (kind `DISCOUNT`, no `campaign_id`, whoever gave them and
//! whether or not an approver let them past); comps, fee waives and campaign discounts are not in
//! it.
//!
//! Everything is in the store currency's minor unit and nothing here rounds: a rate is turned into
//! an amount by [`discount_from_rate`](crate::discount::discount_from_rate) before it reaches these
//! functions. `Money` is deliberately not `Ord`, so each comparison reads the sign of a
//! `checked_sub`, which also refuses two currencies.

use pos_proto::money::Money;

use crate::error::DomainError;

/// What the person may still take off this bill without a manager: `max(0, ceiling − discounted)`,
/// exact.
///
/// An absent ceiling is **zero** (ADR-0313 decision 1; see
/// [`BillCommand::Reduce::ceiling`](super::BillCommand::Reduce) for why that direction), so its
/// headroom is always zero. Once D meets or passes the ceiling, by an override or a lowered
/// ceiling, the headroom is zero and stays zero: it is never negative.
///
/// # Errors
///
/// [`DomainError::Money`] if the ceiling and `discounted` are in different currencies.
pub fn discount_headroom(ceiling: Option<Money>, discounted: Money) -> Result<Money, DomainError> {
    let zero = Money::zero(discounted.currency_code);
    let left = ceiling.unwrap_or(zero).checked_sub(discounted)?;
    Ok(if left.is_negative() { zero } else { left })
}

/// Whether a discount of `amount`, on a bill whose person-given discounts already come to
/// `discounted`, takes the bill past what this person may give without a manager: `D + a >
/// ceiling`.
///
/// Read as `amount` above [`discount_headroom`], which is the same comparison for every amount
/// above zero. A discount of nothing adds nothing to the bill's discounts, so it is never over, even
/// on a bill already past the ceiling: there is nothing to approve. Public so the edge asks the same
/// question before it checks an approval.
///
/// # Errors
///
/// [`DomainError::Money`] if the amounts and the ceiling are not all in one currency.
pub fn over_ceiling(
    amount: Money,
    discounted: Money,
    ceiling: Option<Money>,
) -> Result<bool, DomainError> {
    Ok(discount_headroom(ceiling, discounted)?
        .checked_sub(amount)?
        .is_negative())
}

/// How far this discount goes past the bill's headroom: `amount − headroom`, which is all of
/// `amount` when D already meets the ceiling (ADR-0325 decision 4). The `exceeded_by` an approved
/// override records.
///
/// Summed over a bill's overrides it gives how far the bill went past the ceiling, with nothing
/// counted twice. Zero or less when the discount is not over the ceiling, where no override is
/// recorded at all.
///
/// # Errors
///
/// [`DomainError::Money`] if the amounts and the ceiling are not all in one currency.
pub fn ceiling_excess(
    amount: Money,
    discounted: Money,
    ceiling: Option<Money>,
) -> Result<Money, DomainError> {
    Ok(amount.checked_sub(discount_headroom(ceiling, discounted)?)?)
}

#[cfg(test)]
mod tests {
    use super::{ceiling_excess, discount_headroom, over_ceiling};
    use crate::error::DomainError;
    use pos_proto::money::{CurrencyCode, Money};

    fn vnd(amount: i64) -> Money {
        Money::new(CurrencyCode::VND, amount)
    }

    /// The headroom is the ceiling less what the bill already carries, and never below zero.
    #[test]
    fn the_headroom_is_what_is_left_of_the_ceiling_and_never_negative() {
        assert_eq!(
            discount_headroom(Some(vnd(20_000)), vnd(0)),
            Ok(vnd(20_000))
        );
        assert_eq!(
            discount_headroom(Some(vnd(20_000)), vnd(15_000)),
            Ok(vnd(5_000))
        );
        assert_eq!(
            discount_headroom(Some(vnd(20_000)), vnd(20_000)),
            Ok(vnd(0))
        );
        // Past the ceiling, after an override: zero, not -10,000.
        assert_eq!(
            discount_headroom(Some(vnd(20_000)), vnd(30_000)),
            Ok(vnd(0))
        );
        // No ceiling is a ceiling of zero.
        assert_eq!(discount_headroom(None, vnd(0)), Ok(vnd(0)));
    }

    /// The case ADR-0325 closes: five discounts of 20,000 under a 20,000 ceiling. The first fits;
    /// every later one is over, although each alone is exactly the ceiling.
    #[test]
    fn the_ceiling_bounds_the_sum_not_each_discount() {
        let ceiling = Some(vnd(20_000));
        assert_eq!(over_ceiling(vnd(20_000), vnd(0), ceiling), Ok(false));
        for given in 1..5 {
            assert_eq!(
                over_ceiling(vnd(20_000), vnd(20_000 * given), ceiling),
                Ok(true),
                "discount number {} on the bill",
                given + 1
            );
        }
    }

    /// Inclusive at the ceiling, one minor unit past it is over, measured against D + a.
    #[test]
    fn the_bill_may_reach_the_ceiling_but_not_pass_it() {
        let ceiling = Some(vnd(20_000));
        assert_eq!(over_ceiling(vnd(5_000), vnd(15_000), ceiling), Ok(false));
        assert_eq!(over_ceiling(vnd(5_001), vnd(15_000), ceiling), Ok(true));
    }

    /// No ceiling is zero: any discount at all is over, and a discount of nothing is not.
    #[test]
    fn an_absent_ceiling_is_zero() {
        assert_eq!(over_ceiling(vnd(1), vnd(0), None), Ok(true));
        assert_eq!(over_ceiling(vnd(0), vnd(0), None), Ok(false));
        assert_eq!(
            over_ceiling(vnd(0), vnd(50_000), Some(vnd(20_000))),
            Ok(false)
        );
    }

    /// `exceeded_by` is the part above the headroom, so summing it over a bill never counts the
    /// same money twice.
    #[test]
    fn the_excess_is_the_part_above_the_headroom() {
        let ceiling = Some(vnd(20_000));
        // The bill's first discount: the same figure as the per-discount rule gave.
        assert_eq!(
            ceiling_excess(vnd(35_000), vnd(0), ceiling),
            Ok(vnd(15_000))
        );
        // 15,000 already on the bill: 5,000 of headroom, so 10,000 of this 15,000 is over.
        assert_eq!(
            ceiling_excess(vnd(15_000), vnd(15_000), ceiling),
            Ok(vnd(10_000))
        );
        // Already past the ceiling: all of it is over.
        assert_eq!(
            ceiling_excess(vnd(8_000), vnd(35_000), ceiling),
            Ok(vnd(8_000))
        );
        // No ceiling: all of it.
        assert_eq!(ceiling_excess(vnd(8_000), vnd(0), None), Ok(vnd(8_000)));
        // The overrides on a bill sum to how far it went past: 15,000 + 10,000 + 8,000 = 33,000,
        // which is 53,000 of discounts less the 20,000 ceiling.
    }

    /// Two currencies are a refusal, never a comparison.
    #[test]
    fn a_currency_mismatch_is_refused() {
        let usd = Money::new(CurrencyCode::USD, 100);
        assert!(matches!(
            over_ceiling(usd, vnd(0), Some(vnd(20_000))),
            Err(DomainError::Money(_))
        ));
        assert!(matches!(
            discount_headroom(Some(usd), vnd(0)),
            Err(DomainError::Money(_))
        ));
    }
}
