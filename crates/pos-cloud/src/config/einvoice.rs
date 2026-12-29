// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `[einvoice]` in `cloud.toml`: how the cloud submits e-invoices
//! ([ADR-0241](../../../../docs/adr/0241-the-cloud-submits-each-issued-invoice-from-the-log-and-keeps-its-state.md)
//! amendment 4).

use serde::Deserialize;

/// Invoices of one connection submitted at once when the config does not say.
const fn default_submissions_at_once() -> usize {
    8
}

/// How the cloud submits e-invoices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct EInvoiceConfig {
    /// How many invoices of one e-invoice connection are submitted at the same time, from 1 to 64; 8
    /// unless set. Lower it for a provider that limits how fast it may be asked.
    #[serde(default = "default_submissions_at_once")]
    pub submissions_at_once: usize,
}

impl Default for EInvoiceConfig {
    fn default() -> Self {
        Self {
            submissions_at_once: default_submissions_at_once(),
        }
    }
}

impl EInvoiceConfig {
    /// Checks the value's range.
    ///
    /// # Errors
    ///
    /// A message naming the field, when it is out of range.
    pub fn validate(&self) -> Result<(), String> {
        if (1..=64).contains(&self.submissions_at_once) {
            return Ok(());
        }
        Err(format!(
            "einvoice.submissions_at_once must be from 1 to 64, not {}",
            self.submissions_at_once
        ))
    }
}
