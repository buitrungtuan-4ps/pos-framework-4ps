// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a combo line records when it is added: each chosen component's share by standalone price,
//! the tax mode applied and the parts the bill taxes
//! ([ADR-0295](../../../../docs/adr/0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md)
//! decisions 1, 3, 4, 5 and 7).

use pos_proto::locale::{ComboTaxMode, TaxRateTable};
use pos_proto::menu::{ComboComponentShare, ItemKind, LineTaxPart, MenuCatalog, ModifierChoice};
use pos_proto::money::{Money, MoneyError, Rounding};
use pos_proto::{MenuEntry, Quantity, SalesChannel};

use super::combo::{ComboComponent, ComboError, combo_shares, combo_tax_parts};

/// A combo line's record for `sales.order_line.added`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComboLine {
    /// The mode applied: the combo's own, else the store's, never `UNSPECIFIED`.
    pub combo_tax_mode: ComboTaxMode,
    /// One per chosen component, in the order chosen; they sum to the line's total.
    pub component_shares: Vec<ComboComponentShare>,
    /// What the bill taxes; they sum to the line's total.
    pub tax_parts: Vec<LineTaxPart>,
}

/// The line one combo is priced at, as the split needs it.
#[derive(Clone, Copy, Debug)]
pub struct ComboPricing<'a> {
    /// The book the line was priced from, on the order's channel.
    pub menu: &'a MenuCatalog,
    /// The store's tax table.
    pub rates: &'a TaxRateTable,
    /// The order's channel.
    pub sales_channel: SalesChannel,
    /// The store's `locale.combo_tax_mode`, as resolved.
    pub store_mode: ComboTaxMode,
}

/// The combo record for a line of `entry` with `choices` (as the line recorded them), `quantity`
/// and `line_total`, or `None` when `entry` is not a combo.
///
/// The top-level choices are the components. Each weighs its slot's published allocation weight ×
/// its quantity; its extras are its own option price and everything chosen under it, per combo,
/// times the line's quantity. The mode is the combo's own override, else `pricing.store_mode`.
///
/// # Errors
///
/// [`ComboError::NoWeight`] for a component its slot publishes no weight for,
/// [`ComboError::UnknownComponent`] for one the book does not carry, [`ComboError::MissingRate`]
/// for a class with no rate on the channel, and the errors of [`combo_shares`].
pub fn combo_line(
    entry: &MenuEntry,
    choices: &[ModifierChoice],
    quantity: Quantity,
    line_total: Money,
    pricing: ComboPricing<'_>,
) -> Result<Option<ComboLine>, ComboError> {
    if entry.kind.known() != ItemKind::Combo {
        return Ok(None);
    }
    let currency = line_total.currency_code;
    let per_combo = extras_per_combo(choices)?;
    let mut components = Vec::new();
    let mut chosen = Vec::new();
    for (choice, extras) in choices.iter().zip(per_combo) {
        if choice.parent_index.is_some() {
            continue;
        }
        let unit_weight = entry
            .modifier_assignments
            .iter()
            .filter(|slot| Some(slot.modifier_group_id) == choice.modifier_group_id)
            .flat_map(|slot| slot.allocation_weights.iter())
            .find(|weight| weight.menu_item_id == choice.menu_item_id)
            .ok_or(ComboError::NoWeight)?;
        let component_entry = pricing
            .menu
            .get(choice.menu_item_id)
            .ok_or(ComboError::UnknownComponent)?;
        components.push(ComboComponent {
            tax_class_id: component_entry.tax_class_id,
            weight: unit_weight
                .allocation_weight
                .amount_minor
                .checked_mul(i64::from(choice.quantity))
                .ok_or(MoneyError::Overflow)?,
            extras: Money::new(currency, extras)
                .mul_quantity(quantity, Rounding::HalfUp)?
                .amount_minor,
        });
        chosen.push(choice);
    }
    let shares = combo_shares(line_total, &components)?;
    let own = entry.combo_tax_mode.known();
    let mode = if own == ComboTaxMode::Unspecified {
        pricing.store_mode
    } else {
        own
    }
    .effective();
    let tax_parts = combo_tax_parts(mode, entry.tax_class_id, line_total, &components, &shares)
        .into_iter()
        .map(|part| {
            let rate = pricing
                .rates
                .rate_for(part.tax_class_id, pricing.sales_channel)
                .ok_or(ComboError::MissingRate)?;
            Ok(LineTaxPart {
                tax_class_id: part.tax_class_id,
                tax_rate: rate.as_ratio(),
                line_total: part.line_total,
            })
        })
        .collect::<Result<Vec<_>, ComboError>>()?;
    let component_shares = chosen
        .iter()
        .zip(&components)
        .zip(&shares)
        .map(|((choice, component), share)| ComboComponentShare {
            menu_item_id: choice.menu_item_id,
            modifier_group_id: choice.modifier_group_id,
            quantity: choice.quantity,
            tax_class_id: component.tax_class_id,
            extras_amount: Money::new(currency, component.extras),
            allocated_amount: *share,
        })
        .collect();
    Ok(Some(ComboLine {
        combo_tax_mode: mode,
        component_shares,
        tax_parts,
    }))
}

/// A combo line's choices without its `component`-th component (its top-level choice, counted
/// from 0) and everything chosen under it, each kept choice's parent renumbered; and, for each
/// place in the line's flat `modifier_menu_item_ids` (each choice once per unit, as
/// [`super::expand_choices`] lists them), whether it stays. `None` when there is no such component.
#[must_use]
pub fn without_component(
    choices: &[ModifierChoice],
    component: usize,
) -> Option<(Vec<ModifierChoice>, Vec<bool>)> {
    let target = choices
        .iter()
        .enumerate()
        .filter(|(_, choice)| choice.parent_index.is_none())
        .nth(component)
        .map(|(index, _)| index)?;
    let mut removed: Vec<bool> = Vec::with_capacity(choices.len());
    let mut units: Vec<usize> = Vec::with_capacity(choices.len());
    let mut renumbered: Vec<Option<u16>> = Vec::with_capacity(choices.len());
    let mut kept = Vec::new();
    let mut flat_kept = Vec::new();
    for (index, choice) in choices.iter().enumerate() {
        let parent = choice.parent_index.map(usize::from);
        let gone =
            index == target || parent.is_some_and(|p| removed.get(p).copied().unwrap_or(true));
        let parent_units = parent.map_or(1, |p| units.get(p).copied().unwrap_or(1));
        let own = parent_units.saturating_mul(usize::from(choice.quantity));
        flat_kept.extend(core::iter::repeat_n(!gone, own));
        removed.push(gone);
        units.push(own);
        if gone {
            renumbered.push(None);
            continue;
        }
        renumbered.push(u16::try_from(kept.len()).ok());
        let mut moved = choice.clone();
        moved.parent_index = parent.and_then(|p| renumbered.get(p).copied().flatten());
        kept.push(moved);
    }
    Some((kept, flat_kept))
}

/// What each choice and everything under it charges per one of the line's item: its quantity ×
/// (its own price + what its children charge), in minor units. A child always follows its parent,
/// so one pass from the end sums every subtree.
fn extras_per_combo(choices: &[ModifierChoice]) -> Result<Vec<i64>, ComboError> {
    let mut under: Vec<i64> = vec![0; choices.len()];
    let mut subtotal: Vec<i64> = vec![0; choices.len()];
    for (index, choice) in choices.iter().enumerate().rev() {
        let own = choice
            .unit_price
            .amount_minor
            .checked_add(under.get(index).copied().unwrap_or(0))
            .and_then(|each| each.checked_mul(i64::from(choice.quantity)))
            .ok_or(MoneyError::Overflow)?;
        if let Some(slot) = subtotal.get_mut(index) {
            *slot = own;
        }
        if let Some(parent) = choice
            .parent_index
            .and_then(|parent| under.get_mut(usize::from(parent)))
        {
            *parent = parent.checked_add(own).ok_or(MoneyError::Overflow)?;
        }
    }
    Ok(subtotal)
}

#[cfg(test)]
mod tests;
