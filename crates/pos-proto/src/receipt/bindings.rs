// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The `receipt.print_bindings` setting: which committed event prints which document, where, and
//! how many times
//! ([ADR-0297](../../../../docs/adr/0297-a-print-is-bound-to-its-trigger-template-printer-and-copies.md)
//! decision 3).
//!
//! The edge holds today's prints as implicit bindings, one per pair of an event and a document
//! kind. A binding written here replaces the implicit one for its pair; the bindings of one pair
//! together are what that pair prints. A store whose node holds no binding prints exactly as before
//! (decision 4).
//!
//! [`check_print_bindings`] is the structural rule the register applies when a value is written:
//! the fixed table of pairs, the targets each kind may print at, the copies and the limits. Whether
//! a named station or printer is in the store's plan, and whether a named printer serves a station,
//! are the cloud's checks, because they need the store.

use serde::{Deserialize, Serialize};

use crate::enums::SalesChannel;
use crate::events::EventType;
use crate::ids::{DeviceId, StationId};
use crate::wire_enum;
use crate::wire_enum::{Open, WireEnum};

/// The most bindings one value holds.
pub const BINDINGS_MAX: usize = 64;

/// The most copies one binding prints.
pub const COPIES_MAX: u8 = 5;

/// The longest `binding_id`, in bytes.
pub const BINDING_ID_MAX: usize = 64;

/// The most sales channels one binding names.
pub const BINDING_CHANNELS_MAX: usize = 16;

/// The largest value the cloud writes, in bytes of its JSON.
pub const BINDINGS_BYTES_MAX: usize = 16 * 1024;

wire_enum! {
    /// A document a store prints (ADR-0297 decision 1).
    PrintDocumentKind, prefix = "PRINT_DOCUMENT_KIND";
    /// A kitchen ticket: one fired line, at a station.
    KitchenTicket = "KITCHEN_TICKET",
    /// Every line of one fire on one slip, with its stations and notes and no prices, for the pass
    /// or a runner.
    OrderCheck = "ORDER_CHECK",
    /// The bill check handed to a guest before payment (a pre-bill).
    PreBill = "PRE_BILL",
    /// The final check: a settled bill's receipt.
    Receipt = "RECEIPT",
    /// A copy of a settled bill's receipt, marked COPY.
    ReceiptCopy = "RECEIPT_COPY",
    /// The slip of a paid bill voided whole.
    VoidSlip = "VOID_SLIP",
    /// A drawer's shift report.
    ShiftReport = "SHIFT_REPORT",
    /// A delivery order's slip.
    DeliverySlip = "DELIVERY_SLIP",
    /// A custom record's slip.
    RecordSlip = "RECORD_SLIP",
}

wire_enum! {
    /// Where a bound document prints (ADR-0297 decision 3): a printer's role in the store, never a
    /// person's.
    PrintTarget, prefix = "PRINT_TARGET";
    /// The receipt printer of the till that acted, or the store's when no till acted.
    Till = "TILL",
    /// Each line's own station, failing over once to the plan's backup.
    LineStation = "LINE_STATION",
    /// The station `station_id` names, failing over once to the plan's backup.
    Station = "STATION",
    /// The printer `device_id` names, with no failover.
    Printer = "PRINTER",
}

/// The pairs of an event and a document kind a binding may name, with the targets each may print
/// at (ADR-0297 decisions 3 and 5). Guest paper never prints at a station: a station's printer is
/// the kitchen's.
const PAIRS: &[(EventType, PrintDocumentKind, &[PrintTarget])] = &[
    (
        EventType::SalesOrderLineFired,
        PrintDocumentKind::KitchenTicket,
        &[
            PrintTarget::LineStation,
            PrintTarget::Station,
            PrintTarget::Printer,
        ],
    ),
    (
        EventType::SalesOrderLineFired,
        PrintDocumentKind::OrderCheck,
        &[
            PrintTarget::Till,
            PrintTarget::Station,
            PrintTarget::Printer,
        ],
    ),
    (
        EventType::BillingCheckPrinted,
        PrintDocumentKind::PreBill,
        GUEST,
    ),
    (
        EventType::BillingBillSettled,
        PrintDocumentKind::Receipt,
        GUEST,
    ),
    (
        EventType::BillingBillVoided,
        PrintDocumentKind::VoidSlip,
        GUEST,
    ),
    (
        EventType::CashShiftClosed,
        PrintDocumentKind::ShiftReport,
        GUEST,
    ),
    (
        EventType::SalesOrderOpened,
        PrintDocumentKind::DeliverySlip,
        GUEST,
    ),
    (
        EventType::SalesOrderConfirmedByStaff,
        PrintDocumentKind::DeliverySlip,
        GUEST,
    ),
];

/// The targets paper that is not the kitchen's may print at.
const GUEST: &[PrintTarget] = &[PrintTarget::Till, PrintTarget::Printer];

/// The pairs whose print another setting already switches off, so a binding may not print none of
/// them: the receipt on settle (`printing.receipt_printed_on_settle`) and the shift report
/// (`shift.close_report`) keep their one source (ADR-0297 decision 4, ADR-0246).
const SWITCHED_ELSEWHERE: &[(EventType, PrintDocumentKind)] = &[
    (EventType::BillingBillSettled, PrintDocumentKind::Receipt),
    (EventType::CashShiftClosed, PrintDocumentKind::ShiftReport),
];

/// The targets `kind` may print at when `event` is committed, or `None` when a binding may not name
/// the pair.
#[must_use]
pub fn targets_for(event: EventType, kind: PrintDocumentKind) -> Option<&'static [PrintTarget]> {
    PAIRS
        .iter()
        .find(|(pair_event, pair_kind, _)| *pair_event == event && *pair_kind == kind)
        .map(|(_, _, targets)| *targets)
}

/// One binding: when `when` is committed, print `copies` of `document_kind` at `target`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PrintBinding {
    /// The binding's id within the value: 1 to [`BINDING_ID_MAX`] lowercase letters, digits and
    /// underscores. A printed job's id derives from it, so a retry prints once.
    pub binding_id: String,
    /// The published event type whose commit prints it, such as `sales.order_line.fired`.
    pub when: String,
    /// What it prints.
    pub document_kind: Open<PrintDocumentKind>,
    /// A named template of the document's kind, from `receipt.document_templates` (ADR-0297
    /// decision 2). Absent, or naming none the store holds for that kind: the template the store
    /// prints that kind with today. Refused for a kind this release prints no named template on
    /// ([`super::TEMPLATED_KINDS`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub template_id: Option<String>,
    /// Where it prints.
    pub target: Open<PrintTarget>,
    /// The station, for `PRINT_TARGET_STATION` and only for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub station_id: Option<StationId>,
    /// The printer, for `PRINT_TARGET_PRINTER` and only for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub device_id: Option<DeviceId>,
    /// How many it prints, 0 to [`COPIES_MAX`]; 0 prints none, which turns its pair's default off.
    pub copies: u8,
    /// The sales channels whose orders it prints for, as `SALES_CHANNEL_*` tokens. Empty: every
    /// channel.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub channels: Vec<Open<SalesChannel>>,
}

impl PrintBinding {
    /// The event it is bound to, or `None` for one this release does not know.
    #[must_use]
    pub fn event(&self) -> Option<EventType> {
        EventType::parse(&self.when)
    }

    /// Whether it prints for an order on `channel`: every channel when it names none. A channel this
    /// release does not know matches none it names.
    #[must_use]
    pub fn covers(&self, channel: SalesChannel) -> bool {
        self.channels.is_empty()
            || (channel != SalesChannel::Unspecified
                && self.channels.iter().any(|named| named.known() == channel))
    }
}

/// Why a written value is not a set of print bindings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BindingRefusal {
    /// Its shape is not a binding's: a field a binding does not have, a value of the wrong type, a
    /// token this release does not know, or an id named twice.
    #[error("it is not a list of print bindings")]
    NotABinding,
    /// It pairs an event with a document kind the table does not, or sends the document where it
    /// may not print, or names a station or printer its target does not take.
    #[error("it binds a document to an event or a printer it may not print at")]
    NotPrintable,
    /// It prints none of a document another setting switches off.
    #[error("another setting switches that document off")]
    SwitchedElsewhere,
    /// It names a template for a document kind this release prints no named template on.
    #[error("it names a template")]
    NamesATemplate,
    /// It breaks a limit: too many bindings, copies or channels, or more than
    /// [`BINDINGS_BYTES_MAX`] bytes.
    #[error("it is over the print bindings' limits")]
    OverLimit,
}

/// The fields a binding may carry. Exact on purpose: nothing a binding does not have is stored.
const BINDING_FIELDS: &[&str] = &[
    "binding_id",
    "when",
    "document_kind",
    "template_id",
    "target",
    "station_id",
    "device_id",
    "copies",
    "channels",
];

/// Checks a written `receipt.print_bindings` value and returns it read.
///
/// A list of at most [`BINDINGS_MAX`] bindings, each with only a binding's fields and a distinct
/// `binding_id`. Each pairs a known event with a known document kind the table allows, at a target
/// that kind may print at, naming a `station_id` exactly for `PRINT_TARGET_STATION` and a
/// `device_id` exactly for `PRINT_TARGET_PRINTER`, with 0 to [`COPIES_MAX`] copies (at least one
/// where another setting switches the document off), a well-formed `template_id` only for a kind in
/// [`super::TEMPLATED_KINDS`], and at most
/// [`BINDING_CHANNELS_MAX`] distinct known channels.
///
/// # Errors
///
/// [`BindingRefusal`] naming what is wrong.
pub fn check_print_bindings(
    value: &serde_json::Value,
) -> Result<Vec<PrintBinding>, BindingRefusal> {
    if serde_json::to_vec(value).map_or(usize::MAX, |bytes| bytes.len()) > BINDINGS_BYTES_MAX {
        return Err(BindingRefusal::OverLimit);
    }
    let items = value.as_array().ok_or(BindingRefusal::NotABinding)?;
    if items.len() > BINDINGS_MAX {
        return Err(BindingRefusal::OverLimit);
    }
    let fields_ok = items.iter().all(|item| {
        item.as_object().is_some_and(|object| {
            object
                .keys()
                .all(|key| BINDING_FIELDS.contains(&key.as_str()))
        })
    });
    if !fields_ok {
        return Err(BindingRefusal::NotABinding);
    }
    let bindings: Vec<PrintBinding> =
        serde_json::from_value(value.clone()).map_err(|_| BindingRefusal::NotABinding)?;
    for (index, binding) in bindings.iter().enumerate() {
        if bindings
            .iter()
            .take(index)
            .any(|earlier| earlier.binding_id == binding.binding_id)
        {
            return Err(BindingRefusal::NotABinding);
        }
        check_binding(binding)?;
    }
    Ok(bindings)
}

/// Checks one binding against the table and the limits.
fn check_binding(binding: &PrintBinding) -> Result<(), BindingRefusal> {
    if !is_binding_id(&binding.binding_id) {
        return Err(BindingRefusal::NotABinding);
    }
    let event = binding.event().ok_or(BindingRefusal::NotABinding)?;
    let kind = known(&binding.document_kind)?;
    let target = known(&binding.target)?;
    if let Some(template_id) = &binding.template_id {
        if !super::TEMPLATED_KINDS.contains(&kind) {
            return Err(BindingRefusal::NamesATemplate);
        }
        if !super::is_template_id(template_id) {
            return Err(BindingRefusal::NotABinding);
        }
    }
    if binding.copies > COPIES_MAX || binding.channels.len() > BINDING_CHANNELS_MAX {
        return Err(BindingRefusal::OverLimit);
    }
    for (index, channel) in binding.channels.iter().enumerate() {
        let channel = known(channel)?;
        if binding
            .channels
            .iter()
            .take(index)
            .any(|earlier| earlier.known() == channel)
        {
            return Err(BindingRefusal::NotABinding);
        }
    }
    let targets = targets_for(event, kind).ok_or(BindingRefusal::NotPrintable)?;
    let names_what_it_takes = binding.station_id.is_some() == (target == PrintTarget::Station)
        && binding.device_id.is_some() == (target == PrintTarget::Printer);
    if !targets.contains(&target) || !names_what_it_takes {
        return Err(BindingRefusal::NotPrintable);
    }
    if binding.copies == 0 && SWITCHED_ELSEWHERE.contains(&(event, kind)) {
        return Err(BindingRefusal::SwitchedElsewhere);
    }
    Ok(())
}

/// The known value of `token`, refusing an unknown token and `*_UNSPECIFIED`.
fn known<E: WireEnum>(token: &Open<E>) -> Result<E, BindingRefusal> {
    token.require().map_err(|_| BindingRefusal::NotABinding)
}

/// Whether `id` is 1 to [`BINDING_ID_MAX`] lowercase ASCII letters, digits and underscores.
pub(super) fn is_binding_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= BINDING_ID_MAX
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

#[cfg(test)]
mod tests;
