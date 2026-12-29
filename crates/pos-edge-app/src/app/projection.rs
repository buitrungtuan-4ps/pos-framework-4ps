// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The in-memory projection ([`super::Projection`]): what it records of tables and orders, lines,
//! bills and shifts as events fold into it, rebuilding it from the log at boot, and the snapshots
//! and bill inputs the commands read from it.

mod bills;
mod channels;
mod checks;
mod custom;
mod fold;
mod forget;
mod invoices;
mod lines;
mod orders;
mod paid;
mod recalls;
mod shifts;
mod snapshots;
mod tabs;

pub(in crate::app) use checks::CheckMark;
pub(in crate::app) use custom::{CustomData, HeldValues};
pub(in crate::app) use invoices::Invoices;
pub(in crate::app) use recalls::RecallWindow;

// The unit tests name these as `super::`, as they did beside them in `app/mod.rs`.
#[cfg(test)]
use super::{OrderLineId, Projection};
#[cfg(test)]
mod shared_day;
#[cfg(test)]
mod tests;
