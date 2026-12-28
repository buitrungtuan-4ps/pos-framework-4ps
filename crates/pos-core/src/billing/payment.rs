// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! One payment against a bill, and what makes it a real one
//! ([ADR-0028](../../../../docs/adr/0028-settlement-and-payment-invariant.md)).

use pos_proto::PaymentMethod;
use pos_proto::money::Money;

use crate::error::DomainError;

/// One payment against a bill.
///
/// `tendered` is what the guest handed over; `applied_to_bill` is what was put against the total,
/// and `tip` is what they left. Change and over-tender live in the gap between them — the
/// distinction ADR-0028 requires, because one field cannot be all three.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Payment {
    /// How it was paid.
    pub method: PaymentMethod,
    /// What the guest handed over.
    pub tendered: Money,
    /// What was applied to the bill.
    pub applied_to_bill: Money,
    /// The tip taken **on this tender**, held apart from the sale and never part of `total_due`
    /// ([ADR-0028](../../../../docs/adr/0028-settlement-and-payment-invariant.md)).
    ///
    /// On the payment, not beside it (roadmap **B1.3**). Tips used to travel as a parallel
    /// `Vec<Money>` alongside the payments, with no correspondence between the two: the settlement
    /// arithmetic came out right in total, but nothing knew *which* tender a tip was taken on. Two
    /// consequences followed. `billing.payment.captured.tip_amount` had no value to record and was
    /// written as zero on every payment ever captured, so tip-out could not be reconstructed from
    /// the log. And each payment's `change_given` was computed as `tendered − applied_to_bill`,
    /// which over-reports the change by exactly the tip whenever a tip was taken on that tender —
    /// the drawer would be told to hand back money the guest had just left behind.
    pub tip: Money,
}

impl Payment {
    /// Refuses a payment nobody could make: a negative amount, or less handed over than was applied
    /// and tipped. Zero is allowed, for a bill that owes nothing.
    ///
    /// # Errors
    ///
    /// [`DomainError::NegativeChange`], or [`DomainError::Money`] on a currency mismatch or overflow.
    pub fn refuse_unreal(&self) -> Result<(), DomainError> {
        if self.tendered.is_negative()
            || self.applied_to_bill.is_negative()
            || self.tip.is_negative()
            || self.change()?.is_negative()
        {
            return Err(DomainError::NegativeChange);
        }
        Ok(())
    }

    /// The change owed back on this tender: `tendered − applied_to_bill − tip`.
    ///
    /// Here rather than at each caller so the rule is stated once. A guest who hands over 200,000
    /// on a 165,000 bill and leaves 20,000 gets **15,000** back, not 35,000 — computing it as
    /// `tendered − applied_to_bill` is the second half of the B1.3 defect, and it was computed that
    /// way at the one place that recorded it.
    ///
    /// The result can be negative when a tender does not cover its own share plus its tip; that is
    /// a caller's call to interpret, not this function's to hide. [`settle`](super::settle) refuses such a tender
    /// ([`Self::refuse_unreal`]).
    ///
    /// # Errors
    ///
    /// [`DomainError::Money`] on a currency mismatch or overflow.
    pub fn change(&self) -> Result<Money, DomainError> {
        Ok(self
            .tendered
            .checked_sub(self.applied_to_bill)?
            .checked_sub(self.tip)?)
    }
}

#[cfg(test)]
mod tests {
    use super::Payment;
    use crate::billing::settle;
    use pos_proto::PaymentMethod;
    use pos_proto::money::{CurrencyCode, Money};
    use proptest::prelude::*;

    fn vnd(minor: i64) -> Money {
        Money::new(CurrencyCode::VND, minor)
    }

    proptest! {
        // Whatever settles, every payment in it is one a guest could have made.
        #[test]
        fn a_settlement_holds_only_real_payments(
            amounts in prop::collection::vec((-1_000_i64..=1_000, -1_000_i64..=1_000, -100_i64..=100), 1..=4),
        ) {
            let payments: Vec<Payment> = amounts
                .iter()
                .map(|(tendered, applied, tip)| Payment {
                    method: PaymentMethod::Cash,
                    tendered: vnd(*tendered),
                    applied_to_bill: vnd(*applied),
                    tip: vnd(*tip),
                })
                .collect();
            let total = amounts.iter().map(|(_, applied, _)| applied).sum();
            let real = amounts
                .iter()
                .all(|(tendered, applied, tip)| *applied >= 0 && *tip >= 0 && *tendered >= applied + tip);
            prop_assert_eq!(settle(vnd(total), &payments).is_ok(), real);
        }
    }
}
