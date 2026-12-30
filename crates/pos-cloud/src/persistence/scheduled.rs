// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Scheduled publishes and configuration releases (ADR-0125).

use pos_proto::ids::{StoreId, TenantId};
use pos_proto::ulid::Ulid;
use store_postgres::{
    NewReleaseRow, NewScheduledPublishRow, PostgresConfigReleases, PostgresScheduledPublishes,
    ReleaseRow, ScheduledPublishRow,
};

use crate::releases::{
    NewRelease, Release, ReleaseMoment, ReleaseStatus, ReleaseStore, ReleaseStoreError,
};
use crate::scheduling::{
    NewScheduledPublish, ReleasePair, ScheduledPublish, ScheduledPublishError,
    ScheduledPublishStatus, ScheduledPublishStore,
};

/// Rehydrates a stored scheduled-publish row into the seam's domain type, failing loudly on an id or
/// node this cloud wrote that no longer parses — store corruption, not an absence.
fn scheduled_from_row(row: ScheduledPublishRow) -> Result<ScheduledPublish, ScheduledPublishError> {
    let tenant_id = row
        .tenant_id
        .parse::<Ulid>()
        .map(TenantId::new)
        .map_err(|_ignored| {
            ScheduledPublishError::new("a scheduled publish has a non-ULID tenant")
        })?;
    let store_id = row
        .store_id
        .parse::<Ulid>()
        .map(StoreId::new)
        .map_err(|_ignored| {
            ScheduledPublishError::new("a scheduled publish has a non-ULID store")
        })?;
    let node_value = serde_json::from_str(&row.node_value_json).map_err(|error| {
        ScheduledPublishError::new(format!("a scheduled node is not valid JSON: {error}"))
    })?;
    Ok(ScheduledPublish {
        id: row.id,
        tenant_id,
        store_id,
        node_key: row.node_key,
        node_value,
        effective_at_ms: row.effective_at_ms,
        status: ScheduledPublishStatus::from_wire(&row.status),
        created_at_ms: row.created_at_ms,
        applied_version_id: row.applied_version_id,
        release_id: row.release_id,
        failure: row.failure,
        resolved_timezone: row.resolved_timezone,
    })
}

impl ScheduledPublishStore for PostgresScheduledPublishes {
    async fn schedule(&self, publish: &NewScheduledPublish) -> Result<(), ScheduledPublishError> {
        let node_value_json = serde_json::to_string(&publish.node_value).map_err(|error| {
            ScheduledPublishError::new(format!("could not serialize a scheduled node: {error}"))
        })?;
        let tenant = publish.tenant_id.to_string();
        let store = publish.store_id.to_string();
        let row = NewScheduledPublishRow {
            id: &publish.id,
            tenant_id: &tenant,
            store_id: &store,
            node_key: &publish.node_key,
            node_value_json: &node_value_json,
            effective_at_ms: publish.effective_at_ms,
            created_by: &publish.created_by,
            release_id: publish.release_id.as_deref(),
            resolved_timezone: publish.resolved_timezone.as_deref(),
        };
        self.schedule(&row)
            .await
            .map_err(|error| ScheduledPublishError::new(error.to_string()))
    }

    async fn came_due(&self, since_ms: i64, now_ms: i64) -> Result<bool, ScheduledPublishError> {
        self.came_due(since_ms, now_ms)
            .await
            .map_err(|error| ScheduledPublishError::new(error.to_string()))
    }

    async fn due_stores(
        &self,
        now_ms: i64,
    ) -> Result<Vec<(TenantId, StoreId)>, ScheduledPublishError> {
        let stores = self
            .due_stores(now_ms)
            .await
            .map_err(|error| ScheduledPublishError::new(error.to_string()))?;
        let id = |text: &str| {
            text.parse::<Ulid>().map_err(|_| {
                ScheduledPublishError::new("a scheduled publish names a store that is not an id")
            })
        };
        stores
            .iter()
            .map(|(tenant, store)| Ok((TenantId::new(id(tenant)?), StoreId::new(id(store)?))))
            .collect()
    }

    async fn due(
        &self,
        tenant_id: TenantId,
        store_id: StoreId,
        now_ms: i64,
    ) -> Result<Vec<ScheduledPublish>, ScheduledPublishError> {
        let rows = self
            .due(&tenant_id.to_string(), &store_id.to_string(), now_ms)
            .await
            .map_err(|error| ScheduledPublishError::new(error.to_string()))?;
        rows.into_iter().map(scheduled_from_row).collect()
    }

    async fn list_for_store(
        &self,
        tenant_id: TenantId,
        store_id: StoreId,
    ) -> Result<Vec<ScheduledPublish>, ScheduledPublishError> {
        let rows = self
            .list_for_store(&tenant_id.to_string(), &store_id.to_string())
            .await
            .map_err(|error| ScheduledPublishError::new(error.to_string()))?;
        rows.into_iter().map(scheduled_from_row).collect()
    }

    async fn cancel(&self, tenant_id: TenantId, id: &str) -> Result<bool, ScheduledPublishError> {
        self.cancel(&tenant_id.to_string(), id)
            .await
            .map_err(|error| ScheduledPublishError::new(error.to_string()))
    }

    async fn mark_applied(&self, id: &str, version_id: &str) -> Result<(), ScheduledPublishError> {
        self.mark_applied(id, version_id)
            .await
            .map_err(|error| ScheduledPublishError::new(error.to_string()))
    }

    async fn mark_failed(&self, id: &str, failure: &str) -> Result<(), ScheduledPublishError> {
        self.mark_failed(id, failure)
            .await
            .map_err(|error| ScheduledPublishError::new(error.to_string()))
    }

    async fn list_for_release(
        &self,
        tenant_id: TenantId,
        release_id: &str,
    ) -> Result<Vec<ReleasePair>, ScheduledPublishError> {
        let rows = self
            .list_for_release(&tenant_id.to_string(), release_id)
            .await
            .map_err(|error| ScheduledPublishError::new(error.to_string()))?;
        rows.into_iter()
            .map(|row| {
                let store_id = row.store_id.parse::<Ulid>().map_err(|_| {
                    ScheduledPublishError::new("a release's pair names a store that is not an id")
                })?;
                Ok(ReleasePair {
                    id: row.id,
                    store_id: StoreId::new(store_id),
                    node_key: row.node_key,
                    effective_at_ms: row.effective_at_ms,
                    status: ScheduledPublishStatus::from_wire(&row.status),
                    applied_version_id: row.applied_version_id,
                    failure: row.failure,
                    resolved_timezone: row.resolved_timezone,
                })
            })
            .collect()
    }
}

/// Rehydrates a stored release row into the seam's domain type.
///
/// The moment is reconstructed from the three columns rather than stored as one, and the
/// reconstruction is where the two kinds stay distinguishable: a wall-clock release carries a local
/// date and time whose instants live per store on its pairs; an instant release carries one moment
/// for the fleet. A row with neither is a `draft` nobody has timed yet, which is an ordinary state —
/// a release across nine nodes and forty stores is assembled over minutes.
///
/// A half-written wall clock (a date and no time, or the reverse) reads as *untimed* rather than as
/// a guess, because guessing midnight would schedule a publish at an hour nobody chose.
fn release_from_row(row: ReleaseRow) -> Result<Release, ReleaseStoreError> {
    let tenant_id = row
        .tenant_id
        .parse::<Ulid>()
        .map(TenantId::new)
        .map_err(|_ignored| ReleaseStoreError::new("a release has a non-ULID tenant"))?;
    let moment = match (row.wall_clock_date, row.wall_clock_time, row.instant_at_ms) {
        (Some(date), Some(time), _) => Some(ReleaseMoment::WallClock { date, time }),
        (_, _, Some(at_ms)) => Some(ReleaseMoment::Instant(at_ms)),
        _ => None,
    };
    Ok(Release {
        id: row.id,
        tenant_id,
        name: row.name,
        status: ReleaseStatus::from_wire(&row.status),
        target_group_id: row.target_group_id,
        moment,
        created_by: row.created_by,
        created_at_ms: row.created_at_ms,
        updated_at_ms: row.updated_at_ms,
    })
}

impl ReleaseStore for PostgresConfigReleases {
    async fn create(&self, release: &NewRelease) -> Result<(), ReleaseStoreError> {
        let tenant = release.tenant_id.to_string();
        // The moment splits back into the columns it is stored as. A draft with no moment writes
        // three nulls, which is what "not timed yet" looks like on the way back in too.
        let (wall_clock_date, wall_clock_time, instant_at_ms) = match &release.moment {
            Some(ReleaseMoment::WallClock { date, time }) => {
                (Some(date.clone()), Some(time.clone()), None)
            }
            Some(ReleaseMoment::Instant(at_ms)) => (None, None, Some(*at_ms)),
            None => (None, None, None),
        };
        let row = NewReleaseRow {
            id: &release.id,
            tenant_id: &tenant,
            name: &release.name,
            // Every release starts as a draft, whatever it was given: nothing fires until an
            // operator says so (ADR-0125 §4).
            status: ReleaseStatus::Draft.as_wire(),
            target_group_id: release.target_group_id.as_deref(),
            wall_clock_date: wall_clock_date.as_deref(),
            wall_clock_time: wall_clock_time.as_deref(),
            instant_at_ms,
            created_by: &release.created_by,
        };
        self.create(&row)
            .await
            .map_err(|error| ReleaseStoreError::new(error.to_string()))
    }

    async fn list_for_tenant(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<Release>, ReleaseStoreError> {
        let rows = self
            .list_for_tenant(&tenant_id.to_string())
            .await
            .map_err(|error| ReleaseStoreError::new(error.to_string()))?;
        rows.into_iter().map(release_from_row).collect()
    }

    async fn fetch_one(
        &self,
        tenant_id: TenantId,
        id: &str,
    ) -> Result<Option<Release>, ReleaseStoreError> {
        let row = self
            .fetch_one(&tenant_id.to_string(), id)
            .await
            .map_err(|error| ReleaseStoreError::new(error.to_string()))?;
        row.map(release_from_row).transpose()
    }

    async fn set_status(
        &self,
        tenant_id: TenantId,
        id: &str,
        status: ReleaseStatus,
    ) -> Result<bool, ReleaseStoreError> {
        self.set_status(&tenant_id.to_string(), id, status.as_wire())
            .await
            .map_err(|error| ReleaseStoreError::new(error.to_string()))
    }

    async fn in_flight(&self) -> Result<Vec<Release>, ReleaseStoreError> {
        let rows = self
            .in_flight()
            .await
            .map_err(|error| ReleaseStoreError::new(error.to_string()))?;
        rows.into_iter().map(release_from_row).collect()
    }
}
