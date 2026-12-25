// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Job leases and the boot lock: session advisory locks on connections of their own (ADR-0309).
//! Each case uses keys of its own, so it reads nothing another case or a running cloud holds.

use core::time::Duration;

use store_postgres::{LeaseSessionTimings, PostgresStore};

use super::{admin, block_on, database_url};

const TIMINGS: LeaseSessionTimings = LeaseSessionTimings {
    heartbeat_secs: 1,
    lease_secs: 5,
};

fn store() -> PostgresStore {
    PostgresStore::connect(&database_url()).expect("connect")
}

/// One session holds a key; another cannot take it until the first gives it back or closes.
#[test]
fn a_key_is_held_by_one_session_until_it_is_released_or_closed() {
    block_on(async {
        let leases = store().job_leases();
        let first = leases.open(TIMINGS).await.expect("open the first session");
        let second = leases.open(TIMINGS).await.expect("open the second session");
        let key = "test.job_leases/held";

        assert!(first.try_acquire(key).await.expect("ask"), "the first wins");
        assert!(
            !second.try_acquire(key).await.expect("ask"),
            "the second does not"
        );
        first
            .heartbeat()
            .await
            .expect("the holder's session is alive");

        assert!(
            first.release(key).await.expect("release"),
            "it held the key"
        );
        assert!(
            second.try_acquire(key).await.expect("ask"),
            "released: the second wins"
        );

        drop(second);
        // The close reaches the server asynchronously; the key is free within moments.
        let mut freed = false;
        for _ in 0..50 {
            if first.try_acquire(key).await.expect("ask") {
                freed = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(freed, "a closed session frees its keys");
    });
}

/// A session the server ends (a failed node, or an operator) frees its keys, and its holder learns
/// at its next heartbeat.
#[test]
fn an_ended_session_frees_its_keys_and_fails_its_heartbeat() {
    block_on(async {
        let leases = store().job_leases();
        let holder = leases.open(TIMINGS).await.expect("open");
        let other = leases.open(TIMINGS).await.expect("open");
        let key = "test.job_leases/ended";
        assert!(holder.try_acquire(key).await.expect("ask"));
        let pid = holder.backend_pid().await.expect("pid");

        let admin = admin().await.expect("admin connection");
        admin
            .execute("SELECT pg_terminate_backend($1)", &[&pid])
            .await
            .expect("end the holder's session");

        assert!(holder.heartbeat().await.is_err(), "the holder learns");
        assert!(
            other.try_acquire(key).await.expect("ask"),
            "the key is free"
        );
    });
}

/// The server ends a lease session that stays quiet for twice its lease.
#[test]
fn a_quiet_session_is_ended_by_the_server_after_twice_its_lease() {
    block_on(async {
        let leases = store().job_leases();
        let quick = LeaseSessionTimings {
            heartbeat_secs: 1,
            lease_secs: 1,
        };
        let quiet = leases.open(quick).await.expect("open");
        let other = leases.open(TIMINGS).await.expect("open");
        let key = "test.job_leases/quiet";
        assert!(quiet.try_acquire(key).await.expect("ask"));

        tokio::time::sleep(Duration::from_millis(3_000)).await;

        assert!(quiet.heartbeat().await.is_err(), "the server ended it");
        assert!(
            other.try_acquire(key).await.expect("ask"),
            "and freed its key"
        );
    });
}

/// A second boot waits for the first one's lock.
#[test]
fn a_second_boot_waits_for_the_first() {
    block_on(async {
        let leases = store().job_leases();
        let first = leases.hold_boot_lock().await.expect("the first boot locks");
        let waiting =
            tokio::time::timeout(Duration::from_millis(300), leases.hold_boot_lock()).await;
        assert!(
            waiting.is_err(),
            "the second boot waits while the first holds the lock"
        );

        drop(first);
        let second = tokio::time::timeout(Duration::from_secs(5), leases.hold_boot_lock())
            .await
            .expect("the second boot goes once the first is done")
            .expect("locks");
        drop(second);
    });
}
