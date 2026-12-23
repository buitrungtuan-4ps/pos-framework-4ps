// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The register's entries for the two readings that wait on legal
//! ([ADR-0298](../../../../docs/adr/0298-the-receipts-modifier-rows-and-the-e-invoices-combo-rows-are-settings-until-legal-answers.md)):
//! whether a receipt's modifier rows stay required, and how a combo appears on an e-invoice. No
//! country seeds either, so no store changes until a value is set; a pack forbids a value once
//! legal rules.

use crate::einvoice::{EInvoiceComboRows, PublishedEInvoice};
use crate::receipt::{PublishedReceipt, ReceiptModifierRows};
use crate::wire_enum::WireEnum;

use super::{NEXT_RELEASE, STORE_WIDE, Setting, SettingShape, choices};

/// `receipt.modifier_rows` (ADR-0298 decision 1).
pub(super) fn receipt_modifier_rows_settings() -> Vec<Setting> {
    vec![Setting {
        node: PublishedReceipt::NODE,
        field: "modifier_rows",
        shape: SettingShape::Choice {
            values: choices::<ReceiptModifierRows>(),
            default: PublishedReceipt::default().modifier_rows().as_wire(),
            preset: None,
        },
        scopes: STORE_WIDE,
        since: NEXT_RELEASE,
        confirm: None,
        summary: "Whether a receipt template may leave out the modifiers under each item row where \
                  the store's country requires them. `RECEIPT_MODIFIER_ROWS_REQUIRED`, the default, \
                  keeps them wherever the country requires them, as before. \
                  `RECEIPT_MODIFIER_ROWS_OPTIONAL` lets a template turn them off there too. In a \
                  country that does not require them, a template may turn them off under either \
                  value. A value the country forbids is refused and never applies.",
    }]
}

/// `einvoice.combo_rows` (ADR-0298 decision 2).
pub(super) fn einvoice_combo_rows_settings() -> Vec<Setting> {
    vec![Setting {
        node: PublishedEInvoice::NODE,
        field: "combo_rows",
        shape: SettingShape::Choice {
            values: choices::<EInvoiceComboRows>(),
            default: PublishedEInvoice::default().combo_rows().as_wire(),
            preset: None,
        },
        scopes: STORE_WIDE,
        since: NEXT_RELEASE,
        confirm: None,
        summary: "How a combo appears as goods rows on an e-invoice. \
                  `EINVOICE_COMBO_ROWS_ONE_ROW_WHEN_RATES_MATCH`, the default, is one row at the \
                  combo's price while every part it was taxed in has one rate, and one row per rate \
                  otherwise. `EINVOICE_COMBO_ROWS_ROW_PER_COMPONENT` is one row per component, each \
                  at its share of the price and its rate. A combo taxed whole at its own rate is one \
                  row under either value. A value the country forbids is refused and never applies.",
    }]
}
