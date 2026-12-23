// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A channel's price derived from its base channel's
//! ([ADR-0292](../../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)
//! decisions 1–2): one base price per item, and a channel is one rule. Integer minor units only;
//! the cloud's compiler derives every price with this function.

use pos_proto::menu::PriceAdjustMode;
use pos_proto::money::{Money, MoneyError};

use super::option_price::percent_of;

/// How one channel's prices follow its base channel's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PriceDerivation {
    /// The adjustment; `Unspecified` reads as `None`.
    pub mode: PriceAdjustMode,
    /// Minor units, for `PlusAmount`.
    pub amount: Option<i64>,
    /// Basis points, for `PlusPercent`.
    pub bps: Option<i32>,
    /// The step the result rounds to, half up, in minor units; 0 for none (e.g. 1 000 VND).
    pub rounding_step: i64,
}

/// The price `base` becomes under `derivation`: the adjustment (a share rounded half away from
/// zero to the minor unit), then half up to the rounding step.
///
/// # Errors
///
/// [`MoneyError::Overflow`] when it does not fit, and [`MoneyError::NonPositiveWeight`] when it
/// would be below zero — a channel never sells at a negative price.
pub fn derive_channel_price(base: Money, derivation: PriceDerivation) -> Result<Money, MoneyError> {
    let adjusted = match derivation.mode {
        PriceAdjustMode::Unspecified | PriceAdjustMode::None => base.amount_minor,
        PriceAdjustMode::PlusAmount => base
            .amount_minor
            .checked_add(derivation.amount.unwrap_or(0))
            .ok_or(MoneyError::Overflow)?,
        PriceAdjustMode::PlusPercent => base
            .amount_minor
            .checked_add(percent_of(base.amount_minor, derivation.bps.unwrap_or(0))?)
            .ok_or(MoneyError::Overflow)?,
    };
    let stepped = round_to_step(adjusted, derivation.rounding_step)?;
    if stepped < 0 {
        return Err(MoneyError::NonPositiveWeight);
    }
    Ok(Money::new(base.currency_code, stepped))
}

/// `value` rounded half up to a multiple of `step`; unchanged for a step of zero or less.
fn round_to_step(value: i64, step: i64) -> Result<i64, MoneyError> {
    if step <= 0 {
        return Ok(value);
    }
    let remainder = value.rem_euclid(step);
    let down = value - remainder;
    if remainder.checked_mul(2).ok_or(MoneyError::Overflow)? >= step {
        down.checked_add(step).ok_or(MoneyError::Overflow)
    } else {
        Ok(down)
    }
}

#[cfg(test)]
mod tests {
    use pos_proto::menu::PriceAdjustMode;
    use pos_proto::money::{CurrencyCode, Money, MoneyError};
    use proptest::prelude::*;

    use super::{PriceDerivation, derive_channel_price};

    fn vnd(minor: i64) -> Money {
        Money::new(CurrencyCode::VND, minor)
    }

    fn rule(
        mode: PriceAdjustMode,
        amount: Option<i64>,
        bps: Option<i32>,
        step: i64,
    ) -> PriceDerivation {
        PriceDerivation {
            mode,
            amount,
            bps,
            rounding_step: step,
        }
    }

    #[test]
    fn grab_at_dine_in_plus_eighteen_percent_rounded_to_a_thousand() {
        // 159,000 + 18 % = 187,620 → 188,000.
        assert_eq!(
            derive_channel_price(
                vnd(159_000),
                rule(PriceAdjustMode::PlusPercent, None, Some(1_800), 1_000)
            ),
            Ok(vnd(188_000))
        );
        // Take-away at dine-in, unchanged.
        assert_eq!(
            derive_channel_price(vnd(159_000), rule(PriceAdjustMode::None, None, None, 0)),
            Ok(vnd(159_000))
        );
        // Plus 5,000, a half step rounds up: 164,500 at step 1,000 → 165,000.
        assert_eq!(
            derive_channel_price(
                vnd(159_500),
                rule(PriceAdjustMode::PlusAmount, Some(5_000), None, 1_000)
            ),
            Ok(vnd(165_000))
        );
    }

    #[test]
    fn a_price_below_zero_is_refused() {
        assert_eq!(
            derive_channel_price(
                vnd(1_000),
                rule(PriceAdjustMode::PlusAmount, Some(-2_000), None, 0)
            ),
            Err(MoneyError::NonPositiveWeight)
        );
    }

    proptest! {
        /// A stepped price is a multiple of the step and within half a step of the unstepped one.
        #[test]
        fn a_step_moves_a_price_by_at_most_half_a_step(base in 0_i64..10_000_000, bps in -5_000_i32..5_000, step in 1_i64..10_000) {
            let unstepped = derive_channel_price(vnd(base), rule(PriceAdjustMode::PlusPercent, None, Some(bps), 0)).expect("fits");
            let stepped = derive_channel_price(vnd(base), rule(PriceAdjustMode::PlusPercent, None, Some(bps), step)).expect("fits");
            prop_assert_eq!(stepped.amount_minor % step, 0);
            prop_assert!((stepped.amount_minor - unstepped.amount_minor).abs() * 2 <= step);
        }
    }
}
