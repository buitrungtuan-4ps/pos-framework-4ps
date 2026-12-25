// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Session advisory locks on a connection of their own: the lease a `pos_cloud` node holds for each
//! background job it runs, and the lock its boot holds while it migrates
//! ([ADR-0309](../../../../docs/adr/0309-the-clouds-background-jobs-run-on-one-node-under-a-postgresql-lease.md)).
//!
//! A session lock belongs to the connection that took it, so these never use a pooled connection
//! that goes back to the pool: each takes one out of the pool for good ([`Object::take`]), and
//! dropping it closes the socket, which ends the session and frees every lock it held. Keys are
//! text, hashed by the server (`hashtextextended(key, 0)`), so a key needs no registry of numbers.

use deadpool_postgres::{ClientWrapper, Object, Pool};

use pos_ports::PortError;

use crate::store::{pool_unavailable, unavailable};

/// How a lease connection asks the server to end it once it goes quiet, in whole seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeaseSessionTimings {
    /// How often the holder runs a statement on the connection.
    pub heartbeat_secs: u64,
    /// How long the holder goes without a successful statement before it stops its jobs.
    pub lease_secs: u64,
}

/// Opens lease connections over a shared pool. Built by
/// [`PostgresStore::job_leases`](crate::PostgresStore::job_leases).
#[derive(Clone, Debug)]
pub struct PostgresJobLeases {
    pool: Pool,
}

impl PostgresJobLeases {
    pub(crate) fn new(pool: Pool) -> Self {
        Self { pool }
    }

    /// Opens a connection that holds job leases. The server is told to end it after twice the
    /// lease of silence (`idle_session_timeout`), and to probe a quiet peer from one lease on (TCP
    /// keepalives, where the connection is TCP), so a holder that has lost the database has always
    /// stopped its jobs before the server frees its keys.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn open(&self, timings: LeaseSessionTimings) -> Result<JobLeaseSession, PortError> {
        let client = Object::take(self.pool.get().await.map_err(pool_unavailable)?);
        let idle_ms = timings.lease_secs.saturating_mul(2_000);
        let settings = format!(
            "SET application_name = 'pos_cloud job lease'; \
             SET idle_session_timeout = {idle_ms}; \
             SET tcp_keepalives_idle = {}; \
             SET tcp_keepalives_interval = {}; \
             SET tcp_keepalives_count = 3",
            timings.lease_secs.max(1),
            timings.heartbeat_secs.max(1),
        );
        client.batch_execute(&settings).await.map_err(unavailable)?;
        Ok(JobLeaseSession { client })
    }

    /// Waits for the boot lock (`pos_cloud.boot`) and holds it until the returned guard is dropped,
    /// so two nodes starting together migrate one after the other.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn hold_boot_lock(&self) -> Result<BootLock, PortError> {
        let client = Object::take(self.pool.get().await.map_err(pool_unavailable)?);
        client
            .execute(
                "SELECT pg_advisory_lock(hashtextextended($1, 0))",
                &[&BOOT_LOCK_KEY],
            )
            .await
            .map_err(unavailable)?;
        Ok(BootLock { _client: client })
    }
}

/// The key the boot holds while it migrates.
const BOOT_LOCK_KEY: &str = "pos_cloud.boot";

/// The boot lock, released when this is dropped (the connection closes with it).
#[derive(Debug)]
pub struct BootLock {
    _client: ClientWrapper,
}

/// A connection that holds job leases. Dropping it closes the connection and frees every lease.
#[derive(Debug)]
pub struct JobLeaseSession {
    client: ClientWrapper,
}

impl JobLeaseSession {
    /// Takes the lease `key` if no other session holds it. Answers whether this session holds it
    /// now; asking again for a key it holds answers `true` (and stacks, so [`Self::release`] once
    /// per `true`).
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the statement fails.
    pub async fn try_acquire(&self, key: &str) -> Result<bool, PortError> {
        let row = self
            .client
            .query_one(
                "SELECT pg_try_advisory_lock(hashtextextended($1, 0))",
                &[&key],
            )
            .await
            .map_err(unavailable)?;
        row.try_get(0).map_err(unavailable)
    }

    /// Gives the lease `key` back. Answers whether this session held it.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the statement fails.
    pub async fn release(&self, key: &str) -> Result<bool, PortError> {
        let row = self
            .client
            .query_one(
                "SELECT pg_advisory_unlock(hashtextextended($1, 0))",
                &[&key],
            )
            .await
            .map_err(unavailable)?;
        row.try_get(0).map_err(unavailable)
    }

    /// Runs one statement on the connection, which proves the session (and so every lease it holds)
    /// is still the server's.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the statement fails or the connection is closed.
    pub async fn heartbeat(&self) -> Result<(), PortError> {
        self.client
            .simple_query("SELECT 1")
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    /// The server's process id for this session, so a test can end it as a failed node would.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the statement fails.
    pub async fn backend_pid(&self) -> Result<i32, PortError> {
        let row = self
            .client
            .query_one("SELECT pg_backend_pid()", &[])
            .await
            .map_err(unavailable)?;
        row.try_get(0).map_err(unavailable)
    }
}
