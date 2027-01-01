// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Dashboards answered from **materialised** rollups
//! ([ADR-0036](../../../../docs/adr/0036-materialised-rollups.md)): [`rollup`], the single fold
//! from events to per-trading-day figures, and [`projection`], which folds each new event once and
//! answers from the stored rollup with no log scan. `pos-cloud`'s projector runs [`project`] for
//! every store.

pub mod channels;
pub mod check;
pub mod drops;
pub mod floats;
pub mod from_log;
pub mod handovers;
pub mod held_voids;
pub mod mix;
pub mod projection;
pub mod rollup;
pub mod rows;
pub mod sold;
pub mod tenders;
pub mod vendors;
pub mod voids;

pub use projection::{
    ProjectReport, RollupError, RollupStore, StoredRollups, WholeRollup, admitted_devices,
    dashboard, project, revenue, vendor_days, xz_report,
};
pub use rollup::RollupWindow;
