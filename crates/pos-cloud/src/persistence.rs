// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Wiring the cloud's persistence seams to their `store-postgres` tables.
//!
//! The `RollupStore` ([ADR-0036](../../../docs/adr/0036-materialised-rollups.md)), `ApiKeyStore`
//! ([ADR-0037](../../../docs/adr/0037-api-keys.md)), `AdminStore`
//! ([ADR-0034](../../../docs/adr/0034-super-admin-auth.md)), `ConfigTreeStore`
//! ([ADR-0033](../../../docs/adr/0033-config-tree.md)), `SubjectStore`
//! ([ADR-0035](../../../docs/adr/0035-retention-and-pii-masking.md)), `WebhookEndpointStore`
//! ([ADR-0032](../../../docs/adr/0032-webhooks.md)), `ReconcileStore`
//! ([ADR-0040](../../../docs/adr/0040-reconciliation.md)), `DeviceProposalStore`
//! ([ADR-0041](../../../docs/adr/0041-device-onboarding.md)), `TranslationStore`
//! ([ADR-0043](../../../docs/adr/0043-translation-grid.md)) and `ActivationCodeStore`
//! ([ADR-0050](../../../docs/adr/0050-activation-code-exchange.md)) traits live here in the cloud, where the
//! handlers that consume them are; the Postgres tables behind them live in `store-postgres`, the
//! cloud's one Postgres adapter ([ADR-0016](../../../docs/adr/0016-postgres-access.md)). This module
//! is the thin seam between the two: it implements each cloud trait for the adapter's query type,
//! turning the plain row the adapter returns into the cloud's domain shape. All SQL stays in the
//! adapter; all domain conversion stays here — the adapter never learns a cloud type, and the cloud
//! never writes SQL.

use std::collections::{BTreeMap, HashSet};

use store_postgres::{
    OrderQueueRow, PendingOrderRow, PostgresConfigTrees, PostgresOrderQueue, PostgresReconcile,
    PostgresStore, PostgresSubjects, SubjectRow,
};

use pos_ports::PortError;
use pos_proto::enums::EdgePlacement;
use pos_proto::ids::{EventId, StoreId, SubjectId, TenantId};
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::WireEnum;

use crate::dashboard::projector::StoreCatalog;
use pos_core::lease::LeaseGeneration;

use crate::fleet::{FleetStoreError, OtaReportStore};
use crate::lease::{
    LeaseBump, LeaseBumpOutcome, LeaseStore, LeaseStoreError, Region, RegionAcknowledgement,
    RegionAcknowledgementError, RegionAcknowledgementStore, RegionWrite, RetireOutcome,
    SettleOutcome,
};
use crate::reconcile::{ReconcileError, ReconcileRun, ReconcileRunStore, ReconcileStore};
use crate::relay::{
    OrderQueueId, OrderQueueStore, OrderRecord, OrderStatus, PendingOrder, QueuedOrderPayload,
    StoreOutcome,
};
use crate::retention::{RetentionError, SubjectRecord, SubjectStore};
// The registry's id parsers and the conditional-write translations moved to pos-cloud-config with
// the registry's impl; every impl here still uses them.

impl StoreCatalog for PostgresStore {
    async fn active_stores(&self) -> Result<Vec<(TenantId, StoreId)>, PortError> {
        self.list_active_stores().await
    }

    async fn stores_to_count(&self) -> Result<Vec<(TenantId, StoreId)>, PortError> {
        self.list_stores_to_count().await
    }

    async fn stores_to_invoice(&self) -> Result<Vec<(TenantId, StoreId)>, PortError> {
        self.list_stores_to_invoice().await
    }
}

/// A row the sweep read, as the record it masks: `fetch_due` and `fetch_expired` return only
/// unmasked rows, so `masked_at` is `None` by construction.
fn unmasked_record(row: &SubjectRow) -> Result<SubjectRecord, RetentionError> {
    let subject_id = row
        .subject_id
        .parse::<Ulid>()
        .map(SubjectId::new)
        .map_err(|_| {
            RetentionError::new(format!("subject id is not a ULID: {}", row.subject_id))
        })?;
    let collected_at = Timestamp::from_milliseconds_since_epoch(row.collected_at_ms)
        .map_err(|_| RetentionError::new("a subject's collected_at is out of range"))?;
    let fields: BTreeMap<String, String> =
        serde_json::from_str(&row.fields_json).map_err(|error| {
            RetentionError::new(format!("decoding a subject's fields failed: {error}"))
        })?;
    Ok(SubjectRecord {
        subject_id,
        collected_at,
        fields,
        masked_at: None,
    })
}

impl SubjectStore for PostgresSubjects {
    async fn due_before(
        &self,
        cutoff: Timestamp,
        limit: u32,
    ) -> Result<Vec<SubjectRecord>, RetentionError> {
        let rows = self
            .fetch_due(cutoff.as_milliseconds_since_epoch(), i64::from(limit))
            .await
            .map_err(|error| RetentionError::new(error.to_string()))?;
        rows.iter().map(unmasked_record).collect()
    }

    async fn expired_by(
        &self,
        now: Timestamp,
        limit: u32,
    ) -> Result<Vec<SubjectRecord>, RetentionError> {
        let rows = self
            .fetch_expired(now.as_milliseconds_since_epoch(), i64::from(limit))
            .await
            .map_err(|error| RetentionError::new(error.to_string()))?;
        rows.iter().map(unmasked_record).collect()
    }

    async fn save_masked(&self, records: &[SubjectRecord]) -> Result<u64, RetentionError> {
        let mut saved: u64 = 0;
        for record in records {
            // A record handed here has been through `SubjectRecord::masked`, so `masked_at` is set; a
            // record without it is not a masking to write, so skip it rather than stamp a guess.
            let Some(masked_at) = record.masked_at else {
                continue;
            };
            let fields_json = serde_json::to_string(&record.fields).map_err(|error| {
                RetentionError::new(format!(
                    "encoding a masked subject's fields failed: {error}"
                ))
            })?;
            let updated = self
                .mask(
                    &record.subject_id.to_string(),
                    &fields_json,
                    masked_at.as_milliseconds_since_epoch(),
                )
                .await
                .map_err(|error| RetentionError::new(error.to_string()))?;
            if updated {
                saved = saved.saturating_add(1);
            }
        }
        Ok(saved)
    }

    async fn fetch(
        &self,
        tenant: TenantId,
        subject_id: SubjectId,
    ) -> Result<Option<SubjectRecord>, RetentionError> {
        let Some(row) = self
            .fetch_one(&subject_id.to_string(), &tenant.to_string())
            .await
            .map_err(|error| RetentionError::new(error.to_string()))?
        else {
            return Ok(None);
        };
        let subject_id = row
            .subject_id
            .parse::<Ulid>()
            .map(SubjectId::new)
            .map_err(|_| {
                RetentionError::new(format!("subject id is not a ULID: {}", row.subject_id))
            })?;
        let collected_at = Timestamp::from_milliseconds_since_epoch(row.collected_at_ms)
            .map_err(|_| RetentionError::new("a subject's collected_at is out of range"))?;
        let masked_at = match row.masked_at_ms {
            Some(ms) => Some(
                Timestamp::from_milliseconds_since_epoch(ms)
                    .map_err(|_| RetentionError::new("a subject's masked_at is out of range"))?,
            ),
            None => None,
        };
        let fields: BTreeMap<String, String> =
            serde_json::from_str(&row.fields_json).map_err(|error| {
                RetentionError::new(format!("decoding a subject's fields failed: {error}"))
            })?;
        Ok(Some(SubjectRecord {
            subject_id,
            collected_at,
            fields,
            masked_at,
        }))
    }
}

impl RegionAcknowledgementStore for PostgresConfigTrees {
    /// Forwards to the adapter's upsert. The country codes go down as the two letters the column
    /// holds, through the same `CountryCode` the store's own region was written with, so the read's
    /// comparison is an equality test rather than a case fold
    /// ([ADR-0114](../../../docs/adr/0114-region-is-required-recorded-visible.md)).
    async fn record(
        &self,
        tenant: TenantId,
        store: StoreId,
        acknowledgement: &RegionAcknowledgement,
    ) -> Result<(), RegionAcknowledgementError> {
        self.record_region_acknowledgement(
            tenant,
            store,
            acknowledgement.profile_country().as_str(),
            acknowledgement.region_country().as_str(),
            acknowledgement.reason(),
            acknowledgement
                .acknowledged_at()
                .as_milliseconds_since_epoch(),
        )
        .await
        .map_err(|error| RegionAcknowledgementError(error.to_string()))
    }

    /// A row whose country codes this build cannot read, or whose stored instant is not a time,
    /// becomes `None` rather than an error — the same posture `Region::stored` takes one table over.
    /// An unreadable answer could not match the store's current pair anyway, so the warning it would
    /// have answered is already back, which is the honest outcome.
    async fn current(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> Result<Option<RegionAcknowledgement>, RegionAcknowledgementError> {
        let stored = self
            .region_acknowledgement(tenant, store)
            .await
            .map_err(|error| RegionAcknowledgementError(error.to_string()))?;
        Ok(stored.and_then(|stored| {
            let at = Timestamp::from_milliseconds_since_epoch(stored.acknowledged_at_ms).ok()?;
            RegionAcknowledgement::stored(
                &stored.profile_country,
                &stored.region_country,
                &stored.reason,
                at,
            )
        }))
    }
}

impl LeaseStore for PostgresConfigTrees {
    async fn highest_receipt_number(
        &self,
        _tenant: TenantId,
        store: StoreId,
    ) -> Result<Option<u64>, LeaseStoreError> {
        // Store ids are unique across tenants, and the stored tenant is the registry's stamp, so the
        // store alone names its log.
        let highest = PostgresConfigTrees::highest_receipt_number(self, store)
            .await
            .map_err(|error| LeaseStoreError::new(error.to_string()))?;
        Ok(highest.and_then(|number| u64::try_from(number).ok()))
    }

    /// Forwards to the adapter's single-statement bump, so two admins replacing a machine at once
    /// serialise on the row rather than racing to the same generation — and so the generation and
    /// the edge placement beside it are written by the same statement
    /// ([ADR-0110](../../../docs/adr/0110-edge-placement-is-a-deployment-axis.md)).
    async fn bump(
        &self,
        tenant: TenantId,
        store: StoreId,
        issued_at: Timestamp,
        edge_placement: Option<EdgePlacement>,
        region: RegionWrite,
        acknowledge_undrained: Option<LeaseGeneration>,
        expected_generation: Option<LeaseGeneration>,
    ) -> Result<LeaseBumpOutcome, LeaseStoreError> {
        // The seam's three cases map one-for-one onto the adapter's, which is the point of both
        // being enums: there is no arm here that could construct a hosted placement with no region.
        let stored_region = match &region {
            RegionWrite::Keep => store_postgres::StoredRegionWrite::Keep,
            RegionWrite::Clear => store_postgres::StoredRegionWrite::Clear,
            RegionWrite::Set(region) => store_postgres::StoredRegionWrite::Set {
                country: region.country_str(),
                label: region.label(),
            },
        };
        let outcome = self
            .bump_store_lease(
                tenant,
                store,
                issued_at.as_milliseconds_since_epoch(),
                edge_placement.map(EdgePlacement::as_wire),
                stored_region,
                acknowledge_undrained.map(stored_generation_out),
                expected_generation.map(stored_generation_out),
            )
            .await
            .map_err(|error| LeaseStoreError::new(error.to_string()))?;
        let stored = match outcome {
            store_postgres::BumpOutcome::Issued(stored) => stored,
            store_postgres::BumpOutcome::VersionMismatch { current } => {
                return Ok(LeaseBumpOutcome::VersionMismatch {
                    current: current.map(stored_lease_generation).transpose()?,
                });
            }
            store_postgres::BumpOutcome::Undrained { superseded } => {
                return Ok(LeaseBumpOutcome::Undrained {
                    superseded: stored_lease_generation(superseded)?,
                });
            }
        };
        // Both columns or neither: the write sets and clears them together, so a row holding one
        // alone is a repair somebody made by hand. Reported as no region rather than as half of
        // one — `Region::stored` then declines a country that is not two letters, on the same
        // posture, because a fleet page must not fail over one bad row.
        let region = match (&stored.region_country, &stored.region_label) {
            (Some(country), Some(label)) => Region::stored(country, label),
            _ => None,
        };
        Ok(LeaseBumpOutcome::Issued(LeaseBump {
            generation: stored_lease_generation(stored.generation)?,
            edge_placement: stored_edge_placement(&stored.edge_placement)?,
            region,
            // Same refusal posture as the generation beside it, and for the same reason: a negative
            // number is not something this cloud ever wrote, so reporting a handover as settled
            // because a corrupt value would not convert is the one answer that must not be given.
            superseded_generation: stored
                .superseded_generation
                .map(stored_lease_generation)
                .transpose()?,
        }))
    }

    async fn current(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> Result<Option<LeaseGeneration>, LeaseStoreError> {
        let stored = self
            .store_lease(tenant, store)
            .await
            .map_err(|error| LeaseStoreError::new(error.to_string()))?;
        stored.map(stored_lease_generation).transpose()
    }

    async fn settle_handover(
        &self,
        tenant: TenantId,
        store: StoreId,
        superseded: LeaseGeneration,
    ) -> Result<SettleOutcome, LeaseStoreError> {
        let outcome = self
            .settle_handover(tenant, store, stored_generation_out(superseded))
            .await
            .map_err(|error| LeaseStoreError::new(error.to_string()))?;
        Ok(match outcome {
            store_postgres::StoredSettle::Settled => SettleOutcome::Settled,
            store_postgres::StoredSettle::NotSuperseded { current } => {
                SettleOutcome::NotSuperseded {
                    current: current.map(stored_lease_generation).transpose()?,
                }
            }
            store_postgres::StoredSettle::NoLease => SettleOutcome::NoLease,
        })
    }

    async fn retire(
        &self,
        tenant: TenantId,
        store: StoreId,
        retired_at: Timestamp,
        retired_by: &str,
    ) -> Result<RetireOutcome, LeaseStoreError> {
        let outcome = self
            .retire_handover(
                tenant,
                store,
                retired_at.as_milliseconds_since_epoch(),
                retired_by,
            )
            .await
            .map_err(|error| LeaseStoreError::new(error.to_string()))?;
        Ok(match outcome {
            store_postgres::StoredRetire::Retired => RetireOutcome::Retired,
            store_postgres::StoredRetire::Undrained { superseded } => RetireOutcome::Undrained {
                superseded: stored_lease_generation(superseded)?,
            },
            store_postgres::StoredRetire::AlreadyRetired { at, by } => {
                RetireOutcome::AlreadyRetired {
                    // A stored instant this cloud wrote itself. If it will not read back, the row
                    // has been tampered with or corrupted — the same posture the generation beside
                    // it takes, and for the same reason: inventing an instant would put a
                    // fabricated decision time in front of a person deciding what to switch off.
                    at: Timestamp::from_milliseconds_since_epoch(at).map_err(|error| {
                        LeaseStoreError::new(format!(
                            "the stored retirement instant is not a time this cloud writes: {error}"
                        ))
                    })?,
                    by,
                }
            }
            store_postgres::StoredRetire::NeverSuperseded => RetireOutcome::NeverSuperseded,
            store_postgres::StoredRetire::Raced => RetireOutcome::Raced,
            store_postgres::StoredRetire::NoLease => RetireOutcome::NoLease,
        })
    }
}

/// A domain generation as the `bigint` the column holds.
///
/// The counterpart to [`stored_lease_generation`]. Saturating rather than fallible because the
/// domain type is a `u64` and the column a signed 64-bit integer: a generation past `i64::MAX` is
/// unreachable in any fleet — it would take one bump per nanosecond for longer than the universe has
/// existed — and a saturating conversion keeps the caller free of an error arm nothing can produce.
fn stored_generation_out(generation: LeaseGeneration) -> i64 {
    i64::try_from(generation.value()).unwrap_or(i64::MAX)
}

/// Reads a stored generation back into the domain's `u64`.
///
/// `bigint` is signed and this cloud is the only writer, so a negative value cannot have been issued
/// — it is a tampered or corrupt row. Refusing it beats clamping: generation `0` is a store's real
/// *first* lease, so a silent clamp would tell every box in the store it had been superseded.
fn stored_lease_generation(value: i64) -> Result<LeaseGeneration, LeaseStoreError> {
    u64::try_from(value)
        .map(LeaseGeneration::new)
        .map_err(|error| {
            LeaseStoreError::new(format!(
                "the stored lease generation is negative, which this cloud never writes: {error}"
            ))
        })
}

/// Reads a stored `EDGE_PLACEMENT_*` token back into the domain's enum
/// ([ADR-0110](../../../docs/adr/0110-edge-placement-is-a-deployment-axis.md)).
///
/// Refusing an unrecognised token rather than degrading it to `UNSPECIFIED` inverts the usual wire
/// rule on purpose, and the reason is which direction the value came from. Tolerating the unknown is
/// how a *receiver* stays compatible with a newer sender; this is a reader of its own database,
/// whose only writer is the statement two functions up, behind a `CHECK` naming the three tokens.
/// A value outside that set is a corrupt or tampered row, and the harm from carrying on is specific:
/// `UNSPECIFIED` renders as "we do not know where this store runs", which the console would show
/// beside "Offline-capable" for a store that is in fact hosted. Saying nothing beats saying the
/// wrong thing about whether a shop can trade with the line down.
fn stored_edge_placement(token: &str) -> Result<EdgePlacement, LeaseStoreError> {
    EdgePlacement::from_wire(token).ok_or_else(|| {
        LeaseStoreError::new(format!(
            "the stored edge placement is not one this build knows: {token}"
        ))
    })
}

impl OtaReportStore for PostgresConfigTrees {
    async fn record_report(
        &self,
        tenant: TenantId,
        store: StoreId,
        installed: &str,
        self_test_passed: Option<bool>,
        reported_at: Timestamp,
    ) -> Result<(), FleetStoreError> {
        self.record_ota_report(
            tenant,
            store,
            installed,
            self_test_passed,
            reported_at.as_milliseconds_since_epoch(),
        )
        .await
        .map_err(|error| FleetStoreError::new(error.to_string()))
    }
}

impl ReconcileStore for PostgresReconcile {
    async fn absent_event_ids(
        &self,
        tenant: TenantId,
        store: StoreId,
        candidates: &[EventId],
    ) -> Result<Vec<EventId>, ReconcileError> {
        let candidate_strings: Vec<String> = candidates.iter().map(ToString::to_string).collect();
        let present: HashSet<String> = self
            .present_event_ids(&tenant.to_string(), &store.to_string(), &candidate_strings)
            .await
            .map_err(|error| ReconcileError::new(error.to_string()))?
            .into_iter()
            .collect();
        // The missing ids are the candidates the log did not return; return them from the caller's own
        // typed list, so no id is re-parsed from a string on the way back out.
        Ok(candidates
            .iter()
            .filter(|id| !present.contains(&id.to_string()))
            .copied()
            .collect())
    }
}

impl ReconcileRunStore for PostgresReconcile {
    async fn record_run(&self, tenant: TenantId, run: &ReconcileRun) -> Result<(), ReconcileError> {
        // Counts are bounded by a reconcile window; clamp the usize→i32 conversion defensively so a
        // pathological manifest records as i32::MAX rather than overflowing.
        let offered = i32::try_from(run.candidates_offered).unwrap_or(i32::MAX);
        let missing = i32::try_from(run.missing_found).unwrap_or(i32::MAX);
        let resent = i32::try_from(run.events_resent).unwrap_or(i32::MAX);
        self.record_reconcile_run(
            &run.run_id,
            &tenant.to_string(),
            &run.store.to_string(),
            (offered, missing, resent),
            run.ran_at.as_milliseconds_since_epoch(),
        )
        .await
        .map_err(|error| ReconcileError::new(error.to_string()))
    }

    async fn list_runs(
        &self,
        tenant: TenantId,
        store: Option<StoreId>,
        limit: u32,
    ) -> Result<Vec<ReconcileRun>, ReconcileError> {
        let store_string = store.map(|id| id.to_string());
        let rows = self
            .list_reconcile_runs(
                &tenant.to_string(),
                store_string.as_deref(),
                i64::from(limit),
            )
            .await
            .map_err(|error| ReconcileError::new(error.to_string()))?;
        rows.into_iter()
            .map(|row| {
                let store = row
                    .store_id
                    .parse::<Ulid>()
                    .map(StoreId::new)
                    .map_err(|_| {
                        ReconcileError::new("a stored reconcile-run store_id is not a ULID")
                    })?;
                let ran_at =
                    Timestamp::from_milliseconds_since_epoch(row.ran_at).map_err(|_| {
                        ReconcileError::new("a stored reconcile-run ran_at is out of range")
                    })?;
                Ok(ReconcileRun {
                    run_id: row.run_id,
                    store,
                    candidates_offered: u32::try_from(row.candidates_offered).unwrap_or(0),
                    missing_found: u32::try_from(row.missing_found).unwrap_or(0),
                    events_resent: u32::try_from(row.events_resent).unwrap_or(0),
                    ran_at,
                })
            })
            .collect()
    }
}

// --- The order relay's queue and store directory (ADR-0061) ------------------------------------

/// Parses the adapter's `queued_id` text back to the cloud's [`OrderQueueId`].
fn parse_queued_id(text: &str) -> Result<OrderQueueId, PortError> {
    text.parse::<Ulid>()
        .map(OrderQueueId::new)
        .map_err(|_ignored| {
            PortError::internal(
                pos_ports::PortName::OrderIn,
                "a queued order id is not a ULID",
            )
        })
}

/// Turns the adapter's status/outcome columns into the cloud's [`OrderStatus`].
fn order_status(row: &OrderQueueRow) -> Result<OrderStatus, PortError> {
    if row.status == "reported" {
        let value = row.outcome.as_ref().ok_or_else(|| {
            PortError::internal(
                pos_ports::PortName::OrderIn,
                "a reported order is missing its stored outcome",
            )
        })?;
        let outcome: StoreOutcome = serde_json::from_value(value.clone()).map_err(|error| {
            PortError::internal(pos_ports::PortName::OrderIn, error.to_string())
        })?;
        Ok(OrderStatus::Reported(outcome))
    } else {
        Ok(OrderStatus::Pending)
    }
}

/// Turns one adapter row into the cloud's [`OrderRecord`].
fn order_record(row: &OrderQueueRow) -> Result<OrderRecord, PortError> {
    Ok(OrderRecord {
        queued_id: parse_queued_id(&row.queued_id)?,
        status: order_status(row)?,
    })
}

impl OrderQueueStore for PostgresOrderQueue {
    async fn enqueue(
        &self,
        tenant: TenantId,
        queued_id: OrderQueueId,
        payload: &QueuedOrderPayload,
        expires_after_secs: Option<u32>,
    ) -> Result<OrderRecord, PortError> {
        let json = serde_json::to_value(payload).map_err(|error| {
            PortError::internal(pos_ports::PortName::OrderIn, error.to_string())
        })?;
        let row = self
            .enqueue(
                &tenant.to_string(),
                &payload.store_id,
                &payload.sales_channel,
                &payload.external_reference,
                &queued_id.to_string(),
                &json,
                expires_after_secs,
            )
            .await?;
        order_record(&row)
    }

    async fn outcome(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        sales_channel: &str,
        external_reference: &str,
    ) -> Result<Option<OrderRecord>, PortError> {
        let row = self
            .outcome(
                &tenant.to_string(),
                &store_id.to_string(),
                sales_channel,
                external_reference,
            )
            .await?;
        row.as_ref().map(order_record).transpose()
    }

    async fn pull_pending(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        limit: u32,
    ) -> Result<Vec<PendingOrder>, PortError> {
        let rows = self
            .pull_pending(&tenant.to_string(), &store_id.to_string(), i64::from(limit))
            .await?;
        rows.into_iter().map(pending_order).collect()
    }

    async fn record_outcome(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        queued_id: OrderQueueId,
        outcome: &StoreOutcome,
    ) -> Result<bool, PortError> {
        let json = serde_json::to_value(outcome).map_err(|error| {
            PortError::internal(pos_ports::PortName::OrderIn, error.to_string())
        })?;
        self.record_outcome(
            &tenant.to_string(),
            &store_id.to_string(),
            &queued_id.to_string(),
            &json,
        )
        .await
    }

    async fn refusal_told(
        &self,
        tenant: TenantId,
        queued_id: OrderQueueId,
    ) -> Result<(), PortError> {
        self.refusal_told(&tenant.to_string(), &queued_id.to_string())
            .await
    }
}

/// Turns one pending adapter row into the cloud's [`PendingOrder`].
fn pending_order(row: PendingOrderRow) -> Result<PendingOrder, PortError> {
    let queued_id = parse_queued_id(&row.queued_id)?;
    let payload: QueuedOrderPayload = serde_json::from_value(row.payload)
        .map_err(|error| PortError::internal(pos_ports::PortName::OrderIn, error.to_string()))?;
    Ok(PendingOrder {
        queued_id,
        payload,
        late: row.late,
    })
}

#[path = "persistence/alerts.rs"]
mod alerts;
#[path = "persistence/anchors.rs"]
mod anchors;
#[path = "persistence/archives.rs"]
mod archives;
#[path = "persistence/change_checks.rs"]
mod change_checks;
#[path = "persistence/commerce.rs"]
mod commerce;
#[path = "persistence/fleet.rs"]
mod fleet;
#[path = "persistence/qr_guest.rs"]
mod qr_guest;
#[path = "persistence/scheduled.rs"]
mod scheduled;
#[path = "persistence/webhooks.rs"]
mod webhooks;

#[cfg(test)]
#[path = "persistence/tests/fleet_row.rs"]
mod fleet_row_tests;
