// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Two nodes' lease supervisors against one real PostgreSQL
//! ([ADR-0309](../../../docs/adr/0309-the-clouds-background-jobs-run-on-one-node-under-a-postgresql-lease.md)):
//! each job runs on one of them, never both, and the other takes over when the leader dies or
//! shuts down.
//!
//! Gated behind the `integration` feature, with the database the `store-postgres` suite uses:
//!
//! ```text
//! DATABASE_URL="host=localhost port=5432 user=pos password=pos dbname=poscloud" \
//!     cargo test -p pos-cloud --features integration --test job_lease_store_postgres
//! ```
//!
//! Every job name carries this run's process id, so the run takes no lease a running cloud or an
//! earlier run holds.

#![cfg(feature = "integration")]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use pos_cloud::job_lease::{self, LeaseTimings, LeasedJob, PostgresLeases};
use store_postgres::PostgresStore;

/// The shortest whole-second timings: the PostgreSQL session settings are in seconds.
const TIMINGS: LeaseTimings = LeaseTimings {
    heartbeat: Duration::from_secs(1),
    lease: Duration::from_secs(2),
};

/// How many copies of a job run now, the most ever at once, and how many times it started.
#[derive(Default)]
struct Probe {
    active: AtomicUsize,
    most: AtomicUsize,
    starts: AtomicUsize,
}

struct Running(Arc<Probe>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Probe {
    fn read(&self) -> (usize, usize, usize) {
        (
            self.active.load(Ordering::SeqCst),
            self.most.load(Ordering::SeqCst),
            self.starts.load(Ordering::SeqCst),
        )
    }
}

fn job(name: &'static str, probe: &Arc<Probe>) -> LeasedJob {
    let probe = Arc::clone(probe);
    LeasedJob::new(name, move || {
        let probe = Arc::clone(&probe);
        Box::pin(async move {
            let now = probe.active.fetch_add(1, Ordering::SeqCst) + 1;
            probe.most.fetch_max(now, Ordering::SeqCst);
            probe.starts.fetch_add(1, Ordering::SeqCst);
            let _running = Running(probe);
            core::future::pending::<()>().await;
        })
    })
}

fn unique(name: &str) -> &'static str {
    Box::leak(format!("{name}-test-{}", std::process::id()).into_boxed_str())
}

fn node(
    store: &PostgresStore,
    jobs: Vec<LeasedJob>,
) -> (
    tokio::task::JoinHandle<()>,
    tokio::sync::oneshot::Sender<()>,
) {
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let task = tokio::spawn(job_lease::run(
        PostgresLeases::new(store.job_leases(), TIMINGS),
        TIMINGS,
        jobs,
        async {
            let _ = stopped.await;
        },
    ));
    (task, stop)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_nodes_run_each_job_once_and_hand_it_over_when_the_leader_goes() {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL names the test database");
    let store = PostgresStore::connect(&url).expect("connect");
    let (projector, webhooks) = (Arc::new(Probe::default()), Arc::new(Probe::default()));
    let (projector_name, webhooks_name) = (unique("projector"), unique("webhooks"));
    let jobs = || {
        vec![
            job(projector_name, &projector),
            job(webhooks_name, &webhooks),
        ]
    };

    // The first node wins both leases and starts each job one lease later.
    let (first, _first_stop) = node(&store, jobs());
    tokio::time::sleep(Duration::from_secs(4)).await;
    let (second, second_stop) = node(&store, jobs());
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert_eq!(projector.read(), (1, 1, 1), "one node runs the projector");
    assert_eq!(webhooks.read(), (1, 1, 1), "one node runs the webhooks");

    // The leader dies: its task is aborted and its connection closes, as a crash closes it.
    first.abort();
    let _ = first.await;
    // Its jobs are tasks of their own: the runtime ends them just after, on whichever thread has them.
    // Long before the lease is over, which is what keeps two nodes from running one job.
    let ended = tokio::time::timeout(TIMINGS.heartbeat, async {
        while projector.read().0 + webhooks.read().0 > 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    });
    assert!(ended.await.is_ok(), "the dead node runs nothing");
    // The second node wins at its next heartbeat and starts one lease later.
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(
        projector.read(),
        (1, 1, 2),
        "the second node took the projector over"
    );
    assert_eq!(webhooks.read(), (1, 1, 2), "and the webhooks");

    // A third node joins, then the second shuts down cleanly: the third takes over.
    let (third, third_stop) = node(&store, jobs());
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(
        projector.read(),
        (1, 1, 2),
        "the third waits while the second leads"
    );
    let _ = second_stop.send(());
    second.await.expect("the second node stops cleanly");
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(
        projector.read(),
        (1, 1, 3),
        "never two at once, and the third leads"
    );
    assert_eq!(webhooks.read(), (1, 1, 3));

    let _ = third_stop.send(());
    third.await.expect("the third node stops cleanly");
    assert_eq!(projector.read().0, 0);
}
