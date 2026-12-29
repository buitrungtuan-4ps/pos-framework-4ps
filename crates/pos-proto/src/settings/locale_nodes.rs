// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The `locale` node's settings (ADR-0160, ADR-0295, ADR-0355).

use crate::locale::{ComboComponentVoid, ComboTaxMode, LocaleSettings, TaxPoint, TaxRounding};
use crate::wire_enum::WireEnum as _;

use super::{NEXT_RELEASE, STORE_WIDE, Setting, SettingShape, choices};

/// The settings on the `locale` node, in the register's order.
pub(super) fn locale_settings() -> Vec<Setting> {
    vec![
        Setting {
            node: LocaleSettings::NODE,
            field: "tax_rounding",
            shape: SettingShape::Choice {
                values: choices::<TaxRounding>(),
                default: LocaleSettings::default().tax_rounding().as_wire(),
                // No country is given a different value (ADR-0160 decision 2), so no store changes
                // when it takes the release that brings the setting.
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "How each tax amount and each fee rounds to the currency's minor unit: the \
                      tax of each tax class, whether prices include their tax or not, the tax on a \
                      fee, and the fee itself. `TAX_ROUNDING_HALF_UP` rounds half a unit or more \
                      up, as before. `TAX_ROUNDING_DOWN` drops the fraction. It does not round the \
                      total to the country's coins, which stays half-up, or a line's price. A bill \
                      is computed with the mode in force when it is computed, so change it outside \
                      trading hours.",
        },
        Setting {
            node: LocaleSettings::NODE,
            field: "combo_tax_mode",
            shape: SettingShape::Choice {
                values: choices::<ComboTaxMode>(),
                default: LocaleSettings::default().combo_tax_mode().as_wire(),
                // No country seeds or forbids a value until legal answers R25 (ADR-0295
                // decision 2).
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "What a combo's tax is computed on. `COMBO_TAX_MODE_ALLOCATE_BY_STANDALONE_PRICE` \
                      splits the combo's price over its components by their standalone prices and \
                      taxes each share at that component's tax class. `COMBO_TAX_MODE_COMBO_ITEM_RATE` \
                      taxes the whole combo at the combo item's own tax class. A combo item may \
                      set its own mode, which wins over this one. The split by standalone price is \
                      recorded for cost and product mix under either mode.",
        },
        Setting {
            node: LocaleSettings::NODE,
            field: "combo_component_void",
            shape: SettingShape::Choice {
                values: choices::<ComboComponentVoid>(),
                default: LocaleSettings::default().combo_component_void().as_wire(),
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "What voiding one component of a combo does. `COMBO_COMPONENT_VOID_REFUSE` \
                      refuses it: the whole combo is voided and rung again. \
                      `COMBO_COMPONENT_VOID_REPRICE_WITHOUT_COMPONENT` takes that component's share \
                      off the combo's price and voids it in the kitchen, leaving every other share \
                      as it was. It takes the reason and the permission a line void takes. A combo \
                      item may set its own rule, which wins over this one.",
        },
        Setting {
            node: LocaleSettings::NODE,
            field: "tax_point",
            shape: SettingShape::Choice {
                values: choices::<TaxPoint>(),
                default: LocaleSettings::default().tax_point().as_wire(),
                // No country seeds a value until its accountant confirms one (ADR-0355).
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "The moment a bill is taxed at, where a tax rate changes while the bill is open. \
                      `TAX_POINT_SETTLED` taxes it when it is paid: a bill opened at an earlier rate is \
                      not paid until somebody at the till takes the new rate and shows the guest the new \
                      total. `TAX_POINT_BILL_OPENED` keeps the rate it opened with. A bill already paid in \
                      part keeps its rate either way. To be confirmed by the accountant for each country: \
                      until then the default is the later moment, so no change of rate is missed.",
        },
    ]
}
