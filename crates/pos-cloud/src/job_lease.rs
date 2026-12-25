// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The background jobs that must run on one node at a time, and the lease that decides which
//! ([ADR-0309](../../../docs/adr/0309-the-clouds-background-jobs-run-on-one-node-under-a-postgresql-lease.md)).
//!
//! Every `pos_cloud` node runs [`run`] once, with the same list of [`LeasedJob`]s. It opens one
//! lease session, and on each heartbeat it proves the session is alive and tries to take the lease
//! of each job it does not run. A node that wins a lease waits one whole lease before it starts the
//! job: whichever node held it before and lost its session without knowing has stopped by then,
//! because a node that cannot prove its session for one lease stops every job it runs. A job that
//! ends on its own gives its lease back, and a node that shuts down stops its jobs and closes its
//! session, which frees its leases at once.
//!
//! The session is a seam ([`LeaseSource`], [`LeaseSession`]) so the rules are tested here against an
//! in-memory fake and in `tests/job_lease_store_postgres.rs` against PostgreSQL.

use core::future::Future;
use core::pin::{Pin, pin};
use core::time::Duration;

use pos_ports::PortError;
use tokio::task::JoinHandle;
use tokio::time::Instant;

/// A future a job runs as; it should end when the process shuts down, and may end sooner.
pub type JobFuture = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

/// One job that runs on one node at a time.
pub struct LeasedJob {
    name: &'static str,
    start: Box<dyn Fn() -> JobFuture + Send + Sync>,
}

impl LeasedJob {
    /// A job named `name` (its lease key is `pos_cloud.job/<name>`), started by calling `start`
    /// each time this node takes its lease.
    pub fn new(name: &'static str, start: impl Fn() -> JobFuture + Send + Sync + 'static) -> Self {
        Self {
            name,
            start: Box::new(start),
        }
    }

    /// The job's name, as its lease key and the log name it.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.name
    }

    fn key(&self) -> String {
        format!("pos_cloud.job/{}", self.name)
    }
}

impl core::fmt::Debug for LeasedJob {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_struct("LeasedJob")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// How often a node proves its session, and how long it may go without before it stops its jobs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeaseTimings {
    /// How often the session runs a statement, and how long one may take.
    pub heartbeat: Duration,
    /// How long without a successful heartbeat before every job stops; also how long a node waits
    /// after winning a lease before it starts the job.
    pub lease: Duration,
}

/// A database session that holds leases.
pub trait LeaseSession: Send + Sync {
    /// Takes `key` if no other session holds it; answers whether this one holds it now.
    fn try_acquire(&self, key: &str) -> impl Future<Output = Result<bool, PortError>> + Send;
    /// Gives `key` back.
    fn release(&self, key: &str) -> impl Future<Output = Result<(), PortError>> + Send;
    /// Proves the session, and so every lease it holds, is still the server's.
    fn heartbeat(&self) -> impl Future<Output = Result<(), PortError>> + Send;
}

/// Where lease sessions come from: one is open at a time per node.
pub trait LeaseSource: Send + Sync {
    /// The session type.
    type Session: LeaseSession;
    /// Opens a new session.
    fn open(&self) -> impl Future<Output = Result<Self::Session, PortError>> + Send;
}

/// The PostgreSQL lease source: session advisory locks on a connection of its own.
#[derive(Debug, Clone)]
pub struct PostgresLeases {
    leases: store_postgres::PostgresJobLeases,
    timings: store_postgres::LeaseSessionTimings,
}

impl PostgresLeases {
    /// Lease sessions over `leases`, which the server ends after twice `timings.lease` of silence.
    #[must_use]
    pub fn new(leases: store_postgres::PostgresJobLeases, timings: LeaseTimings) -> Self {
        Self {
            leases,
            timings: store_postgres::LeaseSessionTimings {
                heartbeat_secs: timings.heartbeat.as_secs(),
                lease_secs: timings.lease.as_secs(),
            },
        }
    }
}

impl LeaseSource for PostgresLeases {
    type Session = store_postgres::JobLeaseSession;

    async fn open(&self) -> Result<Self::Session, PortError> {
        self.leases.open(self.timings).await
    }
}

impl LeaseSession for store_postgres::JobLeaseSession {
    async fn try_acquire(&self, key: &str) -> Result<bool, PortError> {
        Self::try_acquire(self, key).await
    }

    async fn release(&self, key: &str) -> Result<(), PortError> {
        Self::release(self, key).await.map(|_held| ())
    }

    async fn heartbeat(&self) -> Result<(), PortError> {
        Self::heartbeat(self).await
    }
}

/// A job's state on this node.
enum Slot {
    /// Another node runs it, or nobody does yet.
    Idle,
    /// This node holds its lease since the instant, and starts it once a lease has passed.
    Won(Instant),
    /// This node runs it.
    Running(AbortOnDrop),
}

/// A running job's task, aborted when dropped, so a supervisor that is itself aborted takes its
/// jobs down with it.
struct AbortOnDrop(Option<JoinHandle<()>>);

impl AbortOnDrop {
    fn spawn(job: JobFuture) -> Self {
        Self(Some(tokio::spawn(job)))
    }

    fn is_finished(&self) -> bool {
        self.0.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Aborts the task and waits until it has ended.
    async fn stop(mut self) {
        if let Some(task) = self.0.take() {
            task.abort();
            let _ = task.await;
        }
    }
}

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        if let Some(task) = self.0.take() {
            task.abort();
        }
    }
}

/// Holds the jobs' leases and runs each job this node leads, until `shutdown`.
///
/// It never returns early: a session that cannot be opened is retried every heartbeat, and a
/// session that is lost is replaced, its jobs stopped first.
pub async fn run<S: LeaseSource>(
    source: S,
    timings: LeaseTimings,
    jobs: Vec<LeasedJob>,
    shutdown: impl Future<Output = ()>,
) {
    let mut shutdown = pin!(shutdown);
    loop {
        let opened = tokio::select! {
            opened = source.open() => opened,
            () = &mut shutdown => return,
        };
        let session = match opened {
            Ok(session) => session,
            Err(error) => {
                tracing::warn!(%error, "could not open the job lease session; retrying");
                tokio::select! {
                    () = tokio::time::sleep(timings.heartbeat) => continue,
                    () = &mut shutdown => return,
                }
            }
        };
        if hold(&session, timings, &jobs, &mut shutdown).await == Held::ShutDown {
            return;
        }
    }
}

/// How a session's hold ended.
#[derive(Debug, PartialEq, Eq)]
enum Held {
    /// The session was lost and every job stopped; open another.
    Lost,
    /// The process is shutting down and every job stopped.
    ShutDown,
}

/// Runs the heartbeat loop on one session until it is lost or the process shuts down.
async fn hold<L: LeaseSession>(
    session: &L,
    timings: LeaseTimings,
    jobs: &[LeasedJob],
    shutdown: &mut Pin<&mut impl Future<Output = ()>>,
) -> Held {
    let mut slots: Vec<Slot> = jobs.iter().map(|_| Slot::Idle).collect();
    let mut proven = Instant::now();
    let mut ticks = tokio::time::interval(timings.heartbeat);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = ticks.tick() => {}
            () = shutdown.as_mut() => {
                stop_all(jobs, &mut slots).await;
                return Held::ShutDown;
            }
        }
        match tokio::time::timeout(timings.heartbeat, session.heartbeat()).await {
            Ok(Ok(())) => proven = Instant::now(),
            // An answered failure means the session is gone or broken: the server may already have
            // freed its leases, so stop now rather than at the end of the lease.
            Ok(Err(error)) => {
                tracing::warn!(%error, "the job lease session failed; stopping its jobs");
                stop_all(jobs, &mut slots).await;
                return Held::Lost;
            }
            Err(_elapsed) => tracing::warn!("the job lease heartbeat timed out"),
        }
        if proven.elapsed() >= timings.lease {
            tracing::warn!(
                lease_secs = timings.lease.as_secs(),
                "no job lease heartbeat for a whole lease; stopping this node's jobs"
            );
            stop_all(jobs, &mut slots).await;
            return Held::Lost;
        }
        if proven.elapsed() < timings.heartbeat.saturating_mul(2) {
            tend(session, timings, jobs, &mut slots).await;
        }
    }
}

/// One heartbeat's work on the jobs: give back the leases of jobs that ended, start the jobs whose
/// lease was won a lease ago, and try to win the rest.
async fn tend<L: LeaseSession>(
    session: &L,
    timings: LeaseTimings,
    jobs: &[LeasedJob],
    slots: &mut [Slot],
) {
    for (job, slot) in jobs.iter().zip(slots.iter_mut()) {
        match slot {
            Slot::Running(task) if task.is_finished() => {
                tracing::warn!(job = job.name, "a leased job ended; giving its lease back");
                give_back(session, timings, job).await;
                *slot = Slot::Idle;
            }
            Slot::Won(at) if at.elapsed() >= timings.lease => {
                tracing::info!(job = job.name, "this node now runs the job");
                *slot = Slot::Running(AbortOnDrop::spawn((job.start)()));
            }
            Slot::Running(_) | Slot::Won(_) => {}
            Slot::Idle => {
                match tokio::time::timeout(timings.heartbeat, session.try_acquire(&job.key())).await
                {
                    Ok(Ok(true)) => {
                        tracing::info!(
                            job = job.name,
                            "won the job's lease; it starts after one lease"
                        );
                        *slot = Slot::Won(Instant::now());
                    }
                    Ok(Ok(false)) => {}
                    Ok(Err(error)) => {
                        tracing::warn!(job = job.name, %error, "could not ask for the job's lease");
                    }
                    Err(_elapsed) => {
                        tracing::warn!(job = job.name, "asking for the job's lease timed out");
                    }
                }
            }
        }
    }
}

/// Gives a job's lease back after the job ended on its own, so another node may take it.
async fn give_back<L: LeaseSession>(session: &L, timings: LeaseTimings, job: &LeasedJob) {
    match tokio::time::timeout(timings.heartbeat, session.release(&job.key())).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => tracing::warn!(job = job.name, %error, "could not give the lease back"),
        Err(_elapsed) => tracing::warn!(job = job.name, "giving the lease back timed out"),
    }
}

/// Stops every job this node runs and waits for each to end. The leases go with the session.
async fn stop_all(jobs: &[LeasedJob], slots: &mut [Slot]) {
    for (job, slot) in jobs.iter().zip(slots.iter_mut()) {
        if let Slot::Running(task) = core::mem::replace(slot, Slot::Idle) {
            task.stop().await;
            tracing::info!(job = job.name, "this node stopped running the job");
        }
    }
}

#[cfg(test)]
mod tests;
