// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! How long events stay hot in PostgreSQL, and what happens to a month after
//! ([ADR-0308](../../../docs/adr/0308-events-stay-hot-for-a-configured-time-then-a-month-is-archived.md)).
//!
//! Every interval the job keeps this month's and the next months' partitions in place. Only with
//! `[event_archive] enabled = true` and an `[artifacts]` object store does it also archive and
//! delete, and only as far as the policy rows allow:
//!
//! - **How long** is `event_retention_policies`, per cell, country, tenant or tenant in a country,
//!   in the cell's database. The longest value that applies to a store wins. No value means never.
//!   No figure is set in code: legal periods differ per country and are legal's to set.
//! - **When a month leaves**: once every registered store is past its hot months and its own edge
//!   log window. The month goes to the object store first, is read back, is recorded, and only then
//!   leaves PostgreSQL.
//! - **Deletion**: only an archive whose store has a keep period configured, once that period has
//!   passed.
//! - **Restore** ([`restore::restore_month`]) appends a month back and holds it hot.

pub mod format;
#[cfg(test)]
mod job_tests;
pub mod pass;
pub mod policy;
pub mod restore;
pub mod rows;

use core::future::Future;
use core::time::Duration;

use pos_ports::BlobStore;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::retention::PublishedRetention;
use serde::Deserialize;
use store_postgres::PostgresStore;

use crate::config_tree::ConfigTreeStore;

/// The days a store's edge keeps a synced event when its configuration says nothing, as the edge
/// itself assumes (ADR-0145 decision 3).
pub const EDGE_LOG_DAYS_UNPUBLISHED: u32 =
    pos_proto::retention::DEFAULT_EVENT_LOG_DAYS as u32;

/// `[event_archive]` in `cloud.toml`: how the job runs. How long events stay is not here; it is
/// the policy rows' to say.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct EventArchiveConfig {
    /// Whether months are archived and archives deleted at all. Off by default.
    pub enabled: bool,
    /// Seconds between passes. Daily by default.
    pub interval_secs: u64,
    /// Months of partitions kept ahead beyond this one; `0` turns partition upkeep off.
    pub partitions_ahead: u8,
    /// Events per archive part, and per database page.
    pub part_events: u32,
    /// The first segment of every archive key in the object store.
    pub prefix: String,
    /// How long making or detaching a partition may wait for its lock before the pass gives up until next time.
    pub lock_timeout_ms: u32,
}

impl Default for EventArchiveConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_secs: 24 * 60 * 60,
            partitions_ahead: 2,
            part_events: 50_000,
            prefix: "events".to_owned(),
            lock_timeout_ms: 5_000,
        }
    }
}

impl EventArchiveConfig {
    /// Refuses values the job cannot run with, naming the field.
    ///
    /// # Errors
    ///
    /// A message beginning with the field's name.
    pub fn validate(&self) -> Result<(), String> {
        if !(60..=7 * 24 * 60 * 60).contains(&self.interval_secs) {
            return Err("event_archive.interval_secs must be from 60 to 604800".to_owned());
        }
        if self.partitions_ahead > 24 {
            return Err("event_archive.partitions_ahead must be at most 24".to_owned());
        }
        if !(1_000..=1_000_000).contains(&self.part_events) {
            return Err("event_archive.part_events must be from 1000 to 1000000".to_owned());
        }
        if pos_ports::BlobKey::parse(&self.prefix).is_err() || self.prefix.contains('/') {
            return Err("event_archive.prefix must be one object-store key segment".to_owned());
        }
        if !(100..=60_000).contains(&self.lock_timeout_ms) {
            return Err("event_archive.lock_timeout_ms must be from 100 to 60000".to_owned());
        }
        Ok(())
    }
}

/// What the job needs to know about a store beyond the registry.
pub trait StoreFacts: Send + Sync {
    /// The store's published country (ISO 3166-1 alpha-2), if any, and how many days its edge keeps
    /// a synced event.
    fn facts(
        &self,
        tenant_id: &str,
        store_id: &str,
    ) -> impl Future<Output = Result<(Option<String>, u32), String>> + Send;
}

/// [`StoreFacts`] read from each store's published configuration: the `locale` node's country and
/// the `retention` node's `event_log_days`.
#[derive(Clone, Debug)]
pub struct PublishedFacts<T>(pub T);

impl<T: ConfigTreeStore + Send + Sync> StoreFacts for PublishedFacts<T> {
    async fn facts(
        &self,
        tenant_id: &str,
        store_id: &str,
    ) -> Result<(Option<String>, u32), String> {
        let (Ok(tenant), Ok(store)) = (tenant_id.parse::<TenantId>(), store_id.parse::<StoreId>())
        else {
            return Ok((None, EDGE_LOG_DAYS_UNPUBLISHED));
        };
        let Some(tree) = self
            .0
            .load(tenant, store)
            .await
            .map_err(|error| error.to_string())?
        else {
            return Ok((None, EDGE_LOG_DAYS_UNPUBLISHED));
        };
        let country = crate::http::locale_node::published_country(&tree.record)
            .map(|code| code.as_str().to_owned());
        let edge_days = tree
            .record
            .effective()
            .get(PublishedRetention::NODE)
            .and_then(PublishedRetention::read)
            .and_then(|node| node.event_log_days())
            .map_or(EDGE_LOG_DAYS_UNPUBLISHED, u32::from);
        Ok((country, edge_days))
    }
}

/// Days since 1970-01-01 of an instant, in UTC.
#[must_use]
pub fn day_of(milliseconds: i64) -> i64 {
    milliseconds.div_euclid(24 * 60 * 60 * 1_000)
}

/// Runs a pass every `config.interval_secs` until `shutdown`, recording each pass's health.
pub async fn run<B, F, C, H>(
    store: PostgresStore,
    blobs: Option<B>,
    facts: F,
    config: EventArchiveConfig,
    clock: C,
    health: H,
    shutdown: impl Future<Output = ()>,
) where
    B: BlobStore,
    F: StoreFacts,
    C: ClockSource,
    H: crate::health::TaskHealthStore,
{
    tokio::pin!(shutdown);
    let interval = Duration::from_secs(config.interval_secs);
    loop {
        let now = clock.now().as_milliseconds_since_epoch();
        let outcome =
            pass::run_pass(&store, blobs.as_ref(), &facts, &config, day_of(now), now).await;
        let detail = match outcome {
            Ok(report) => {
                if report.months_archived > 0 || report.runs_deleted > 0 {
                    tracing::info!(
                        months_archived = report.months_archived,
                        events_archived = report.events_archived,
                        runs_deleted = report.runs_deleted,
                        "event archive pass moved months out of the log"
                    );
                }
                crate::health::tick_detail(
                    true,
                    config.interval_secs,
                    serde_json::to_value(&report).unwrap_or_default(),
                )
            }
            Err(error) => {
                tracing::error!(%error, "event archive pass failed; will retry next interval");
                crate::health::tick_detail(false, config.interval_secs, serde_json::json!({}))
            }
        };
        if let Err(error) = health
            .record_tick(crate::health::EVENT_ARCHIVE, clock.now(), &detail)
            .await
        {
            tracing::warn!(%error, "recording event archive health failed");
        }
        tokio::select! {
            biased;
            () = &mut shutdown => return,
            () = tokio::time::sleep(interval) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_archive_nothing_and_validate() {
        let config = EventArchiveConfig::default();
        assert!(!config.enabled, "off unless an operator turns it on");
        assert_eq!(config.validate(), Ok(()));
    }

    #[test]
    fn a_bad_value_is_refused_by_name() {
        let refused = |config: EventArchiveConfig| config.validate().err().unwrap_or_default();
        assert!(
            refused(EventArchiveConfig {
                part_events: 1,
                ..Default::default()
            })
            .starts_with("event_archive.part_events")
        );
        assert!(
            refused(EventArchiveConfig {
                prefix: "a/b".to_owned(),
                ..Default::default()
            })
            .starts_with("event_archive.prefix")
        );
        assert!(
            refused(EventArchiveConfig {
                interval_secs: 0,
                ..Default::default()
            })
            .starts_with("event_archive.interval_secs")
        );
    }

    #[test]
    fn a_day_is_counted_in_utc() {
        assert_eq!(day_of(0), 0);
        assert_eq!(day_of(-1), -1);
        assert_eq!(day_of(20_812 * 86_400_000 + 5), 20_812);
    }
}
