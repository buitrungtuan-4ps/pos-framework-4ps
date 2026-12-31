// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! One pass of the job: partitions ahead, months archived, archives past their keep period deleted
//! ([ADR-0308](../../../../docs/adr/0308-events-stay-hot-for-a-configured-time-then-a-month-is-archived.md)
//! decisions 3 to 5).
//!
//! Every step leaves the events in PostgreSQL until their archive has been written, read back and
//! recorded, so a failure anywhere is retried by the next pass and never loses a row.

use std::collections::HashMap;

use pos_ports::BlobStore;
use store_postgres::{
    ArchiveMonth, ArchiveRunRow, MonthTable, PartitionEnsured, PartitionState, RetentionPolicyRow,
    StoredEvent,
};

use super::format::{self, Manifest, PartEntry, RunPlace};
use super::policy::{self, Resolved};
use super::rows::ArchiveRows;
use super::{EventArchiveConfig, StoreFacts};

/// What one pass did.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct PassReport {
    /// Partitions created ahead of need.
    pub partitions_created: u32,
    /// Months that stay in the default partition because it already holds rows of them.
    pub months_left_in_default: u32,
    /// Months that had events, archived and taken out of PostgreSQL.
    pub months_archived: u32,
    /// Events written to the object store.
    pub events_archived: u64,
    /// Archive runs deleted after their keep period.
    pub runs_deleted: u32,
    /// The oldest month still hot that a policy may archive later, and why it waits, if any.
    pub waiting: Option<String>,
}

fn port(error: impl core::fmt::Display) -> String {
    error.to_string()
}

/// Runs one pass on day `today` (days since 1970-01-01), at `now_ms`.
///
/// # Errors
///
/// A message naming the step that failed. Whatever was done before it stands.
pub async fn run_pass<S, B, F>(
    store: &S,
    blobs: Option<&B>,
    facts: &F,
    config: &EventArchiveConfig,
    today: i64,
    now_ms: i64,
) -> Result<PassReport, String>
where
    S: ArchiveRows,
    B: BlobStore,
    F: StoreFacts,
{
    let mut report = PassReport::default();
    let (year, month, _) = policy::civil_from_days(today);
    let current = policy::month_index(
        ArchiveMonth::new(u16::try_from(year).unwrap_or(0), month).map_err(port)?,
    );
    // `0` turns partition upkeep off; otherwise this month and the next `partitions_ahead`.
    let ahead = if config.partitions_ahead == 0 {
        0..0
    } else {
        0..i64::from(config.partitions_ahead) + 1
    };
    for target in ahead.filter_map(|offset| policy::month_at(current + offset)) {
        let ensured = store.ensure_month_partition(target, config.lock_timeout_ms);
        match ensured.await.map_err(port)? {
            PartitionEnsured::Created => report.partitions_created += 1,
            PartitionEnsured::DefaultHoldsRows => report.months_left_in_default += 1,
            PartitionEnsured::Present => {}
        }
    }
    let Some(blobs) = blobs.filter(|_| config.enabled) else {
        return Ok(report);
    };

    let policies = store.retention_policies().await.map_err(port)?;
    let stores = store.registered_stores().await.map_err(port)?;
    if stores.is_empty() {
        // No store can be checked against its policy, so no month may leave.
        return Ok(report);
    }
    let mut resolved = HashMap::with_capacity(stores.len());
    for (tenant_id, store_id) in &stores {
        let (country, edge_days) = facts.facts(tenant_id, store_id).await?;
        let values = policy::resolve(&policies, tenant_id, country.as_deref());
        resolved.insert(store_id.clone(), (values, edge_days));
    }

    for month in candidate_months(store, current).await? {
        if let Some(until) = store.month_hold(month).await.map_err(port)?
            && until.as_str() >= civil_text(today).as_str()
        {
            continue;
        }
        if let Some(reason) = waits(month, &stores, &resolved, today) {
            report.waiting = Some(format!("{}: {reason}", month.first_day()));
            break;
        }
        let Some(written) = archive_month(store, blobs, config, month, &stores, now_ms).await?
        else {
            let first = month.first_day();
            report.waiting = Some(format!("{first}: the reports have events of it to count"));
            break;
        };
        if written > 0 {
            report.events_archived += written;
            report.months_archived += 1;
        }
    }

    report.runs_deleted =
        delete_expired(store, blobs, &policies, &stores, facts, today, now_ms).await?;
    Ok(report)
}

/// `YYYY-MM-DD` of a day count.
fn civil_text(days: i64) -> String {
    let (year, month, day) = policy::civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// The months a pass looks at, oldest first: every month from the oldest event or detached
/// partition up to the one before `current`.
async fn candidate_months<S: ArchiveRows>(
    store: &S,
    current: i64,
) -> Result<Vec<ArchiveMonth>, String> {
    let detached = store.detached_months().await.map_err(port)?;
    let oldest_event = store
        .oldest_business_date()
        .await
        .map_err(port)?
        .and_then(|date| {
            let year = date.get(0..4)?.parse().ok()?;
            let month = date.get(5..7)?.parse().ok()?;
            ArchiveMonth::new(year, month).ok()
        });
    let Some(first) = detached.iter().copied().chain(oldest_event).min() else {
        return Ok(Vec::new());
    };
    Ok((policy::month_index(first)..current)
        .filter_map(policy::month_at)
        .collect())
}

/// Why `month` must stay hot, or `None` when every registered store is past it.
fn waits(
    month: ArchiveMonth,
    stores: &[(String, String)],
    resolved: &HashMap<String, (Resolved, u32)>,
    today: i64,
) -> Option<String> {
    stores.iter().find_map(|(_, store_id)| {
        let (values, edge_days) = resolved.get(store_id).copied().unwrap_or_default();
        (!policy::may_archive(month, values, edge_days, today)).then(|| match values.hot_months {
            None => format!("store {store_id} has no hot_months set"),
            Some(hot) => {
                format!("store {store_id} keeps {hot} hot months and {edge_days} edge days")
            }
        })
    })
}

/// Archives `month` for every store, then takes it out of PostgreSQL, answering the events written, or
/// `None` where the rollup has events of it to count and it stays (ADR-0384 decision 7).
///
/// The month's own partition is archived as one run per store and dropped at the end. Rows of the
/// month in the default partition are archived a page at a time, each page its own run, and leave
/// by exact key once that run is recorded, so memory holds one page whatever the month's size.
async fn archive_month<S: ArchiveRows, B: BlobStore>(
    store: &S,
    blobs: &B,
    config: &EventArchiveConfig,
    month: ArchiveMonth,
    stores: &[(String, String)],
    now_ms: i64,
) -> Result<Option<u64>, String> {
    if store.month_partition_state(month).await.map_err(port)? == PartitionState::Attached
        && !store
            .detach_month_partition(month, config.lock_timeout_ms)
            .await
            .map_err(port)?
    {
        return Ok(None);
    }
    let detached =
        store.month_partition_state(month).await.map_err(port)? == PartitionState::Detached;
    let target = RunTarget {
        store,
        blobs,
        config,
        month,
        now_ms,
    };
    let mut from_partition = 0_u64;
    let mut written = 0_u64;
    for (tenant_id, store_id) in stores {
        if detached {
            let mut run = RunWriter::new(
                target.place(tenant_id, store_id, &now_ms.to_string()),
                config.part_events,
            );
            let mut after: Option<String> = None;
            while let Some(page) = target
                .page(MonthTable::Partition(month), store_id, after.as_deref())
                .await?
            {
                after = page.last().map(|event| event.event_id.clone());
                run.push(blobs, page).await?;
            }
            let events = target
                .record(&mut run, tenant_id, store_id, &now_ms.to_string())
                .await?;
            from_partition += events;
            written += events;
        }
        let mut after: Option<String> = None;
        let mut page_number = 0_u32;
        while let Some(page) = target
            .page(MonthTable::Default(month), store_id, after.as_deref())
            .await?
        {
            after = page.last().map(|event| event.event_id.clone());
            let keys: Vec<(String, String)> = page
                .iter()
                .map(|event| (event.business_date.clone(), event.event_id.clone()))
                .collect();
            let run_id = format!("{now_ms}-d{page_number}");
            page_number += 1;
            let mut run = RunWriter::new(
                target.place(tenant_id, store_id, &run_id),
                config.part_events,
            );
            run.push(blobs, page).await?;
            written += target
                .record(&mut run, tenant_id, store_id, &run_id)
                .await?;
            store
                .delete_archived_from_default(month, &keys)
                .await
                .map_err(port)?;
        }
    }
    if detached {
        let held = store
            .month_row_count(MonthTable::Partition(month))
            .await
            .map_err(port)?;
        if u64::try_from(held).ok() != Some(from_partition) {
            return Err(format!(
                "{} holds {held} rows but {from_partition} were archived from registered stores; \
                 it is left detached for an operator",
                month.partition()
            ));
        }
        store.drop_detached_partition(month).await.map_err(port)?;
    }
    Ok(Some(written))
}

/// What every run of one month shares.
struct RunTarget<'a, S, B> {
    store: &'a S,
    blobs: &'a B,
    config: &'a EventArchiveConfig,
    month: ArchiveMonth,
    now_ms: i64,
}

impl<S: ArchiveRows, B: BlobStore> RunTarget<'_, S, B> {
    fn place(&self, tenant_id: &str, store_id: &str, run_id: &str) -> RunPlace {
        RunPlace::new(&self.config.prefix, tenant_id, store_id, self.month, run_id)
    }

    /// The next page of `store_id`'s events in `table`, or `None` when there are no more.
    async fn page(
        &self,
        table: MonthTable,
        store_id: &str,
        after: Option<&str>,
    ) -> Result<Option<Vec<StoredEvent>>, String> {
        let page = self
            .store
            .month_events_page(table, store_id, after, i64::from(self.config.part_events))
            .await
            .map_err(port)?;
        Ok((!page.is_empty()).then_some(page))
    }

    /// Finishes `run`, reads it back, and records it, answering its events (none for an empty run).
    async fn record(
        &self,
        run: &mut RunWriter,
        tenant_id: &str,
        store_id: &str,
        run_id: &str,
    ) -> Result<u64, String> {
        let Some(manifest) = run
            .finish(self.blobs, tenant_id, store_id, self.month, run_id)
            .await?
        else {
            return Ok(0);
        };
        verify(self.blobs, &manifest).await?;
        self.store
            .record_archive_run(&ArchiveRunRow {
                run_id: format!("{store_id}-{}-{run_id}", self.month.first_day()),
                tenant_id: tenant_id.to_owned(),
                store_id: store_id.to_owned(),
                month: self.month,
                events: i64::try_from(manifest.events).unwrap_or(i64::MAX),
                parts: i32::try_from(manifest.parts.len()).unwrap_or(i32::MAX),
                manifest_key: run.manifest_key()?,
                max_receipt_number: manifest.max_receipt_number,
                archived_time_ms: self.now_ms,
            })
            .await
            .map_err(port)?;
        Ok(manifest.events)
    }
}

/// Reads every part of a run back and checks it against the manifest.
async fn verify<B: BlobStore>(blobs: &B, manifest: &Manifest) -> Result<(), String> {
    for entry in &manifest.parts {
        let key = pos_ports::BlobKey::parse(&entry.key).map_err(port)?;
        let bytes = blobs
            .get(&key)
            .await
            .map_err(port)?
            .ok_or_else(|| format!("{} is missing right after it was written", entry.key))?;
        format::decode_part(&bytes, entry)?;
    }
    Ok(())
}

/// Writes a run's parts as they fill, and its manifest last.
struct RunWriter {
    place: RunPlace,
    part_events: usize,
    pending: Vec<StoredEvent>,
    parts: Vec<PartEntry>,
    events: u64,
    max_receipt_number: Option<i64>,
}

impl RunWriter {
    fn new(place: RunPlace, part_events: u32) -> Self {
        Self {
            place,
            part_events: usize::try_from(part_events).unwrap_or(1).max(1),
            pending: Vec::new(),
            parts: Vec::new(),
            events: 0,
            max_receipt_number: None,
        }
    }

    async fn push<B: BlobStore>(
        &mut self,
        blobs: &B,
        page: Vec<StoredEvent>,
    ) -> Result<(), String> {
        for event in page {
            if let Some(receipt) = format::receipt_number(&event.envelope) {
                self.max_receipt_number = self.max_receipt_number.max(Some(receipt));
            }
            self.pending.push(event);
            if self.pending.len() >= self.part_events {
                self.flush(blobs).await?;
            }
        }
        Ok(())
    }

    async fn flush<B: BlobStore>(&mut self, blobs: &B) -> Result<(), String> {
        let (Some(first), Some(last)) = (self.pending.first(), self.pending.last()) else {
            return Ok(());
        };
        let key = self.place.part(self.parts.len())?;
        let bytes = format::encode_part(&self.pending)?;
        let count = u64::try_from(self.pending.len()).unwrap_or(u64::MAX);
        let entry = PartEntry {
            key: key.as_str().to_owned(),
            events: count,
            sha256: format::sha256_hex(&bytes),
            first_event_id: first.event_id.clone(),
            last_event_id: last.event_id.clone(),
        };
        blobs.put(&key, &bytes).await.map_err(port)?;
        self.parts.push(entry);
        self.events += count;
        self.pending.clear();
        Ok(())
    }

    fn manifest_key(&self) -> Result<String, String> {
        Ok(self.place.manifest()?.as_str().to_owned())
    }

    /// Flushes the last part and writes the manifest, or answers `None` for a store with no event
    /// that month.
    async fn finish<B: BlobStore>(
        &mut self,
        blobs: &B,
        tenant_id: &str,
        store_id: &str,
        month: ArchiveMonth,
        run_id: &str,
    ) -> Result<Option<Manifest>, String> {
        self.flush(blobs).await?;
        if self.parts.is_empty() {
            return Ok(None);
        }
        let manifest = Manifest {
            format: format::FORMAT.to_owned(),
            tenant_id: tenant_id.to_owned(),
            store_id: store_id.to_owned(),
            month: format!("{:04}-{:02}", month.year(), month.month()),
            run_id: run_id.to_owned(),
            events: self.events,
            max_receipt_number: self.max_receipt_number,
            parts: self.parts.clone(),
        };
        let body = serde_json::to_vec(&manifest).map_err(port)?;
        blobs
            .put(&self.place.manifest()?, &body)
            .await
            .map_err(port)?;
        Ok(Some(manifest))
    }
}

/// Deletes each archive run whose store's keep period has passed, answering how many went.
async fn delete_expired<S: ArchiveRows, B: BlobStore, F: StoreFacts>(
    store: &S,
    blobs: &B,
    policies: &[RetentionPolicyRow],
    stores: &[(String, String)],
    facts: &F,
    today: i64,
    now_ms: i64,
) -> Result<u32, String> {
    let tenants: HashMap<&str, &str> = stores
        .iter()
        .map(|(tenant, store)| (store.as_str(), tenant.as_str()))
        .collect();
    let mut deleted = 0;
    for run in store.live_archive_runs().await.map_err(port)? {
        let tenant = tenants
            .get(run.store_id.as_str())
            .copied()
            .unwrap_or(&run.tenant_id);
        let (country, _) = facts.facts(tenant, &run.store_id).await?;
        let values = policy::resolve(policies, tenant, country.as_deref());
        if !policy::may_delete(run.month, values, today) {
            continue;
        }
        let manifest_key = pos_ports::BlobKey::parse(&run.manifest_key).map_err(port)?;
        if let Some(body) = blobs.get(&manifest_key).await.map_err(port)? {
            let manifest: Manifest = serde_json::from_slice(&body).map_err(port)?;
            for entry in &manifest.parts {
                blobs
                    .delete(&pos_ports::BlobKey::parse(&entry.key).map_err(port)?)
                    .await
                    .map_err(port)?;
            }
        }
        blobs.delete(&manifest_key).await.map_err(port)?;
        store
            .mark_archive_run_deleted(&run.run_id, now_ms)
            .await
            .map_err(port)?;
        deleted += 1;
    }
    Ok(deleted)
}
