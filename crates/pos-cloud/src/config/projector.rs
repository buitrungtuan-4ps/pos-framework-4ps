// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `[projector]` in `cloud.toml`: how the rollup projector runs
//! ([ADR-0305](../../../../docs/adr/0305-the-rollup-is-kept-in-rows-by-day-and-by-bill-and-projected-concurrently.md)
//! decisions 3 and 4). How often it runs stays `projector_interval_secs`.
//!
//! Per deployment: a cell serves one country (ADR-0179), so a country that needs other values sets
//! them in its cell's `cloud.toml`.

use serde::Deserialize;

const fn default_concurrency() -> usize {
    8
}

const fn default_kept_days() -> u32 {
    7
}

/// How the rollup projector runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct ProjectorConfig {
    /// How many stores one pass projects at a time, from 1 to 64; 8 unless set.
    #[serde(default = "default_concurrency")]
    pub concurrency: usize,
    /// How many business days a store's settled bills and orders are kept for corrections, counted
    /// back from its newest rolled-up day, from 1 to 366; 7 unless set. A void of a bill older than
    /// this changes no figure.
    #[serde(default = "default_kept_days")]
    pub kept_days: u32,
}

impl Default for ProjectorConfig {
    fn default() -> Self {
        Self {
            concurrency: default_concurrency(),
            kept_days: default_kept_days(),
        }
    }
}

impl ProjectorConfig {
    /// Checks each value's range.
    ///
    /// # Errors
    ///
    /// A message naming the field, when a value is out of range.
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=64).contains(&self.concurrency) {
            return Err(format!(
                "projector.concurrency must be from 1 to 64, not {}",
                self.concurrency
            ));
        }
        if !(1..=366).contains(&self.kept_days) {
            return Err(format!(
                "projector.kept_days must be from 1 to 366, not {}",
                self.kept_days
            ));
        }
        Ok(())
    }
}
