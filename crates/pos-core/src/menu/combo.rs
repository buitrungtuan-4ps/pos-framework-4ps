// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! How a combo line's price is split over its components, what its tax is computed on, and what
//! voiding one component takes off
//! ([ADR-0291](../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)
//! decision 6,
//! [ADR-0295](../../../../docs/adr/0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md)).
//!
//! One rule, [`allocate_by_weight`], does every split: each part is ⌊*amount*·*w*/Σ*w*⌋ in `i128`,
//! and the remainder (fewer units than there are parts) goes to the largest weight, ties to the
//! first in display order. It is not [`Money::allocate`], which gives the residual to the last
//! weight; ADR-0291's rule is the accepted one. Integer minor units throughout, and the parts
//! always sum exactly to what was split.

use pos_proto::TaxClassId;
use pos_proto::locale::ComboTaxMode;
use pos_proto::money::{Money, MoneyError, Rounding, div_round};

/// The most components one combo line may have, so every split here is bounded.
pub const MAX_COMBO_COMPONENTS: usize = 32;

/// One chosen component of a combo line, as the split needs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ComboComponent {
    /// The tax class its share is taxed at under [`ComboTaxMode::AllocateByStandalonePrice`].
    pub tax_class_id: TaxClassId,
    /// Its allocation weight: the component's standalone price on the order's channel × its
    /// quantity in the slot (or the authored `allocation_price`), in minor units, above zero.
    pub weight: i64,
    /// What its options and modifiers charge for the whole line, in minor units, zero or more.
    /// An extra is never discounted by the combo: it comes off the top and is added back to this
    /// component's share.
    pub extras: i64,
}

/// One amount the bill taxes for a combo line (the line event's `tax_parts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ComboTaxPart {
    /// The class it is taxed at.
    pub tax_class_id: TaxClassId,
    /// The amount taxed, in the line's currency.
    pub line_total: Money,
}

/// What voiding one component under `COMBO_COMPONENT_VOID_REPRICE_WITHOUT_COMPONENT` does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ComponentVoid {
    /// What the line's total changes by: the component's current share, negated (zero or less).
    pub amount_delta: Money,
    /// `true` when it was the last component left, so the whole line is voided instead.
    pub voids_line: bool,
}

/// Why a combo line cannot be split.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComboError {
    /// More components than [`MAX_COMBO_COMPONENTS`].
    TooManyComponents,
    /// A component with a weight of zero or less: the publish gate refuses such a combo, so a
    /// line never reaches here with one.
    NonPositiveWeight,
    /// Extras below zero, or more than the line's total.
    ExtrasOutOfRange,
    /// A discount below zero, or more than the shares it is split over.
    DiscountOutOfRange,
    /// No component at that index, or a component the book does not carry.
    UnknownComponent,
    /// A component its slot publishes no allocation weight for.
    NoWeight,
    /// A component's tax class has no rate on the order's channel.
    MissingRate,
    /// An amount does not fit, or amounts in two currencies were combined.
    Money(MoneyError),
}

impl core::fmt::Display for ComboError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::TooManyComponents => write!(
                f,
                "a combo line has at most {MAX_COMBO_COMPONENTS} components"
            ),
            Self::NonPositiveWeight => {
                f.write_str("every combo component needs an allocation weight above zero")
            }
            Self::ExtrasOutOfRange => {
                f.write_str("a combo's extras are below zero or above its total")
            }
            Self::DiscountOutOfRange => {
                f.write_str("a combo's discount is below zero or above its total")
            }
            Self::UnknownComponent => f.write_str("the combo line has no such component"),
            Self::NoWeight => {
                f.write_str("a combo component has no allocation weight on this menu")
            }
            Self::MissingRate => {
                f.write_str("a combo component's tax class has no rate on this channel")
            }
            Self::Money(error) => write!(f, "{error}"),
        }
    }
}

impl core::error::Error for ComboError {}

impl From<MoneyError> for ComboError {
    fn from(error: MoneyError) -> Self {
        Self::Money(error)
    }
}

/// `amount` split over `weights`: ⌊`amount`·*w*/Σ*w*⌋ each, the remainder to the largest weight,
/// ties to the first. The parts sum exactly to `amount`.
///
/// An empty `weights` gives no parts; weights that sum to zero are refused.
///
/// # Errors
///
/// [`ComboError::TooManyComponents`], [`ComboError::NonPositiveWeight`] for a negative weight or a
/// zero sum, or [`ComboError::Money`] on overflow.
pub fn allocate_by_weight(amount: i64, weights: &[i64]) -> Result<Vec<i64>, ComboError> {
    if weights.len() > MAX_COMBO_COMPONENTS {
        return Err(ComboError::TooManyComponents);
    }
    if weights.is_empty() {
        return Ok(Vec::new());
    }
    if weights.iter().any(|weight| *weight < 0) {
        return Err(ComboError::NonPositiveWeight);
    }
    let total_weight: i128 = weights.iter().map(|weight| i128::from(*weight)).sum();
    if total_weight <= 0 {
        return Err(ComboError::NonPositiveWeight);
    }
    let mut parts = Vec::with_capacity(weights.len());
    let mut assigned: i64 = 0;
    for weight in weights {
        let numerator = i128::from(amount)
            .checked_mul(i128::from(*weight))
            .ok_or(MoneyError::Overflow)?;
        let part = div_round(numerator, total_weight, Rounding::Floor)?;
        assigned = assigned.checked_add(part).ok_or(MoneyError::Overflow)?;
        parts.push(part);
    }
    let remainder = amount.checked_sub(assigned).ok_or(MoneyError::Overflow)?;
    let dearest = index_of_largest(weights);
    if let Some(part) = parts.get_mut(dearest) {
        *part = part.checked_add(remainder).ok_or(MoneyError::Overflow)?;
    }
    Ok(parts)
}

/// The index of the largest value, the first of equals; 0 for an empty slice.
fn index_of_largest(values: &[i64]) -> usize {
    let mut best = 0;
    for (index, value) in values.iter().enumerate() {
        if values.get(best).is_some_and(|current| value > current) {
            best = index;
        }
    }
    best
}

/// Each component's share of a combo line's `line_total` (the line event's
/// `component_shares[].allocated_amount`): the extras come off the top, the rest is split by
/// [`allocate_by_weight`] over the components' weights, and each component's extras are added
/// back. The shares sum exactly to `line_total`, whatever the tax mode.
///
/// # Errors
///
/// [`ComboError::ExtrasOutOfRange`] when the extras are negative or exceed the total,
/// [`ComboError::NonPositiveWeight`] for a weight of zero or less, and the errors of
/// [`allocate_by_weight`].
pub fn combo_shares(
    line_total: Money,
    components: &[ComboComponent],
) -> Result<Vec<Money>, ComboError> {
    if components.len() > MAX_COMBO_COMPONENTS {
        return Err(ComboError::TooManyComponents);
    }
    if components.iter().any(|component| component.weight <= 0) {
        return Err(ComboError::NonPositiveWeight);
    }
    let mut extras: i64 = 0;
    for component in components {
        if component.extras < 0 {
            return Err(ComboError::ExtrasOutOfRange);
        }
        extras = extras
            .checked_add(component.extras)
            .ok_or(MoneyError::Overflow)?;
    }
    let rest = line_total
        .amount_minor
        .checked_sub(extras)
        .ok_or(MoneyError::Overflow)?;
    if rest < 0 {
        return Err(ComboError::ExtrasOutOfRange);
    }
    let weights: Vec<i64> = components
        .iter()
        .map(|component| component.weight)
        .collect();
    let parts = allocate_by_weight(rest, &weights)?;
    components
        .iter()
        .zip(parts)
        .map(|(component, part)| {
            part.checked_add(component.extras)
                .map(|amount| Money::new(line_total.currency_code, amount))
                .ok_or(ComboError::Money(MoneyError::Overflow))
        })
        .collect()
}

/// A line discount (or comp, or the line's portion of a bill discount) split over the
/// components' pre-discount `shares` by the same rule: remainder to the largest share, ties to
/// the first. A comp of the whole line zeroes every share.
///
/// No part exceeds its share: should the remainder not fit in the largest share (possible only
/// for amounts of a few minor units), what does not fit passes to the next-largest, so a net
/// share never goes below zero.
///
/// # Errors
///
/// [`ComboError::DiscountOutOfRange`] when `discount` is negative or more than the shares'
/// sum, and [`ComboError::Money`] on a currency mismatch or overflow.
pub fn split_by_shares(discount: Money, shares: &[Money]) -> Result<Vec<Money>, ComboError> {
    if shares.len() > MAX_COMBO_COMPONENTS {
        return Err(ComboError::TooManyComponents);
    }
    let mut total: i64 = 0;
    for share in shares {
        if share.currency_code != discount.currency_code {
            return Err(MoneyError::CurrencyMismatch {
                left: discount.currency_code,
                right: share.currency_code,
            }
            .into());
        }
        total = total
            .checked_add(share.amount_minor)
            .ok_or(MoneyError::Overflow)?;
    }
    if discount.amount_minor < 0 || discount.amount_minor > total {
        return Err(ComboError::DiscountOutOfRange);
    }
    let zero = Money::zero(discount.currency_code);
    if discount.amount_minor == 0 {
        return Ok(vec![zero; shares.len()]);
    }
    let weights: Vec<i64> = shares.iter().map(|share| share.amount_minor).collect();
    let mut parts = allocate_by_weight(discount.amount_minor, &weights)?;
    spill_over_room(&mut parts, &weights);
    Ok(parts
        .into_iter()
        .map(|part| Money::new(discount.currency_code, part))
        .collect())
}

/// Moves whatever a part holds beyond its room to the next-largest rooms, largest first, ties to
/// the first. Only the remainder can overshoot, and the total never exceeds the rooms' sum.
fn spill_over_room(parts: &mut [i64], rooms: &[i64]) {
    let mut excess: i64 = 0;
    for (part, room) in parts.iter_mut().zip(rooms) {
        if *part > *room {
            excess = excess.saturating_add(*part - *room);
            *part = *room;
        }
    }
    let mut order: Vec<usize> = (0..rooms.len()).collect();
    order.sort_by(|left, right| {
        rooms
            .get(*right)
            .cmp(&rooms.get(*left))
            .then(left.cmp(right))
    });
    for index in order {
        if excess == 0 {
            break;
        }
        if let (Some(part), Some(room)) = (parts.get_mut(index), rooms.get(index)) {
            let take = excess.min(*room - *part);
            *part += take;
            excess -= take;
        }
    }
}

/// What the bill taxes for a combo line (its `tax_parts`), under the effective `mode`: one part
/// per component at its own class, each its share, under
/// [`ComboTaxMode::AllocateByStandalonePrice`]; one part, the whole line at the combo's own class,
/// under [`ComboTaxMode::ComboItemRate`]. A combo with no component chosen is one part at its own
/// class under either mode.
///
/// `shares` are the components' current shares (after any discount), in the order of
/// `components`.
#[must_use]
pub fn combo_tax_parts(
    mode: ComboTaxMode,
    combo_tax_class_id: TaxClassId,
    line_total: Money,
    components: &[ComboComponent],
    shares: &[Money],
) -> Vec<ComboTaxPart> {
    let whole = || {
        vec![ComboTaxPart {
            tax_class_id: combo_tax_class_id,
            line_total,
        }]
    };
    match mode.effective() {
        ComboTaxMode::ComboItemRate | ComboTaxMode::Unspecified => whole(),
        ComboTaxMode::AllocateByStandalonePrice if components.is_empty() => whole(),
        ComboTaxMode::AllocateByStandalonePrice => components
            .iter()
            .zip(shares)
            .map(|(component, share)| ComboTaxPart {
                tax_class_id: component.tax_class_id,
                line_total: *share,
            })
            .collect(),
    }
}

/// What voiding the component at `index` takes off the line, given the current shares of the
/// components still on it (after any discount, extras included). Nothing is re-allocated: the
/// other shares, and their tax parts, stay as they were.
///
/// # Errors
///
/// [`ComboError::UnknownComponent`] when there is no component at `index`, or
/// [`ComboError::Money`] on overflow.
pub fn component_void(
    remaining_shares: &[Money],
    index: usize,
) -> Result<ComponentVoid, ComboError> {
    let share = remaining_shares
        .get(index)
        .ok_or(ComboError::UnknownComponent)?;
    Ok(ComponentVoid {
        amount_delta: share.checked_neg()?,
        voids_line: remaining_shares.len() == 1,
    })
}

#[cfg(test)]
mod tests;
