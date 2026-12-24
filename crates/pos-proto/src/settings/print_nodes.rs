// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The register's entry for the print bindings
//! ([ADR-0297](../../../../docs/adr/0297-a-print-is-bound-to-its-trigger-template-printer-and-copies.md)
//! decision 3): which committed event prints which document, where, and how many times. Its
//! default is no binding, which prints every document as before. Beside it, the named templates a
//! binding may point at (decision 2).

use crate::receipt::PublishedReceipt;

use super::{NEXT_RELEASE, STORE_WIDE, Setting, SettingShape};

/// `receipt.print_bindings` (ADR-0297 decision 3).
pub(super) fn print_binding_settings() -> Vec<Setting> {
    vec![Setting {
        node: PublishedReceipt::NODE,
        field: "print_bindings",
        shape: SettingShape::PrintBindings,
        scopes: STORE_WIDE,
        since: NEXT_RELEASE,
        confirm: None,
        summary: "Which committed event prints which document, where and how many times: each \
                  binding names the event (`sales.order_line.fired`, `billing.check.printed`, \
                  `billing.bill.settled`, `billing.bill.voided`, `cash.shift.closed`, \
                  `sales.order.opened`, `sales.order.confirmed_by_staff`), a \
                  `PRINT_DOCUMENT_KIND_*` that event prints, a `PRINT_TARGET_*` (the till's \
                  receipt printer, each line's station, a named station or a named printer; never \
                  a station for guest paper), 0 to 5 copies and, optionally, the sales channels it \
                  prints for. The bindings of one event and document replace what the store \
                  prints for that pair today; every other pair, and a store with no binding, \
                  prints as before. Turning the receipt on settle or the shift report off stays \
                  with `printing.receipt_printed_on_settle` and `shift.close_report`. Written \
                  only by someone holding `console.print_bindings.manage`.",
    }]
}

/// `receipt.document_templates` (ADR-0297 decision 2).
pub(super) fn document_template_settings() -> Vec<Setting> {
    vec![Setting {
        node: PublishedReceipt::NODE,
        field: "document_templates",
        shape: SettingShape::DocumentTemplates,
        scopes: STORE_WIDE,
        since: NEXT_RELEASE,
        confirm: None,
        summary: "Named templates a print binding can point at by `template_id`: each names \
                      the `PRINT_DOCUMENT_KIND_*` it is for and what prints above and below that \
                      document's body, as translation keys of the tenant's grid, every one with an \
                      `en` value. This release prints named templates on kitchen tickets only, with \
                      at most 4 header and 4 footer keys. A binding that names no template, or one \
                      the store does not hold for its kind, prints as before; a store with none \
                      prints as before. Written only by someone holding \
                      `console.print_templates.manage`.",
    }]
}
