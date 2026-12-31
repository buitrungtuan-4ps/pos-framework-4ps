// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Commits while the standby that confirms them is gone (ADR-0389 decision 6).

use core::time::Duration;

use super::{block_on, database_url, prepared};

use store_postgres::{PoolSettings, PostgresStore};
use tokio::time::timeout;

/// Asks the whole server for a standby that does not exist, for the moment the test needs.
async fn standby_named(admin: &tokio_postgres::Client, name: &str) {
    for statement in [
        format!("ALTER SYSTEM SET synchronous_standby_names = '{name}'"),
        "SELECT pg_reload_conf()".to_owned(),
    ] {
        admin.batch_execute(&statement).await.expect("set");
    }
}

/// A commit waits for the standby without a limit. Once the standby is known to be gone, that wait ends in
/// a failure rather than a success only this disk holds, a pool of one connection serves reads again, and
/// what need not be confirmed is still written.
#[test]
fn a_commit_no_standby_confirms_fails_and_frees_its_connection() {
    block_on(async {
        let (watcher, admin) = prepared().await.expect("prepare the database");
        let one = PoolSettings {
            connections: 1,
            ..PoolSettings::default()
        };
        let store = PostgresStore::connect_with(&database_url(), one).expect("a pool");
        assert!(watcher.commits_are_confirmed().await.expect("asked"));
        admin
            .batch_execute("INSERT INTO einvoice_hold (reason) VALUES ('a write to confirm')")
            .await
            .expect("a row to delete");

        standby_named(&admin, "nobody").await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        let hold = store.einvoice_hold();
        let writing = tokio::spawn(async move { hold.release(&[]).await });
        tokio::time::sleep(Duration::from_millis(300)).await;
        let waited = !writing.is_finished();
        let confirmed = watcher.commits_are_confirmed().await;
        let limit = Duration::from_secs(5);
        let write = timeout(limit, writing).await;
        let read = timeout(limit, store.ping()).await;
        let health = store.task_health();
        let word = timeout(limit, health.record("cloud_backup", 1, "{}")).await;
        // Before anything is asserted: the setting is the server's, not this database's.
        standby_named(&admin, "").await;

        assert!(waited, "nothing confirms the commit, so it waits");
        assert!(!confirmed.expect("asked"));
        let write = write
            .expect("the wait was ended")
            .expect("it did not panic");
        assert!(write.is_err(), "a commit on one disk was called a success");
        assert!(matches!(read, Ok(Ok(()))), "a read waits for nobody");
        assert!(matches!(word, Ok(Ok(()))), "the word on health is written");
    });
}
