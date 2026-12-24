// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The print plan: what one committed event prints of one document, where, and how many times
//! ([ADR-0297](../../../../docs/adr/0297-a-print-is-bound-to-its-trigger-template-printer-and-copies.md)
//! decisions 3, 4 and 7).
//!
//! Today's print is the implicit binding of its pair. The store's `receipt.print_bindings` that
//! name the pair and cover the order's channel replace it; when none does, today's print is the
//! plan, so a store with no binding prints exactly as before. A pair that printed nothing before
//! bindings existed, such as a fire's order check, plans nothing until a binding names it. A binding
//! with a token this release does not know is skipped, as is one its pair's table entry does not
//! take. A binding's named template (decision 2) travels with its print, for the document to look up
//! in the store's `receipt.document_templates`.

use pos_proto::enums::SalesChannel;
use pos_proto::events::EventType;
use pos_proto::ids::{DeviceId, EventId, StationId};
use pos_proto::receipt::{PrintBinding, PrintDocumentKind, PrintTarget, targets_for};
use pos_proto::ulid::Ulid;

/// Where one planned print goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlannedTarget {
    /// Where the document printed before bindings existed.
    Default,
    /// The till's receipt printer, or the store's when no till acted.
    Till,
    /// Each line's own station, failing over once to the plan's backup.
    LineStation,
    /// This station, failing over once to the plan's backup.
    Station(StationId),
    /// This printer, with no failover.
    Printer(DeviceId),
}

/// One print of the plan: where, how many copies, with which named template, and the binding it
/// comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedPrint {
    /// The binding, or `None` for today's print.
    pub binding_id: Option<String>,
    /// The named template the binding prints with, or `None` for the kind's own.
    pub template_id: Option<String>,
    /// Where it prints.
    pub target: PlannedTarget,
    /// How many copies; 0 prints none.
    pub copies: u8,
}

impl PlannedPrint {
    /// Today's print: one copy where the document always printed.
    #[must_use]
    pub const fn default_print() -> Self {
        Self {
            binding_id: None,
            template_id: None,
            target: PlannedTarget::Default,
            copies: 1,
        }
    }

    /// The job id of copy `copy` (counted from 1): `base` itself for today's print's first copy,
    /// so a retry deduplicates exactly as before; otherwise an id derived from `base`, the binding
    /// and the copy, the same on every retry of the same event.
    #[must_use]
    pub fn job_id(&self, base: EventId, copy: u8) -> EventId {
        if self.binding_id.is_none() && copy == 1 {
            return base;
        }
        let ulid = base.as_ulid();
        let mut hash = FNV_OFFSET;
        for byte in self
            .binding_id
            .as_deref()
            .unwrap_or("")
            .bytes()
            .chain([0, copy])
        {
            hash ^= u128::from(byte);
            hash = hash.wrapping_mul(FNV_PRIME);
        }
        let randomness = (ulid.to_u128() ^ hash) & RANDOMNESS_MASK;
        EventId::new(Ulid::from_parts(ulid.timestamp_ms(), randomness))
    }
}

/// FNV-1a over 128 bits: a fixed, dependency-free mix, not a security boundary.
const FNV_OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
const FNV_PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
/// The 80 random bits of a ULID.
const RANDOMNESS_MASK: u128 = (1 << 80) - 1;

/// What `event` prints of `kind` for an order on `channel`, given the store's `bindings`.
#[must_use]
pub fn plan(
    bindings: &[PrintBinding],
    event: EventType,
    kind: PrintDocumentKind,
    channel: SalesChannel,
) -> Vec<PlannedPrint> {
    let Some(allowed) = targets_for(event, kind) else {
        return vec![PlannedPrint::default_print()];
    };
    let bound: Vec<PlannedPrint> = bindings
        .iter()
        .filter(|binding| {
            binding.event() == Some(event)
                && binding.document_kind.require().ok() == Some(kind)
                && binding.covers(channel)
        })
        .filter_map(|binding| planned(binding, allowed))
        .collect();
    if bound.is_empty() {
        default_plan(event, kind)
    } else {
        bound
    }
}

/// What `event` printed of `kind` before bindings existed: one copy where it always printed, or
/// nothing for a document that is new with bindings.
fn default_plan(event: EventType, kind: PrintDocumentKind) -> Vec<PlannedPrint> {
    if PRINTS_NOTHING_BY_DEFAULT.contains(&(event, kind)) {
        Vec::new()
    } else {
        vec![PlannedPrint::default_print()]
    }
}

/// The pairs no store printed before bindings existed, so a store with no binding still prints none.
const PRINTS_NOTHING_BY_DEFAULT: &[(EventType, PrintDocumentKind)] = &[(
    EventType::SalesOrderLineFired,
    PrintDocumentKind::OrderCheck,
)];

/// `binding` as a planned print, or `None` for a target this release or its pair does not take.
fn planned(binding: &PrintBinding, allowed: &[PrintTarget]) -> Option<PlannedPrint> {
    let target = binding
        .target
        .require()
        .ok()
        .filter(|target| allowed.contains(target))?;
    let target = match target {
        PrintTarget::Unspecified => return None,
        PrintTarget::Till => PlannedTarget::Till,
        PrintTarget::LineStation => PlannedTarget::LineStation,
        PrintTarget::Station => PlannedTarget::Station(binding.station_id?),
        PrintTarget::Printer => PlannedTarget::Printer(binding.device_id?),
    };
    Some(PlannedPrint {
        binding_id: Some(binding.binding_id.clone()),
        template_id: binding.template_id.clone(),
        target,
        copies: binding.copies.min(pos_proto::receipt::COPIES_MAX),
    })
}
