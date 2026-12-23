// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The options chosen on a line, each under the item or the option it was chosen for, as
//! `sales.order_line.added` nests them in its payload
//! ([ADR-0291](../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)
//! decision 10).

use serde::{Deserialize, Serialize};

use crate::ids::{MenuItemId, ModifierGroupId};
use crate::money::Money;
use crate::text::DisplayName;

/// One option chosen on a line, as the line was priced (ADR-0291 decision 10).
///
/// `parent_index` places it: absent, it was chosen for the line's own item ("Large" on a pizza);
/// present, for the earlier choice at that index ("no ice" on the Coke of a combo). Its quantity is
/// per one of what it was chosen for. A parent always comes before its children, so a reader builds
/// the tree in one pass.
///
/// The line's `modifier_menu_item_ids` still lists every choice, once per unit it is chosen for one
/// of the line's item, so a reader that knows only the flat list fires and prints as before. The
/// line leaves the list of choices off the wire while it is empty, which is every line a device sent
/// without choices and every line before the field, so their bytes stay the same.
///
/// What the guest is charged is still the line's `unit_price`: a group's pricing mode may charge
/// less than the sum of its options (`MAX`, `AVERAGE_ROUND_UP`), so `unit_price` here is the option's
/// own published price, for the receipt and for reporting, never a second total.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct ModifierChoice {
    /// The option's item.
    pub menu_item_id: MenuItemId,
    /// The group it was chosen from, on the item or option it was chosen for. Absent for a modifier
    /// of an item with no groups, which is accepted as before groups existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub modifier_group_id: Option<ModifierGroupId>,
    /// How many, per one of what it was chosen for, at least one.
    pub quantity: u16,
    /// The index, in the same list, of the choice it was chosen for. Absent for the line's own item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub parent_index: Option<u16>,
    /// The price of one, as the option was published on this item and channel.
    pub unit_price: Money,
    /// The option's name when the line was priced (ADR-0144).
    pub display_name: DisplayName,
}

// The personal-data barrier for a part of a payload, field by field, and its fields in the snapshot.
crate::envelope::payload_part!(ModifierChoice {
    menu_item_id,
    modifier_group_id,
    quantity,
    parent_index,
    unit_price,
    display_name,
});
