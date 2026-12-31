// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The job over an in-memory cell: what leaves, what waits, what is refused, what is deleted, and a
//! restore that brings back the same bytes.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use pos_fakes::FakeBlobStore;
use pos_ports::BlobStore;
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::{BusinessDate, StoreId, Ulid};
use store_postgres::{
    ArchiveMonth, ArchiveRunRow, MonthTable, PartitionEnsured, PartitionState, RetentionPolicyRow,
    StoredEvent,
};

use super::pass::run_pass;
use super::policy::days_from_civil;
use super::restore::restore_month;
use super::rows::ArchiveRows;
use super::{EventArchiveConfig, StoreFacts};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Partition(ArchiveMonth),
    Default,
}

#[derive(Clone, Debug)]
struct Row {
    date: String,
    event_id: String,
    store_id: String,
    envelope: String,
    place: Place,
}

#[derive(Default)]
struct State {
    policies: Vec<RetentionPolicyRow>,
    stores: Vec<(String, String)>,
    rows: Vec<Row>,
    partitions: BTreeMap<ArchiveMonth, PartitionState>,
    runs: Vec<(ArchiveRunRow, Option<i64>)>,
    holds: BTreeMap<ArchiveMonth, String>,
    /// When each held month was stamped as back.
    restored: HashMap<ArchiveMonth, i64>,
    /// Whether the rollup has events to count still.
    to_count: bool,
}

/// An in-memory cell database that behaves as PostgreSQL does for the calls the job makes.
#[derive(Clone, Default)]
struct Cell(Arc<Mutex<State>>);

fn month_of(date: &str) -> ArchiveMonth {
    let year = date.get(0..4).and_then(|y| y.parse().ok()).unwrap_or(0);
    let month = date.get(5..7).and_then(|m| m.parse().ok()).unwrap_or(0);
    ArchiveMonth::new(year, month).expect("a dated row")
}

fn month(year: u16, month: u8) -> ArchiveMonth {
    ArchiveMonth::new(year, month).expect("a month")
}

impl Cell {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().expect("lock")
    }

    fn insert(&self, envelope: &EventEnvelope<RawPayload>) -> bool {
        let mut state = self.state();
        let event_id = envelope.event_id.to_string();
        if state.rows.iter().any(|row| row.event_id == event_id) {
            return false;
        }
        let date = envelope.business_date.to_string();
        let target = month_of(&date);
        let place = if state.partitions.get(&target) == Some(&PartitionState::Attached) {
            Place::Partition(target)
        } else {
            Place::Default
        };
        state.rows.push(Row {
            date,
            event_id,
            store_id: envelope.store_id.to_string(),
            envelope: serde_json::to_string(envelope).expect("encode"),
            place,
        });
        true
    }

    fn in_table(row: &Row, table: MonthTable) -> bool {
        match table {
            MonthTable::Partition(m) => row.place == Place::Partition(m),
            MonthTable::Default(m) => row.place == Place::Default && month_of(&row.date) == m,
        }
    }
}

impl ArchiveRows for Cell {
    async fn retention_policies(&self) -> Result<Vec<RetentionPolicyRow>, String> {
        Ok(self.state().policies.clone())
    }
    async fn registered_stores(&self) -> Result<Vec<(String, String)>, String> {
        Ok(self.state().stores.clone())
    }
    async fn oldest_business_date(&self) -> Result<Option<String>, String> {
        let state = self.state();
        Ok(state
            .rows
            .iter()
            .filter(|row| match row.place {
                Place::Default => true,
                Place::Partition(m) => state.partitions.get(&m) == Some(&PartitionState::Attached),
            })
            .map(|row| row.date.clone())
            .min())
    }
    async fn detached_months(&self) -> Result<Vec<ArchiveMonth>, String> {
        Ok(self
            .state()
            .partitions
            .iter()
            .filter(|(_, state)| **state == PartitionState::Detached)
            .map(|(m, _)| *m)
            .collect())
    }
    async fn month_partition_state(&self, m: ArchiveMonth) -> Result<PartitionState, String> {
        Ok(self
            .state()
            .partitions
            .get(&m)
            .copied()
            .unwrap_or(PartitionState::Absent))
    }
    async fn ensure_month_partition(
        &self,
        m: ArchiveMonth,
        _lock: u32,
    ) -> Result<PartitionEnsured, String> {
        let mut state = self.state();
        if state.partitions.contains_key(&m) {
            return Ok(PartitionEnsured::Present);
        }
        if state
            .rows
            .iter()
            .any(|row| row.place == Place::Default && month_of(&row.date) == m)
        {
            return Ok(PartitionEnsured::DefaultHoldsRows);
        }
        state.partitions.insert(m, PartitionState::Attached);
        Ok(PartitionEnsured::Created)
    }
    async fn detach_month_partition(&self, m: ArchiveMonth, _lock: u32) -> Result<bool, String> {
        let mut state = self.state();
        if state.to_count {
            return Ok(false);
        }
        match state.partitions.get_mut(&m) {
            Some(partition) if *partition == PartitionState::Attached => {
                *partition = PartitionState::Detached;
                Ok(true)
            }
            _ => Err("not attached".to_owned()),
        }
    }
    async fn drop_detached_partition(&self, m: ArchiveMonth) -> Result<(), String> {
        let mut state = self.state();
        match state.partitions.get(&m) {
            Some(PartitionState::Attached) => Err("attached".to_owned()),
            Some(_) => {
                state.partitions.remove(&m);
                state.rows.retain(|row| row.place != Place::Partition(m));
                Ok(())
            }
            None => Ok(()),
        }
    }
    async fn month_events_page(
        &self,
        table: MonthTable,
        store_id: &str,
        after: Option<&str>,
        limit: i64,
    ) -> Result<Vec<StoredEvent>, String> {
        let mut page: Vec<StoredEvent> = self
            .state()
            .rows
            .iter()
            .filter(|row| {
                Self::in_table(row, table)
                    && row.store_id == store_id
                    && row.event_id.as_str() > after.unwrap_or("")
            })
            .map(|row| StoredEvent {
                business_date: row.date.clone(),
                event_id: row.event_id.clone(),
                envelope: row.envelope.clone(),
            })
            .collect();
        page.sort_by(|a, b| a.event_id.cmp(&b.event_id));
        page.truncate(usize::try_from(limit).unwrap_or(0));
        Ok(page)
    }
    async fn month_row_count(&self, table: MonthTable) -> Result<i64, String> {
        let count = self
            .state()
            .rows
            .iter()
            .filter(|row| Self::in_table(row, table))
            .count();
        Ok(i64::try_from(count).unwrap_or(i64::MAX))
    }
    async fn delete_archived_from_default(
        &self,
        m: ArchiveMonth,
        keys: &[(String, String)],
    ) -> Result<u64, String> {
        let mut state = self.state();
        let before = state.rows.len();
        state.rows.retain(|row| {
            !(row.place == Place::Default
                && month_of(&row.date) == m
                && keys
                    .iter()
                    .any(|(date, id)| *date == row.date && *id == row.event_id))
        });
        Ok(u64::try_from(before - state.rows.len()).unwrap_or(0))
    }
    async fn record_archive_run(&self, run: &ArchiveRunRow) -> Result<(), String> {
        let mut state = self.state();
        if !state.runs.iter().any(|(r, _)| r.run_id == run.run_id) {
            state.runs.push((run.clone(), None));
        }
        Ok(())
    }
    async fn live_archive_runs(&self) -> Result<Vec<ArchiveRunRow>, String> {
        Ok(self
            .state()
            .runs
            .iter()
            .filter(|(_, deleted)| deleted.is_none())
            .map(|(run, _)| run.clone())
            .collect())
    }
    async fn mark_archive_run_deleted(&self, run_id: &str, at: i64) -> Result<(), String> {
        for (run, deleted) in &mut self.state().runs {
            if run.run_id == run_id {
                *deleted = Some(at);
            }
        }
        Ok(())
    }
    async fn hold_month(&self, m: ArchiveMonth, until: &str) -> Result<(), String> {
        let mut state = self.state();
        state.holds.insert(m, until.to_owned());
        state.restored.remove(&m);
        Ok(())
    }
    async fn stamp_restored(&self, m: ArchiveMonth, at: i64) -> Result<(), String> {
        self.state().restored.insert(m, at);
        Ok(())
    }
    async fn month_hold(&self, m: ArchiveMonth) -> Result<Option<String>, String> {
        Ok(self.state().holds.get(&m).cloned())
    }
    async fn append_restored(&self, batch: &[EventEnvelope<RawPayload>]) -> Result<u32, String> {
        Ok(batch
            .iter()
            .map(|envelope| u32::from(self.insert(envelope)))
            .sum())
    }
}

/// Each store's country and edge days.
#[derive(Default)]
struct Facts(HashMap<String, (Option<String>, u32)>);

impl StoreFacts for Facts {
    async fn facts(&self, _tenant: &str, store_id: &str) -> Result<(Option<String>, u32), String> {
        Ok(self.0.get(store_id).cloned().unwrap_or((None, 30)))
    }
}

const TENANT: &str = "01TENANT0000000000000000AA";

fn store(n: u128) -> StoreId {
    StoreId::new(Ulid::from_u128(0x5000 + n))
}

fn event(store_id: StoreId, seed: u32, date: (i16, u8, u8)) -> EventEnvelope<RawPayload> {
    let mut envelope = pos_contract_tests::fixtures::activation(store_id, seed);
    envelope.business_date = BusinessDate::from_ymd(date.0, date.1, date.2).expect("date");
    envelope
}

fn cell_policy(hot: Option<i32>, keep: Option<i32>) -> RetentionPolicyRow {
    RetentionPolicyRow {
        tenant_id: None,
        country_code: None,
        hot_months: hot,
        archive_keep_months: keep,
        updated_time_ms: 0,
        updated_by: "operator".to_owned(),
    }
}

fn enabled() -> EventArchiveConfig {
    EventArchiveConfig {
        enabled: true,
        part_events: 2,
        ..EventArchiveConfig::default()
    }
}

/// A cell with two stores: January 2031 in its own partition (three events of store 1, one of
/// store 2), February 2031 in the default partition (one event), and a June event.
fn seeded() -> Cell {
    let cell = Cell::default();
    {
        let mut state = cell.state();
        state.stores = vec![
            (TENANT.to_owned(), store(1).to_string()),
            (TENANT.to_owned(), store(2).to_string()),
        ];
        state
            .partitions
            .insert(month(2031, 1), PartitionState::Attached);
    }
    for (seed, day) in [(3, 2), (1, 31), (2, 15)] {
        cell.insert(&event(store(1), seed, (2031, 1, day)));
    }
    cell.insert(&event(store(2), 4, (2031, 1, 9)));
    cell.insert(&event(store(1), 5, (2031, 2, 1)));
    cell.insert(&event(store(1), 6, (2031, 6, 1)));
    cell
}

fn june_15() -> i64 {
    days_from_civil(2031, 6, 15)
}

async fn objects(blobs: &FakeBlobStore) -> usize {
    blobs
        .list(&pos_ports::BlobKey::parse("events").expect("key"))
        .await
        .expect("list")
        .len()
}

#[tokio::test]
async fn with_no_policy_partitions_are_kept_ahead_and_nothing_leaves() {
    let cell = seeded();
    let blobs = FakeBlobStore::new();
    let report = run_pass(
        &cell,
        Some(&blobs),
        &Facts::default(),
        &enabled(),
        june_15(),
        1,
    )
    .await
    .expect("pass");
    assert_eq!(
        report.partitions_created, 2,
        "July and August; June's rows sit in default"
    );
    assert_eq!(report.months_left_in_default, 1);
    assert_eq!(report.months_archived, 0);
    assert!(
        report
            .waiting
            .as_deref()
            .is_some_and(|reason| reason.contains("no hot_months set"))
    );
    assert_eq!(objects(&blobs).await, 0);
    assert_eq!(cell.state().rows.len(), 6);
}

#[tokio::test]
async fn archiving_off_keeps_partitions_and_writes_nothing() {
    let cell = seeded();
    cell.state().policies.push(cell_policy(Some(1), None));
    let blobs = FakeBlobStore::new();
    let config = EventArchiveConfig::default();
    let report = run_pass(
        &cell,
        Some(&blobs),
        &Facts::default(),
        &config,
        june_15(),
        1,
    )
    .await
    .expect("pass");
    assert_eq!(report.months_archived, 0, "enabled is false by default");
    assert_eq!(objects(&blobs).await, 0);
}

#[tokio::test]
async fn a_month_past_every_store_s_window_leaves_after_its_archive_is_recorded() {
    let cell = seeded();
    cell.state().policies.push(cell_policy(Some(1), None));
    let blobs = FakeBlobStore::new();
    let report = run_pass(
        &cell,
        Some(&blobs),
        &Facts::default(),
        &enabled(),
        june_15(),
        77,
    )
    .await
    .expect("pass");
    assert_eq!(
        report.months_archived, 2,
        "January and February; March and April are empty; May waits for its hot month"
    );
    assert_eq!(report.events_archived, 5);
    assert!(
        report
            .waiting
            .is_some_and(|reason| reason.starts_with("2031-05-01"))
    );

    {
        let state = cell.state();
        assert_eq!(state.rows.len(), 1, "only June stays hot");
        assert!(
            !state.partitions.contains_key(&month(2031, 1)),
            "January's partition is gone"
        );
        // Store 1's January (3 events, parts of 2), store 2's January, store 1's February from default.
        let runs: Vec<(String, i64, i32)> = state
            .runs
            .iter()
            .map(|(run, _)| (run.store_id.clone(), run.events, run.parts))
            .collect();
        assert_eq!(
            runs,
            vec![
                (store(1).to_string(), 3, 2),
                (store(2).to_string(), 1, 1),
                (store(1).to_string(), 1, 1),
            ]
        );
    }
    assert_eq!(
        objects(&blobs).await,
        3 + 2 + 2,
        "four parts and three manifests"
    );
}

/// A month with an event the reports have not counted stays in the log until they have (ADR-0384 decision 7).
#[tokio::test]
async fn a_month_with_an_event_to_count_waits() {
    let (cell, blobs) = (seeded(), FakeBlobStore::new());
    cell.state().policies = vec![cell_policy(Some(1), None)];
    cell.state().to_count = true;
    let pass = async || {
        run_pass(
            &cell,
            Some(&blobs),
            &Facts::default(),
            &enabled(),
            june_15(),
            1,
        )
        .await
        .expect("a pass")
    };
    let report = pass().await;
    assert_eq!(report.months_archived, 0);
    let waiting = report.waiting.expect("it says why");
    assert!(waiting.contains("to count"), "{waiting}");
    cell.state().to_count = false;
    assert!(pass().await.months_archived > 0);
}

#[tokio::test]
async fn a_store_whose_country_keeps_months_longer_holds_the_whole_month() {
    let cell = seeded();
    {
        let mut state = cell.state();
        state.policies.push(cell_policy(Some(1), None));
        state.policies.push(RetentionPolicyRow {
            country_code: Some("VN".to_owned()),
            ..cell_policy(Some(6), None)
        });
    }
    let facts = Facts(HashMap::from([(
        store(2).to_string(),
        (Some("VN".to_owned()), 30),
    )]));
    let blobs = FakeBlobStore::new();
    let report = run_pass(&cell, Some(&blobs), &facts, &enabled(), june_15(), 1)
        .await
        .expect("pass");
    assert_eq!(report.months_archived, 0);
    assert!(
        report.waiting.is_some_and(
            |reason| reason.contains(&store(2).to_string()) && reason.contains("6 hot")
        )
    );
}

#[tokio::test]
async fn a_row_of_an_unregistered_store_keeps_the_partition() {
    let cell = seeded();
    cell.state().policies.push(cell_policy(Some(1), None));
    cell.insert(&event(store(9), 8, (2031, 1, 20)));
    let blobs = FakeBlobStore::new();
    let refused = run_pass(
        &cell,
        Some(&blobs),
        &Facts::default(),
        &enabled(),
        june_15(),
        1,
    )
    .await;
    assert!(refused.is_err_and(|error| error.contains("left detached")));
    assert_eq!(
        cell.state().partitions.get(&month(2031, 1)),
        Some(&PartitionState::Detached),
        "detached, never dropped: the unregistered store's row is still there"
    );
    assert!(
        cell.state()
            .rows
            .iter()
            .any(|row| row.store_id == store(9).to_string())
    );
}

#[tokio::test]
async fn an_archive_is_deleted_only_once_a_keep_period_has_passed() {
    let cell = seeded();
    cell.state().policies.push(cell_policy(Some(1), None));
    let blobs = FakeBlobStore::new();
    run_pass(
        &cell,
        Some(&blobs),
        &Facts::default(),
        &enabled(),
        june_15(),
        1,
    )
    .await
    .expect("archive");
    let far = days_from_civil(2060, 1, 1);
    let kept = run_pass(&cell, Some(&blobs), &Facts::default(), &enabled(), far, 2)
        .await
        .expect("pass");
    assert_eq!(kept.runs_deleted, 0, "no keep period: kept forever");
    assert!(objects(&blobs).await > 0);

    if let Some(policy) = cell.state().policies.first_mut() {
        policy.archive_keep_months = Some(120);
    }
    let deleted = run_pass(&cell, Some(&blobs), &Facts::default(), &enabled(), far, 3)
        .await
        .expect("pass");
    assert_eq!(
        deleted.runs_deleted, 4,
        "every run of 2031 is past ten years by 2060: January's two, February's, and June's, \
         which the 2060 pass archived"
    );
    assert!(cell.state().runs.iter().all(|(_, at)| at.is_some()));
}

#[tokio::test]
async fn a_restored_month_comes_back_byte_for_byte_and_is_held() {
    let cell = seeded();
    cell.state().policies.push(cell_policy(Some(1), None));
    let before: Vec<String> = {
        let mut rows: Vec<Row> = cell
            .state()
            .rows
            .iter()
            .filter(|row| row.date.starts_with("2031-01"))
            .cloned()
            .collect();
        rows.sort_by(|a, b| a.event_id.cmp(&b.event_id));
        rows.into_iter().map(|row| row.envelope).collect()
    };
    let blobs = FakeBlobStore::new();
    run_pass(
        &cell,
        Some(&blobs),
        &Facts::default(),
        &enabled(),
        june_15(),
        1,
    )
    .await
    .expect("archive");

    let restored = restore_month(&cell, &blobs, month(2031, 1), "2031-07-31", 5, 100)
        .await
        .expect("restore");
    assert_eq!(
        (
            restored.runs,
            restored.events_read,
            restored.events_appended
        ),
        (2, 4, 4)
    );
    assert_eq!(cell.state().restored.get(&month(2031, 1)), Some(&5));
    let mut after: Vec<Row> = cell
        .state()
        .rows
        .iter()
        .filter(|row| row.date.starts_with("2031-01"))
        .cloned()
        .collect();
    after.sort_by(|a, b| a.event_id.cmp(&b.event_id));
    assert_eq!(
        after
            .into_iter()
            .map(|row| row.envelope)
            .collect::<Vec<_>>(),
        before,
        "the same envelopes, byte for byte"
    );
    let again = restore_month(&cell, &blobs, month(2031, 1), "2031-07-31", 6, 100)
        .await
        .expect("restore again");
    assert_eq!(again.events_appended, 0, "a second restore appends nothing");

    let held = run_pass(
        &cell,
        Some(&blobs),
        &Facts::default(),
        &enabled(),
        june_15(),
        7,
    )
    .await
    .expect("pass");
    assert_eq!(held.months_archived, 0, "the hold keeps January hot");
    assert_eq!(
        cell.state()
            .rows
            .iter()
            .filter(|row| row.date.starts_with("2031-01"))
            .count(),
        4
    );
}
