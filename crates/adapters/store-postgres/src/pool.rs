// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The connection pool, and how long anything may wait on the database.

use core::time::Duration;

use deadpool_postgres::{Manager, Pool, Runtime};
use pos_ports::{PortError, PortName};
use tokio_postgres::NoTls;

use crate::PostgresStore;
use crate::store::{pool_unavailable, unavailable};
use crate::tx::manager_config;

/// How one pool of connections behaves. The default waits for as long as the database takes, which suits a
/// command somebody is watching and a boot that must finish its schema; a server names its limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PoolSettings {
    /// The most connections it opens.
    pub connections: usize,
    /// How long a caller waits for a connection, to be free or to be opened, before it is refused.
    pub wait: Option<Duration>,
    /// How long one statement may run before PostgreSQL ends it, lock waits included.
    pub statement: Option<Duration>,
}

impl Default for PoolSettings {
    fn default() -> Self {
        Self {
            connections: 16,
            wait: None,
            statement: None,
        }
    }
}

/// The pool over `database_url`. No connection is opened until the first use.
pub(crate) fn pool(database_url: &str, settings: PoolSettings) -> Result<Pool, PortError> {
    let mut config: tokio_postgres::Config = database_url.parse().map_err(|error| {
        PortError::invalid_argument(PortName::EventStore, "invalid database connection string")
            .with_source(error)
    })?;
    if let Some(wait) = settings.wait {
        // A database whose machine is gone answers nothing at all, so a statement sent to it is given up by
        // the connection rather than by the server.
        // The wait is shared between the servers named, so that a first one that is silent leaves time for the
        // second (ADR-0389 decision 4).
        let servers = u32::try_from(config.get_hosts().len()).unwrap_or(1).max(1);
        config
            .connect_timeout(wait / servers)
            .tcp_user_timeout(wait);
    }
    if let Some(statement) = settings.statement {
        let limit = format!("-c statement_timeout={}", statement.as_millis());
        let options = match config.get_options() {
            Some(options) => format!("{options} {limit}"),
            None => limit,
        };
        config.options(options);
    }
    let manager = Manager::from_config(config, NoTls, manager_config());
    Pool::builder(manager)
        .max_size(settings.connections)
        .wait_timeout(settings.wait)
        .create_timeout(settings.wait)
        .recycle_timeout(settings.wait)
        .runtime(Runtime::Tokio1)
        .build()
        .map_err(|error| {
            PortError::internal(PortName::EventStore, "could not build the connection pool")
                .with_source(error)
        })
}

impl PostgresStore {
    /// Asks the database for one answer over a pooled connection: whether this node can serve.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if no connection or no answer came.
    pub async fn ping(&self) -> Result<(), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .simple_query("SELECT 1")
            .await
            .map_err(unavailable)?;
        Ok(())
    }
}

#[cfg(all(test, feature = "integration"))]
mod live_tests {
    use core::time::Duration;

    use pos_ports::PortError;
    use pos_proto::ErrorStatus;
    use tokio::time::{Instant, timeout};

    use super::PoolSettings;
    use crate::PostgresStore;

    /// The database under test, which the `integration` feature is only enabled with.
    fn store(settings: PoolSettings) -> Result<PostgresStore, PortError> {
        let url = std::env::var("DATABASE_URL").unwrap_or_default();
        PostgresStore::connect_with(&url, settings)
    }

    #[tokio::test]
    async fn a_statement_past_its_limit_is_ended_and_the_connection_serves_the_next() {
        let store = store(PoolSettings {
            connections: 1,
            statement: Some(Duration::from_millis(100)),
            ..PoolSettings::default()
        })
        .expect("a pool");
        let connection = store.pool.get().await.expect("connect");
        let slept = timeout(
            Duration::from_secs(5),
            connection.simple_query("SELECT pg_sleep(20)"),
        );
        assert!(slept.await.expect("ended by the server").is_err());
        drop(connection);
        store.ping().await.expect("the pool still serves");
    }

    #[tokio::test]
    async fn a_caller_past_a_busy_pool_is_refused_rather_than_kept_waiting() {
        let store = store(PoolSettings {
            connections: 1,
            wait: Some(Duration::from_millis(200)),
            ..PoolSettings::default()
        })
        .expect("a pool");
        let held = store.pool.get().await.expect("connect");
        let began = Instant::now();
        let refused = timeout(Duration::from_secs(5), store.ping())
            .await
            .expect("answers")
            .expect_err("no connection is free");
        assert_eq!(refused.status(), ErrorStatus::Unavailable);
        assert!(began.elapsed() < Duration::from_secs(2));
        drop(held);
        store.ping().await.expect("free again");
    }
}
