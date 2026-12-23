// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What one option of a group costs on a channel
//! ([ADR-0291](../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)
//! decision 3). Integer minor units only; the cloud's compiler resolves each option with this
//! function, so the published price and the store's arithmetic are one rule.

use pos_proto::menu::OptionPriceMode;
use pos_proto::money::{CurrencyCode, Money, MoneyError};

/// How an option is priced, as authored on its group (or overridden on one item).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptionPricing {
    /// The mode; `Unspecified` reads as `Inherit`.
    pub mode: OptionPriceMode,
    /// Minor units, for `Fixed` and `ItemPlusAmount`.
    pub amount: Option<i64>,
    /// Basis points, for `ItemPlusPercent`.
    pub bps: Option<i32>,
}

/// What choosing one of the option adds, in `currency`, given its item's own price on the channel
/// (`None` when the channel does not price it), or `None` when the option cannot be offered there:
/// a mode that starts from the item's price, on a channel with none.
///
/// `ItemPlusPercent` rounds the share half away from zero to the minor unit, once.
///
/// # Errors
///
/// [`MoneyError::Overflow`] when the result does not fit, and [`MoneyError::CurrencyMismatch`] when
/// the item is priced in another currency than `currency`.
pub fn option_price(
    pricing: OptionPricing,
    item_price: Option<Money>,
    currency: CurrencyCode,
) -> Result<Option<Money>, MoneyError> {
    if let Some(price) = item_price
        && price.currency_code != currency
    {
        return Err(MoneyError::CurrencyMismatch {
            left: currency,
            right: price.currency_code,
        });
    }
    let amount = pricing.amount.unwrap_or(0);
    match pricing.mode {
        OptionPriceMode::Unspecified | OptionPriceMode::Inherit => Ok(item_price),
        OptionPriceMode::Free => Ok(Some(Money::zero(currency))),
        OptionPriceMode::Fixed => Ok(Some(Money::new(currency, amount))),
        OptionPriceMode::ItemPlusAmount => item_price
            .map(|price| price.checked_add(Money::new(currency, amount)))
            .transpose(),
        OptionPriceMode::ItemPlusPercent => {
            let Some(price) = item_price else {
                return Ok(None);
            };
            let share = percent_of(price.amount_minor, pricing.bps.unwrap_or(0))?;
            price.checked_add(Money::new(currency, share)).map(Some)
        }
    }
}

/// `minor × bps / 10 000`, rounded half away from zero.
pub(super) fn percent_of(minor: i64, bps: i32) -> Result<i64, MoneyError> {
    let product = i128::from(minor) * i128::from(bps);
    let quotient = product / 10_000;
    let remainder = product % 10_000;
    let rounded = if remainder.abs() * 2 >= 10_000 {
        quotient + remainder.signum()
    } else {
        quotient
    };
    i64::try_from(rounded).map_err(|_overflow| MoneyError::Overflow)
}

#[cfg(test)]
mod tests {
    use pos_proto::menu::OptionPriceMode;
    use pos_proto::money::{CurrencyCode, Money, MoneyError};

    use super::{OptionPricing, option_price};

    fn vnd(minor: i64) -> Money {
        Money::new(CurrencyCode::VND, minor)
    }

    fn priced(mode: OptionPriceMode, amount: Option<i64>, bps: Option<i32>) -> OptionPricing {
        OptionPricing { mode, amount, bps }
    }

    #[test]
    fn each_mode_prices_from_the_item_or_on_its_own() {
        let item = Some(vnd(40_000));
        let cases = [
            (
                priced(OptionPriceMode::Unspecified, None, None),
                Some(vnd(40_000)),
            ),
            (
                priced(OptionPriceMode::Inherit, None, None),
                Some(vnd(40_000)),
            ),
            (
                priced(OptionPriceMode::Fixed, Some(25_000), None),
                Some(vnd(25_000)),
            ),
            (
                priced(OptionPriceMode::ItemPlusAmount, Some(10_000), None),
                Some(vnd(50_000)),
            ),
            (
                priced(OptionPriceMode::ItemPlusAmount, Some(-5_000), None),
                Some(vnd(35_000)),
            ),
            (
                priced(OptionPriceMode::ItemPlusPercent, None, Some(1_250)),
                Some(vnd(45_000)),
            ),
            (priced(OptionPriceMode::Free, None, None), Some(vnd(0))),
        ];
        for (pricing, expected) in cases {
            assert_eq!(
                option_price(pricing, item, CurrencyCode::VND),
                Ok(expected),
                "{pricing:?}"
            );
        }
    }

    #[test]
    fn a_mode_that_starts_from_the_item_cannot_offer_an_unpriced_one_and_the_others_can() {
        for mode in [
            OptionPriceMode::Inherit,
            OptionPriceMode::ItemPlusAmount,
            OptionPriceMode::ItemPlusPercent,
        ] {
            assert_eq!(
                option_price(priced(mode, Some(1), Some(1)), None, CurrencyCode::VND),
                Ok(None)
            );
        }
        assert_eq!(
            option_price(
                priced(OptionPriceMode::Fixed, Some(9), None),
                None,
                CurrencyCode::VND
            ),
            Ok(Some(vnd(9)))
        );
    }

    #[test]
    fn a_percentage_rounds_half_away_from_zero_once() {
        // 10.5 % of 1 001 is 105.105 → 105; 15 % of 1 010 is 151.5 → 152; −15 % → −152.
        let at = |bps, minor| {
            option_price(
                priced(OptionPriceMode::ItemPlusPercent, None, Some(bps)),
                Some(vnd(minor)),
                CurrencyCode::VND,
            )
        };
        assert_eq!(at(1_050, 1_001), Ok(Some(vnd(1_106))));
        assert_eq!(at(1_500, 1_010), Ok(Some(vnd(1_162))));
        assert_eq!(at(-1_500, 1_010), Ok(Some(vnd(858))));
    }

    #[test]
    fn another_currency_and_an_overflow_are_refused() {
        assert!(matches!(
            option_price(
                priced(OptionPriceMode::Inherit, None, None),
                Some(Money::new(CurrencyCode::JPY, 1)),
                CurrencyCode::VND
            ),
            Err(MoneyError::CurrencyMismatch { .. })
        ));
        assert_eq!(
            option_price(
                priced(OptionPriceMode::ItemPlusAmount, Some(i64::MAX), None),
                Some(vnd(1)),
                CurrencyCode::VND
            ),
            Err(MoneyError::Overflow)
        );
    }
}
