// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The rows the job reads and moves, as a seam: `store-postgres` in the cloud, an in-memory fake in
//! the job's own tests. Each call is the adapter's method of the same name.

use core::future::Future;

use pos_proto::envelope::{EventEnvelope, RawPayload};
use store_postgres::{
    ArchiveMonth, ArchiveRunRow, MonthTable, PartitionEnsured, PartitionState, PostgresStore,
    RetentionPolicyRow, StoredEvent,
};

/// The calls the job makes on the cell's database. Every error is a message: the job reports it
/// and retries next pass.
#[expect(
    missing_docs,
    reason = "each is the store-postgres method of the same name, documented there"
)]
pub trait ArchiveRows: Send + Sync {
    fn retention_policies(
        &self,
    ) -> impl Future<Output = Result<Vec<RetentionPolicyRow>, String>> + Send;
    fn registered_stores(
        &self,
    ) -> impl Future<Output = Result<Vec<(String, String)>, String>> + Send;
    fn oldest_business_date(&self) -> impl Future<Output = Result<Option<String>, String>> + Send;
    fn detached_months(&self) -> impl Future<Output = Result<Vec<ArchiveMonth>, String>> + Send;
    fn month_partition_state(
        &self,
        month: ArchiveMonth,
    ) -> impl Future<Output = Result<PartitionState, String>> + Send;
    fn ensure_month_partition(
        &self,
        month: ArchiveMonth,
        lock_timeout_ms: u32,
    ) -> impl Future<Output = Result<PartitionEnsured, String>> + Send;
    /// `false` while the rollup has an event of the month to count.
    fn detach_month_partition(
        &self,
        month: ArchiveMonth,
        lock_timeout_ms: u32,
    ) -> impl Future<Output = Result<bool, String>> + Send;
    fn drop_detached_partition(
        &self,
        month: ArchiveMonth,
    ) -> impl Future<Output = Result<(), String>> + Send;
    fn month_events_page(
        &self,
        table: MonthTable,
        store_id: &str,
        after: Option<&str>,
        limit: i64,
    ) -> impl Future<Output = Result<Vec<StoredEvent>, String>> + Send;
    fn month_row_count(
        &self,
        table: MonthTable,
    ) -> impl Future<Output = Result<i64, String>> + Send;
    fn delete_archived_from_default(
        &self,
        month: ArchiveMonth,
        keys: &[(String, String)],
    ) -> impl Future<Output = Result<u64, String>> + Send;
    fn record_archive_run(
        &self,
        run: &ArchiveRunRow,
    ) -> impl Future<Output = Result<(), String>> + Send;
    fn live_archive_runs(&self) -> impl Future<Output = Result<Vec<ArchiveRunRow>, String>> + Send;
    fn mark_archive_run_deleted(
        &self,
        run_id: &str,
        deleted_time_ms: i64,
    ) -> impl Future<Output = Result<(), String>> + Send;
    fn hold_month(
        &self,
        month: ArchiveMonth,
        hold_until: &str,
    ) -> impl Future<Output = Result<(), String>> + Send;
    fn stamp_restored(
        &self,
        month: ArchiveMonth,
        restored_time_ms: i64,
    ) -> impl Future<Output = Result<(), String>> + Send;
    fn month_hold(
        &self,
        month: ArchiveMonth,
    ) -> impl Future<Output = Result<Option<String>, String>> + Send;
    /// Appends restored envelopes of one store in one transaction, answering how many were new.
    fn append_restored(
        &self,
        batch: &[EventEnvelope<RawPayload>],
    ) -> impl Future<Output = Result<u32, String>> + Send;
}

fn text(error: impl core::fmt::Display) -> String {
    error.to_string()
}

impl ArchiveRows for PostgresStore {
    async fn retention_policies(&self) -> Result<Vec<RetentionPolicyRow>, String> {
        Self::retention_policies(self).await.map_err(text)
    }
    async fn registered_stores(&self) -> Result<Vec<(String, String)>, String> {
        Self::registered_stores(self).await.map_err(text)
    }
    async fn oldest_business_date(&self) -> Result<Option<String>, String> {
        Self::oldest_business_date(self).await.map_err(text)
    }
    async fn detached_months(&self) -> Result<Vec<ArchiveMonth>, String> {
        Self::detached_months(self).await.map_err(text)
    }
    async fn month_partition_state(&self, month: ArchiveMonth) -> Result<PartitionState, String> {
        Self::month_partition_state(self, month).await.map_err(text)
    }
    async fn ensure_month_partition(
        &self,
        month: ArchiveMonth,
        lock_timeout_ms: u32,
    ) -> Result<PartitionEnsured, String> {
        Self::ensure_month_partition(self, month, lock_timeout_ms)
            .await
            .map_err(text)
    }
    async fn detach_month_partition(
        &self,
        month: ArchiveMonth,
        lock_timeout_ms: u32,
    ) -> Result<bool, String> {
        Self::detach_month_partition(self, month, lock_timeout_ms)
            .await
            .map_err(text)
    }
    async fn drop_detached_partition(&self, month: ArchiveMonth) -> Result<(), String> {
        Self::drop_detached_partition(self, month)
            .await
            .map_err(text)
    }
    async fn month_events_page(
        &self,
        table: MonthTable,
        store_id: &str,
        after: Option<&str>,
        limit: i64,
    ) -> Result<Vec<StoredEvent>, String> {
        Self::month_events_page(self, table, store_id, after, limit)
            .await
            .map_err(text)
    }
    async fn month_row_count(&self, table: MonthTable) -> Result<i64, String> {
        Self::month_row_count(self, table).await.map_err(text)
    }
    async fn delete_archived_from_default(
        &self,
        month: ArchiveMonth,
        keys: &[(String, String)],
    ) -> Result<u64, String> {
        Self::delete_archived_from_default(self, month, keys)
            .await
            .map_err(text)
    }
    async fn record_archive_run(&self, run: &ArchiveRunRow) -> Result<(), String> {
        Self::record_archive_run(self, run).await.map_err(text)
    }
    async fn live_archive_runs(&self) -> Result<Vec<ArchiveRunRow>, String> {
        Self::live_archive_runs(self).await.map_err(text)
    }
    async fn mark_archive_run_deleted(
        &self,
        run_id: &str,
        deleted_time_ms: i64,
    ) -> Result<(), String> {
        Self::mark_archive_run_deleted(self, run_id, deleted_time_ms)
            .await
            .map_err(text)
    }
    async fn hold_month(&self, month: ArchiveMonth, hold_until: &str) -> Result<(), String> {
        Self::hold_month(self, month, hold_until)
            .await
            .map_err(text)
    }
    async fn stamp_restored(
        &self,
        month: ArchiveMonth,
        restored_time_ms: i64,
    ) -> Result<(), String> {
        Self::stamp_restored(self, month, restored_time_ms)
            .await
            .map_err(text)
    }
    async fn month_hold(&self, month: ArchiveMonth) -> Result<Option<String>, String> {
        Self::month_hold(self, month).await.map_err(text)
    }
    async fn append_restored(&self, batch: &[EventEnvelope<RawPayload>]) -> Result<u32, String> {
        self.restore_events(batch).await.map_err(text)
    }
}
