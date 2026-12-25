// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The register's entries for a discount entered as a rate
//! ([ADR-0314](../../../../docs/adr/0314-a-discount-may-be-entered-as-a-rate-and-is-applied-as-an-amount.md)),
//! apart from `nodes.rs`, which is at its size limit.

use crate::billing::{DiscountEntry, DiscountRounding, PublishedBilling};
use crate::wire_enum::WireEnum;

use super::{NEXT_RELEASE, STORE_WIDE, Setting, SettingShape, choices};

/// The `billing` node's discount entry and its rounding (ADR-0314 decisions 4 and 5).
pub(super) fn discount_settings() -> Vec<Setting> {
    vec![
        Setting {
            node: PublishedBilling::NODE,
            field: "discount_entry",
            shape: SettingShape::Choice {
                values: choices::<DiscountEntry>(),
                default: PublishedBilling::default().discount_entry().as_wire(),
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "Which ways the till offers to enter a discount. \
                      `DISCOUNT_ENTRY_AMOUNT_AND_RATE`, the default, offers an amount or a \
                      percentage, as the person chooses; `DISCOUNT_ENTRY_AMOUNT` an amount only; \
                      `DISCOUNT_ENTRY_RATE` a percentage only. The store refuses the other form.",
        },
        Setting {
            node: PublishedBilling::NODE,
            field: "discount_rate_rounding",
            shape: SettingShape::Choice {
                values: choices::<DiscountRounding>(),
                default: PublishedBilling::default()
                    .discount_rate_rounding()
                    .as_wire(),
                // No country pack seeds a value: none has asked for its own rule (ADR-0314
                // decision 4). A pack may, through `setting_defaults`.
                preset: None,
            },
            scopes: STORE_WIDE,
            since: NEXT_RELEASE,
            confirm: None,
            summary: "How a discount entered as a percentage rounds to the currency's smallest \
                      unit, once, when it is applied: the percentage of what is left to discount \
                      on the bill. `DISCOUNT_ROUNDING_HALF_UP`, the default, rounds half a unit or \
                      more up. `DISCOUNT_ROUNDING_DOWN` drops the fraction, so the store never gives \
                      more than the exact figure. `DISCOUNT_ROUNDING_UP` rounds any fraction up, so \
                      the guest never gets less. `DISCOUNT_ROUNDING_HALF_EVEN` rounds a half to the \
                      even unit. The amount is then checked against the person's limit like any \
                      other discount.",
        },
    ]
}
