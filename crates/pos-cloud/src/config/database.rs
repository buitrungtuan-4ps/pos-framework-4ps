// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `[database]` in `cloud.toml`: how many PostgreSQL connections a node keeps, and how long anything may
//! wait on them. The routes and the background jobs each have their own, so a job that is busy never leaves
//! a request without a connection, and a job may take longer over a statement than a request may.

use core::time::Duration;

use serde::Deserialize;
use store_postgres::PoolSettings;

/// `[database]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DatabaseConfig {
    /// The most connections the routes use, from 1 to 500. 16 unless set.
    pub request_connections: usize,
    /// The most connections the background jobs use, from 4 to 500: one of them holds the jobs' leases. 12
    /// unless set.
    pub job_connections: usize,
    /// How long a request or a job waits for a connection before it fails, in seconds, from 1 to 300. 10
    /// unless set. A request then answers `503`.
    pub wait_secs: u64,
    /// How long one statement of a request may run, in seconds, from 1 to 3,600. 30 unless set.
    pub request_statement_secs: u64,
    /// How long one statement of a background job may run, in seconds, from 1 to 86,400. 900 unless set.
    pub job_statement_secs: u64,
}

impl Default for DatabaseConfig {
    fn default() -> Self {
        Self {
            request_connections: 16,
            job_connections: 12,
            wait_secs: 10,
            request_statement_secs: 30,
            job_statement_secs: 900,
        }
    }
}

impl DatabaseConfig {
    /// The routes' pool.
    #[must_use]
    pub fn requests(&self) -> PoolSettings {
        self.pool(self.request_connections, self.request_statement_secs)
    }

    /// The background jobs' pool.
    #[must_use]
    pub fn jobs(&self) -> PoolSettings {
        self.pool(self.job_connections, self.job_statement_secs)
    }

    fn pool(&self, connections: usize, statement_secs: u64) -> PoolSettings {
        PoolSettings {
            connections,
            wait: Some(Duration::from_secs(self.wait_secs)),
            statement: Some(Duration::from_secs(statement_secs)),
        }
    }

    /// Checks each value's range.
    ///
    /// # Errors
    ///
    /// A message naming the field, when a value is out of range.
    pub fn validate(&self) -> Result<(), String> {
        let connections = |count: usize| u64::try_from(count).unwrap_or(u64::MAX);
        for (field, value, low, high) in [
            (
                "request_connections",
                connections(self.request_connections),
                1,
                500,
            ),
            ("job_connections", connections(self.job_connections), 4, 500),
            ("wait_secs", self.wait_secs, 1, 300),
            (
                "request_statement_secs",
                self.request_statement_secs,
                1,
                3_600,
            ),
            ("job_statement_secs", self.job_statement_secs, 1, 86_400),
        ] {
            if !(low..=high).contains(&value) {
                return Err(format!(
                    "[database] {field} must be from {low} to {high}, not {value}"
                ));
            }
        }
        Ok(())
    }
}
