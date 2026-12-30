// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The scheduled-publish loop.

use core::future::Future;
use core::time::Duration;

use pos_proto::ClockSource;
use tokio::time::Instant;

use super::checks::GiveWay as _;
use super::{SCHEDULED_PUBLISH_ACTIVATOR, ScheduledPublishStore, checks, pass};
use crate::change_checks::{ChainReader, ChangeChecks};
use crate::config_tree::ConfigTreeStore;
use crate::health::{TaskHealthStore, tick_detail};
use crate::releases::ReleaseStore;

/// How often an idle loop looks for a check somebody started. The request may have been answered by
/// another node, so the loop asks the database: one read of an index that is empty while no check runs.
const LOOK_FOR_CHECKS: Duration = Duration::from_secs(1);

/// The scheduled-publish activator. Each pass applies every publish whose effective time has arrived,
/// re-derives every in-flight release's state from its pairs, and records its own health — the same
/// supervised-loop shape as the retention and alert loops. Between passes it makes the checks of pending
/// changes people started
/// ([ADR-0382](../../../../docs/adr/0382-pending-changes-for-a-whole-scope-are-checked-and-applied-by-one-job-in-the-cloud.md)),
/// giving way to a release that comes due.
///
/// It stays one loop. A release is bookkeeping over rows this activator already walks
/// ([ADR-0125](../../../../docs/adr/0125-a-release-is-one-decision-many-writes.md) §1), so a second
/// loop would only add a way for the two to disagree about what has published.
#[derive(Debug, Clone)]
pub struct Activator<S, Cfg, R, K, H, Th, C> {
    /// The rows it applies.
    pub scheduled: S,
    /// The configuration it writes them to.
    pub config_trees: Cfg,
    /// The releases it settles.
    pub releases: R,
    /// The checks it makes.
    pub checks: K,
    /// What it compares a check's stores through.
    pub chains: H,
    /// Where it records its health.
    pub task_health: Th,
    /// The time.
    pub clock: C,
}

impl<S, Cfg, R, K, H, Th, C> Activator<S, Cfg, R, K, H, Th, C>
where
    S: ScheduledPublishStore + Send + Sync,
    Cfg: ConfigTreeStore + Send + Sync,
    R: ReleaseStore + Send + Sync,
    K: ChangeChecks + Send + Sync,
    H: ChainReader,
    Th: TaskHealthStore + Send + Sync,
    C: ClockSource + Send + Sync,
{
    /// Runs until `shutdown` resolves.
    pub async fn run(self, interval: Duration, shutdown: impl Future<Output = ()>) {
        tokio::pin!(shutdown);
        let mut passes = Passes {
            activator: &self,
            interval,
            next: Instant::now(),
            last_ms: i64::MIN,
        };
        // Set when a check could not go on, so a database that is away is asked at the passes' pace.
        let mut checks_wait_until = Instant::now();
        loop {
            passes.give_way().await;
            let mut wait = passes.next;
            if Instant::now() >= checks_wait_until {
                wait = wait.min(Instant::now() + LOOK_FOR_CHECKS);
                // A shutdown does not wait for a long check: the lease supervisor aborts this task, and a
                // store is recorded whole or not at all, so the check goes on from there.
                if let Err(error) = checks::make(&self.checks, &self.chains, &mut passes).await {
                    tracing::error!(%error, "a check of the pending changes stopped; it goes on at the next pass");
                    checks_wait_until = passes.next;
                    wait = passes.next;
                }
            }
            tokio::select! {
                biased;
                () = &mut shutdown => {
                    tracing::info!("scheduled-publish activator shutting down");
                    return;
                }
                () = tokio::time::sleep_until(wait) => {}
            }
        }
    }
}

/// The passes of one run: when the next is due, and what a check gives way to.
pub(super) struct Passes<'a, S, Cfg, R, K, H, Th, C> {
    activator: &'a Activator<S, Cfg, R, K, H, Th, C>,
    interval: Duration,
    next: Instant,
    /// The instant the last pass applied up to, Unix milliseconds.
    last_ms: i64,
}

impl<S, Cfg, R, K, H, Th, C> checks::GiveWay for Passes<'_, S, Cfg, R, K, H, Th, C>
where
    S: ScheduledPublishStore + Send + Sync,
    Cfg: ConfigTreeStore + Send + Sync,
    R: ReleaseStore + Send + Sync,
    K: ChangeChecks + Send + Sync,
    H: ChainReader,
    Th: TaskHealthStore + Send + Sync,
    C: ClockSource + Send + Sync,
{
    /// Makes a pass when the interval is over, or as soon as a publish came due since the last one. A
    /// publish that failed is not a reason to pass again before the interval is over.
    async fn give_way(&mut self) {
        let this = self.activator;
        let now = this.clock.now().as_milliseconds_since_epoch();
        if Instant::now() < self.next {
            match this.scheduled.came_due(self.last_ms, now).await {
                Ok(true) => {}
                Ok(false) => return,
                Err(error) => {
                    tracing::warn!(%error, "could not ask whether a publish came due; the next pass will");
                    return;
                }
            }
        }
        self.next = Instant::now() + self.interval;
        self.last_ms = now;
        let every = self.interval.as_secs();
        let detail = match pass(&this.scheduled, &this.config_trees, &this.releases, now).await {
            Ok(applied) => {
                if applied > 0 {
                    tracing::info!(applied, "scheduled-publish activator applied due publishes");
                }
                tick_detail(true, every, serde_json::json!({ "applied": applied }))
            }
            Err(error) => {
                tracing::error!(%error, "scheduled-publish activator pass failed; will retry");
                tick_detail(false, every, serde_json::json!({}))
            }
        };
        if let Err(error) = this
            .task_health
            .record_tick(SCHEDULED_PUBLISH_ACTIVATOR, this.clock.now(), &detail)
            .await
        {
            tracing::warn!(%error, "recording scheduled-publish-activator task health failed");
        }
    }
}

#[cfg(test)]
mod tests;
