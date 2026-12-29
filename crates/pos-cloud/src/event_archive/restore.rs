// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Bringing an archived month back hot
//! ([ADR-0308](../../../../docs/adr/0308-events-stay-hot-for-a-configured-time-then-a-month-is-archived.md)
//! decision 6).

use pos_ports::{BlobKey, BlobStore};
use pos_proto::envelope::{EventEnvelope, RawPayload};
use store_postgres::ArchiveMonth;

use super::format::{self, Manifest};
use super::rows::ArchiveRows;

/// Events appended per transaction while restoring.
const RESTORE_BATCH: usize = 500;

/// What a restore did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Restored {
    /// Archive runs read.
    pub runs: u32,
    /// Events read from them.
    pub events_read: u64,
    /// Events appended; the rest were already in the log.
    pub events_appended: u64,
}

/// Restores every live archive run of `month` into the log and holds the month hot until
/// `hold_until` (`YYYY-MM-DD`), so the job does not take it out again before then.
///
/// The hold is recorded first, so a pass running meanwhile leaves the month alone, and stamped last, so
/// a restore that failed part way does not read as done (ADR-0357 decision 3). Each part is
/// checked against its manifest before its events are appended, one part in memory at a time, and
/// appending is idempotent by `event_id`, so a restore can be run again after a failure. The month's
/// partition is made waiting at most `lock_timeout_ms` for the log.
///
/// # Errors
///
/// A message naming the run or part that failed.
pub async fn restore_month<S: ArchiveRows, B: BlobStore>(
    store: &S,
    blobs: &B,
    month: ArchiveMonth,
    hold_until: &str,
    now_ms: i64,
    lock_timeout_ms: u32,
) -> Result<Restored, String> {
    store.hold_month(month, hold_until).await?;
    store.ensure_month_partition(month, lock_timeout_ms).await?;
    let mut restored = Restored::default();
    let runs = store.live_archive_runs().await?;
    for run in runs.into_iter().filter(|run| run.month == month) {
        let key = BlobKey::parse(&run.manifest_key).map_err(|error| error.to_string())?;
        let body = blobs
            .get(&key)
            .await
            .map_err(|error| error.to_string())?
            .ok_or_else(|| format!("the manifest {} is missing", run.manifest_key))?;
        let manifest: Manifest =
            serde_json::from_slice(&body).map_err(|error| error.to_string())?;
        restored.runs += 1;
        for entry in &manifest.parts {
            let part_key = BlobKey::parse(&entry.key).map_err(|error| error.to_string())?;
            let bytes = blobs
                .get(&part_key)
                .await
                .map_err(|error| error.to_string())?
                .ok_or_else(|| format!("the part {} is missing", entry.key))?;
            let envelopes = format::decode_part(&bytes, entry)?
                .iter()
                .map(|line| {
                    serde_json::from_str::<EventEnvelope<RawPayload>>(line)
                        .map_err(|error| format!("{}: {error}", entry.key))
                })
                .collect::<Result<Vec<_>, _>>()?;
            restored.events_read += u64::try_from(envelopes.len()).unwrap_or(u64::MAX);
            for batch in envelopes.chunks(RESTORE_BATCH) {
                restored.events_appended += u64::from(store.append_restored(batch).await?);
            }
        }
    }
    store.stamp_restored(month, now_ms).await?;
    Ok(restored)
}
