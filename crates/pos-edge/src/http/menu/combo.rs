// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What `GET /api/menu` says about a combo
//! ([ADR-0295](../../../../../docs/adr/0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md)):
//! the rule for voiding one of its dishes, resolved against the store's setting.

use pos_proto::WireEnum as _;
use pos_proto::locale::ComboComponentVoid;
use pos_proto::menu::{ItemKind, MenuEntry};

/// The rule for voiding one dish of `entry`, resolved: the combo's own `combo_component_void`,
/// else the store's `store` value, never `UNSPECIFIED` (ADR-0295 decision 9). `None` for an item
/// that is not a combo.
pub(super) fn void_rule(entry: &MenuEntry, store: ComboComponentVoid) -> Option<&'static str> {
    if entry.kind.known() != ItemKind::Combo {
        return None;
    }
    let own = entry.combo_component_void.known();
    let rule = if own == ComboComponentVoid::Unspecified {
        store
    } else {
        own
    };
    Some(rule.effective().as_wire())
}

/// An item's kind as its `ITEM_KIND_*` token, `None` for a standard item. A token from a newer
/// cloud is passed on as it arrived.
pub(super) fn kind_of(entry: &MenuEntry) -> Option<String> {
    (!entry.kind.is_unspecified() || entry.kind.is_unrecognised())
        .then(|| entry.kind.as_wire().to_owned())
}

#[cfg(test)]
mod tests {
    use pos_proto::SalesChannel;
    use pos_proto::ids::{MenuItemId, TaxClassId};
    use pos_proto::locale::{ComboComponentVoid, TaxRate, TaxRateTable};
    use pos_proto::menu::{ItemKind, MenuEntry};
    use pos_proto::money::{CurrencyCode, Money};
    use pos_proto::text::DisplayName;
    use pos_proto::ulid::Ulid;
    use pos_proto::wire_enum::Open;

    use super::super::MenuItemResponse;
    use super::void_rule;

    fn class() -> TaxClassId {
        TaxClassId::new(Ulid::from_u128(1))
    }

    fn entry(available: bool) -> MenuEntry {
        MenuEntry {
            available,
            ..MenuEntry::new(
                MenuItemId::new(Ulid::from_u128(500)),
                DisplayName::new("Set lunch"),
                Money::new(CurrencyCode::VND, 150_000),
                class(),
            )
        }
    }

    #[test]
    fn a_combo_says_its_kind_and_its_resolved_dish_void_rule_and_a_plain_item_neither() {
        let rates =
            TaxRateTable::new().with(class(), SalesChannel::DineIn, TaxRate::from_percent(10));
        let plain = entry(true);
        let served = serde_json::to_value(MenuItemResponse::from_entry(
            &plain,
            &rates,
            (SalesChannel::DineIn, ""),
            false,
        ))
        .expect("serialises");
        assert!(served.get("kind").is_none());
        assert!(served.get("combo_component_void").is_none());
        assert_eq!(
            void_rule(&plain, ComboComponentVoid::RepriceWithoutComponent),
            None
        );

        let mut combo = entry(true);
        combo.kind = Open::from_known(ItemKind::Combo);
        let served = serde_json::to_value(MenuItemResponse::from_entry(
            &combo,
            &rates,
            (SalesChannel::DineIn, ""),
            false,
        ))
        .expect("serialises");
        assert_eq!(served["kind"], "ITEM_KIND_COMBO");
        // The store's value applies, and an unset one reads as the default.
        assert_eq!(
            void_rule(&combo, ComboComponentVoid::Unspecified),
            Some("COMBO_COMPONENT_VOID_REFUSE")
        );
        assert_eq!(
            void_rule(&combo, ComboComponentVoid::RepriceWithoutComponent),
            Some("COMBO_COMPONENT_VOID_REPRICE_WITHOUT_COMPONENT")
        );
        // The combo's own override wins over the store's.
        combo.combo_component_void = Open::from_known(ComboComponentVoid::Refuse);
        assert_eq!(
            void_rule(&combo, ComboComponentVoid::RepriceWithoutComponent),
            Some("COMBO_COMPONENT_VOID_REFUSE")
        );
    }
}
