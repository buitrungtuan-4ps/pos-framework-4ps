// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a combo line records about its components and what was taxed, on `sales.order_line.added`
//! ([ADR-0295](../../../../docs/adr/0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md)
//! decision 7).

use serde::{Deserialize, Serialize};

use crate::ids::{MenuItemId, ModifierGroupId, TaxClassId};
use crate::money::{Money, Ratio};

/// One chosen component of a combo line and its share of the line's total by standalone price,
/// written under either tax mode, so cost and a per-component report never depend on the mode.
/// The shares sum to the line's total.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct ComboComponentShare {
    /// The component's item.
    pub menu_item_id: MenuItemId,
    /// The slot it was chosen in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modifier_group_id: Option<ModifierGroupId>,
    /// How many of it, per one combo.
    pub quantity: u16,
    /// Its own tax class.
    pub tax_class_id: TaxClassId,
    /// What its options charge, for the whole line; never discounted by the combo.
    pub extras_amount: Money,
    /// Its share of the line's total, extras included.
    pub allocated_amount: Money,
}

/// One amount the bill taxes for a combo line: a component's share at its class under
/// `COMBO_TAX_MODE_ALLOCATE_BY_STANDALONE_PRICE`, or the whole line at the combo's class under
/// `COMBO_TAX_MODE_COMBO_ITEM_RATE` (ADR-0291 decision 10). The parts sum to the line's total.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct LineTaxPart {
    /// The class it is taxed at.
    pub tax_class_id: TaxClassId,
    /// The class's rate on the order's channel at this moment.
    pub tax_rate: Ratio,
    /// The amount taxed.
    pub line_total: Money,
}

crate::envelope::payload_part!(ComboComponentShare {
    menu_item_id,
    modifier_group_id,
    quantity,
    tax_class_id,
    extras_amount,
    allocated_amount,
});

crate::envelope::payload_part!(LineTaxPart {
    tax_class_id,
    tax_rate,
    line_total,
});
