// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `[job_lease]` in `cloud.toml`: how often a node proves it still holds its background jobs'
//! leases, and how long it may go without before it stops them
//! ([ADR-0309](../../../../docs/adr/0309-the-clouds-background-jobs-run-on-one-node-under-a-postgresql-lease.md)).
//!
//! The cell's own deployment settings, not a tenant's: one cell runs one set of jobs for every
//! tenant it serves. Both have defaults, so a `cloud.toml` without the table runs as before.

use core::time::Duration;

use serde::Deserialize;

use crate::job_lease::LeaseTimings;

const fn default_heartbeat_secs() -> u64 {
    5
}

const fn default_lease_secs() -> u64 {
    20
}

/// The longest heartbeat or lease accepted, an hour: past that a dead node's jobs stay stopped
/// for longer than any loop's own interval, which is a mistake rather than a choice.
const LONGEST_SECS: u64 = 3_600;

/// `[job_lease]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobLeaseConfig {
    /// How often a node runs one statement on its lease connection, and tries for the leases it
    /// does not hold, in seconds. 5 unless set.
    #[serde(default = "default_heartbeat_secs")]
    pub heartbeat_secs: u64,
    /// How long a node may go without a successful heartbeat before it stops every job it runs, in
    /// seconds; also how long it waits after winning a lease before it starts the job. At least
    /// twice `heartbeat_secs`. 20 unless set. The database ends a lease connection that stays
    /// quiet for twice this.
    #[serde(default = "default_lease_secs")]
    pub lease_secs: u64,
}

impl Default for JobLeaseConfig {
    fn default() -> Self {
        Self {
            heartbeat_secs: default_heartbeat_secs(),
            lease_secs: default_lease_secs(),
        }
    }
}

impl JobLeaseConfig {
    /// Checks the two against each other.
    ///
    /// # Errors
    ///
    /// A heartbeat of zero, a lease shorter than two heartbeats, or either over an hour.
    pub fn validate(&self) -> Result<(), String> {
        if !(1..=LONGEST_SECS).contains(&self.heartbeat_secs) {
            return Err(format!(
                "[job_lease] heartbeat_secs must be from 1 to {LONGEST_SECS}, not {}",
                self.heartbeat_secs
            ));
        }
        if self.lease_secs > LONGEST_SECS || self.lease_secs < self.heartbeat_secs.saturating_mul(2)
        {
            return Err(format!(
                "[job_lease] lease_secs must be at least twice heartbeat_secs ({}) and at most \
                 {LONGEST_SECS}, not {}",
                self.heartbeat_secs.saturating_mul(2),
                self.lease_secs
            ));
        }
        Ok(())
    }

    /// The timings the lease supervisor runs on.
    #[must_use]
    pub const fn timings(&self) -> LeaseTimings {
        LeaseTimings {
            heartbeat: Duration::from_secs(self.heartbeat_secs),
            lease: Duration::from_secs(self.lease_secs),
        }
    }
}
