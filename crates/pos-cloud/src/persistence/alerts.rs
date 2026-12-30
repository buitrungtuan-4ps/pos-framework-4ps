// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The alert seam over its `store-postgres` table
//! ([ADR-0073](../../../../docs/adr/0073-operational-alerts.md)).

use pos_ports::PortError;
use pos_proto::ids::TenantId;
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;
use store_postgres::{AlertRow, PostgresAlerts};

use crate::alerts::{AlertKind, AlertRecord, AlertSeverity, AlertStore, AlertStoreError};

/// Converts one stored `alerts` row into the cloud's [`AlertRecord`]. A malformed id-tenant or an
/// unknown kind is store corruption (this cloud wrote well-formed values) and fails loudly; an
/// undecodable detail or an out-of-range instant fails safe (empty object / epoch) rather than
/// dropping the whole listing, since this is operational telemetry.
fn alert_record(row: AlertRow) -> Result<AlertRecord, AlertStoreError> {
    let tenant_id = match row.tenant_id {
        Some(text) => Some(
            text.parse::<Ulid>()
                .map(TenantId::new)
                .map_err(|_ignored| AlertStoreError::new("an alert tenant id is not a ULID"))?,
        ),
        None => None,
    };
    let kind = AlertKind::parse(&row.kind)
        .ok_or_else(|| AlertStoreError::new(format!("unknown alert kind: {}", row.kind)))?;
    let detail = serde_json::from_str(&row.detail_json)
        .unwrap_or_else(|_ignored| serde_json::Value::Object(serde_json::Map::new()));
    Ok(AlertRecord {
        id: row.id,
        tenant_id,
        kind,
        dedup_key: row.dedup_key,
        severity: AlertSeverity::parse(&row.severity),
        summary: row.summary,
        detail,
        first_seen_at: Timestamp::from_milliseconds_since_epoch(row.first_seen_at_ms)
            .unwrap_or(Timestamp::EPOCH),
        last_seen_at: Timestamp::from_milliseconds_since_epoch(row.last_seen_at_ms)
            .unwrap_or(Timestamp::EPOCH),
        resolved_at: row
            .resolved_at_ms
            .and_then(|ms| Timestamp::from_milliseconds_since_epoch(ms).ok()),
        acknowledged_at: row
            .acknowledged_at_ms
            .and_then(|ms| Timestamp::from_milliseconds_since_epoch(ms).ok()),
    })
}

impl AlertStore for PostgresAlerts {
    async fn upsert(&self, record: &AlertRecord) -> Result<(), AlertStoreError> {
        let tenant = record.tenant_id.map(|tenant| tenant.to_string());
        let detail_json = serde_json::to_string(&record.detail).map_err(|error| {
            AlertStoreError::new(format!("encoding an alert detail failed: {error}"))
        })?;
        self.upsert(
            &record.id,
            tenant.as_deref(),
            record.kind.as_str(),
            &record.dedup_key,
            record.severity.as_str(),
            &record.summary,
            &detail_json,
            record.first_seen_at.as_milliseconds_since_epoch(),
            record.last_seen_at.as_milliseconds_since_epoch(),
        )
        .await
        .map_err(|error| AlertStoreError::new(error.to_string()))
    }

    async fn resolve(&self, id: &str, resolved_at: Timestamp) -> Result<(), AlertStoreError> {
        self.resolve(id, resolved_at.as_milliseconds_since_epoch())
            .await
            .map_err(|error| AlertStoreError::new(error.to_string()))
    }

    async fn acknowledge(
        &self,
        id: &str,
        acknowledged_at: Timestamp,
    ) -> Result<(), AlertStoreError> {
        self.acknowledge(id, acknowledged_at.as_milliseconds_since_epoch())
            .await
            .map_err(|error| AlertStoreError::new(error.to_string()))
    }

    async fn list_active(&self) -> Result<Vec<AlertRecord>, AlertStoreError> {
        alert_records(self.list_active().await)
    }

    async fn list_recent(&self, limit: u32) -> Result<Vec<AlertRecord>, AlertStoreError> {
        alert_records(self.list_recent(i64::from(limit)).await)
    }

    async fn names(&self, ids: &[String]) -> Result<Vec<(String, String)>, AlertStoreError> {
        self.names(ids)
            .await
            .map_err(|error| AlertStoreError::new(error.to_string()))
    }

    async fn list_last_resolved(
        &self,
        kind: AlertKind,
    ) -> Result<Vec<AlertRecord>, AlertStoreError> {
        alert_records(self.list_last_resolved(kind.as_str()).await)
    }
}

/// A read of `alerts` rows as [`AlertRecord`]s, the store failure carried as the seam's error.
fn alert_records(
    rows: Result<Vec<AlertRow>, PortError>,
) -> Result<Vec<AlertRecord>, AlertStoreError> {
    rows.map_err(|error| AlertStoreError::new(error.to_string()))?
        .into_iter()
        .map(alert_record)
        .collect()
}
