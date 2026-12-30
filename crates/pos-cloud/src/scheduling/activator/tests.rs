// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a check gives way to.

use core::time::Duration;
use std::sync::atomic::{AtomicUsize, Ordering};

use pos_fakes::FakeClock;
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::time::Timestamp;
use tokio::time::Instant;

use super::{Activator, Passes};
use crate::change_checks::{
    Boxed, ChainAuthoring, ChainReader, ChangeCheck, ChangeCheckError, ChangeChecks, ChangedStore,
    CheckCounts, FoundChange, NewChangeCheck, StoreToCheck,
};
use crate::health::{TaskHealth, TaskHealthError, TaskHealthStore};
use crate::scheduling::ScheduledPublishStore as _;
use crate::scheduling::checks::GiveWay as _;
use crate::scheduling::tests::{FakeConfigTrees, FakeReleases, FakeScheduled, new_publish};

/// Counts the passes by the health each records.
#[derive(Default)]
struct Passed(AtomicUsize);

impl TaskHealthStore for Passed {
    async fn record_tick(
        &self,
        _task: &str,
        _at: Timestamp,
        _detail: &serde_json::Value,
    ) -> Result<(), TaskHealthError> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    async fn list_health(&self) -> Result<Vec<TaskHealth>, TaskHealthError> {
        Ok(Vec::new())
    }
}

/// No check is ever at work.
struct NoChecks;

impl ChangeChecks for NoChecks {
    async fn start(&self, _check: &NewChangeCheck) -> Result<bool, ChangeCheckError> {
        Ok(false)
    }
    async fn newest(&self, _tenant_id: TenantId) -> Result<Option<ChangeCheck>, ChangeCheckError> {
        Ok(None)
    }
    async fn at_work(&self) -> Result<Vec<ChangeCheck>, ChangeCheckError> {
        Ok(Vec::new())
    }
    async fn unchecked(
        &self,
        _check: &ChangeCheck,
        _limit: usize,
    ) -> Result<Vec<StoreToCheck>, ChangeCheckError> {
        Ok(Vec::new())
    }
    async fn record(
        &self,
        _check: &ChangeCheck,
        _store_id: StoreId,
        _result: Result<&[FoundChange], &str>,
    ) -> Result<(), ChangeCheckError> {
        Ok(())
    }
    async fn finish(&self, _check: &ChangeCheck) -> Result<bool, ChangeCheckError> {
        Ok(false)
    }
    async fn counts(
        &self,
        _tenant_id: TenantId,
        _id: &str,
        _withheld: &[&str],
    ) -> Result<CheckCounts, ChangeCheckError> {
        Ok(CheckCounts::default())
    }
    async fn stores(
        &self,
        _tenant_id: TenantId,
        _id: &str,
        _node: Option<&str>,
        _after: Option<StoreId>,
        _limit: usize,
    ) -> Result<Vec<ChangedStore>, ChangeCheckError> {
        Ok(Vec::new())
    }
}

impl ChainReader for NoChecks {
    fn read<'a>(
        &'a self,
        _tenant_id: TenantId,
        _nodes: &'a [String],
    ) -> Boxed<'a, Result<Box<dyn ChainAuthoring + 'a>, String>> {
        Box::pin(async { Err("no chain".to_owned()) })
    }
}

/// A publish that came due goes first, and one that failed waits for the next pass.
#[tokio::test(start_paused = true)]
async fn a_check_gives_way_to_a_publish_that_came_due_and_not_to_one_that_failed() {
    let at = |ms| Timestamp::from_milliseconds_since_epoch(ms).expect("in range");
    let clock = FakeClock::new(at(10));
    let interval = Duration::from_secs(30);
    let activator = Activator {
        scheduled: FakeScheduled::default(),
        // Every write loses its race, so what is due stays due.
        config_trees: FakeConfigTrees::failing(),
        releases: FakeReleases::default(),
        checks: NoChecks,
        chains: NoChecks,
        task_health: Passed::default(),
        clock,
    };
    let schedule = async |id: &str, due| {
        let publish = new_publish(id, due);
        activator
            .scheduled
            .schedule(&publish)
            .await
            .expect("schedule");
    };
    let mut passes = Passes {
        activator: &activator,
        interval,
        next: Instant::now(),
        last_ms: i64::MIN,
    };
    let mut passed = async || {
        passes.give_way().await;
        activator.task_health.0.load(Ordering::Relaxed)
    };
    schedule("fails", 5).await;
    assert_eq!(passed().await, 1, "the first pass is due at once");
    schedule("later", 20).await;
    assert_eq!(passed().await, 1, "nothing has come due");
    activator.clock.set(at(25));
    assert_eq!(passed().await, 2, "a publish came due inside the interval");
    activator.clock.set(at(30));
    assert_eq!(
        passed().await,
        2,
        "two that failed are not a reason to pass"
    );
    tokio::time::advance(interval).await;
    assert_eq!(passed().await, 3, "the interval is over");
}
