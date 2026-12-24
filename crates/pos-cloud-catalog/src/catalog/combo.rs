// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Whether an item is a combo, and the combo's own tax and void rules
//! ([ADR-0291](../../../../docs/adr/0291-one-master-item-and-option-groups-carry-their-rules-on-the-link.md)
//! decision 6,
//! [ADR-0295](../../../../docs/adr/0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md)
//! decisions 3 and 9).

use serde::{Deserialize, Serialize};

use pos_proto::locale::{ComboComponentVoid, ComboTaxMode};
use pos_proto::menu::ItemKind;
use pos_proto::wire_enum::Open;

/// An item's kind and, for a combo, its overrides of the store's `locale` settings. Every field
/// absent is a standard item, which every item was before.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct ItemCombo {
    /// `ITEM_KIND_COMBO` for a combo, whose option groups are its slots; absent for a standard
    /// item.
    #[serde(default, skip_serializing_if = "Open::is_unspecified")]
    pub kind: Open<ItemKind>,
    /// The combo's own tax mode, above every scope's `locale.combo_tax_mode`; absent for none.
    #[serde(default, skip_serializing_if = "Open::is_unspecified")]
    pub combo_tax_mode: Open<ComboTaxMode>,
    /// The combo's own rule for voiding one component, above `locale.combo_component_void`;
    /// absent for none.
    #[serde(default, skip_serializing_if = "Open::is_unspecified")]
    pub combo_component_void: Open<ComboComponentVoid>,
}

impl ItemCombo {
    /// Whether the item is a combo.
    #[must_use]
    pub fn is_combo(&self) -> bool {
        self.kind.known() == ItemKind::Combo
    }

    /// The first field that is set on an item that is not a combo, or carries a value this
    /// release does not know: the field a write is refused `422` for.
    #[must_use]
    pub fn fault(&self) -> Option<&'static str> {
        if self.kind.is_unrecognised() {
            return Some("kind");
        }
        if self.combo_tax_mode.is_unrecognised()
            || (!self.is_combo() && !self.combo_tax_mode.is_unspecified())
        {
            return Some("combo_tax_mode");
        }
        if self.combo_component_void.is_unrecognised()
            || (!self.is_combo() && !self.combo_component_void.is_unspecified())
        {
            return Some("combo_component_void");
        }
        None
    }

    /// The `catalog_items` columns: the kind token and each override's token, `None` when unset.
    #[must_use]
    pub fn columns(&self) -> (&str, Option<&str>, Option<&str>) {
        (
            self.kind.as_wire(),
            (!self.combo_tax_mode.is_unspecified()).then(|| self.combo_tax_mode.as_wire()),
            (!self.combo_component_void.is_unspecified())
                .then(|| self.combo_component_void.as_wire()),
        )
    }

    /// The fields from the `catalog_items` columns; a null override is none.
    #[must_use]
    pub fn from_columns(kind: &str, tax_mode: Option<&str>, component_void: Option<&str>) -> Self {
        Self {
            kind: Open::parse(kind),
            combo_tax_mode: tax_mode.map(Open::parse).unwrap_or_default(),
            combo_component_void: component_void.map(Open::parse).unwrap_or_default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use pos_proto::locale::ComboTaxMode;
    use pos_proto::menu::ItemKind;
    use pos_proto::wire_enum::Open;

    use super::ItemCombo;

    #[test]
    fn a_standard_item_writes_no_override_and_reads_back_the_same() {
        let standard = ItemCombo::default();
        assert_eq!(standard.columns(), ("ITEM_KIND_UNSPECIFIED", None, None));
        assert_eq!(
            ItemCombo::from_columns("ITEM_KIND_UNSPECIFIED", None, None),
            standard
        );
        assert_eq!(
            serde_json::to_value(&standard).unwrap(),
            serde_json::json!({})
        );
    }

    #[test]
    fn an_override_needs_a_combo_and_a_known_value() {
        let mut combo = ItemCombo {
            kind: Open::from_known(ItemKind::Combo),
            combo_tax_mode: Open::from_known(ComboTaxMode::ComboItemRate),
            ..ItemCombo::default()
        };
        assert_eq!(combo.fault(), None);
        let (kind, mode, void) = combo.columns();
        assert_eq!(ItemCombo::from_columns(kind, mode, void), combo);
        combo.kind = Open::default();
        assert_eq!(combo.fault(), Some("combo_tax_mode"));
        combo.kind = Open::parse("ITEM_KIND_BUNDLE");
        assert_eq!(combo.fault(), Some("kind"));
    }
}
