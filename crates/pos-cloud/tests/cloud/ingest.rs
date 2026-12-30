// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The application spine, exercised directly with no HTTP: ingest and the rollup fold.

use std::sync::Arc;

use pos_cloud::{Cloud, IngestOutcome, StoreOwner, StoreOwners};
use pos_contract_tests::fixtures;
use pos_fakes::FakeStore;
use pos_ports::PortError;
use pos_ports::event_store::{EventQuery, EventStore};
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::ids::{BrandId, StoreId, TenantId};
use pos_proto::ulid::Ulid;

use crate::{dated, store_id};

/// Reads a fake store's whole log back, for asserting on what was actually written.
pub(crate) async fn read_back(store: &FakeStore) -> Vec<EventEnvelope<RawPayload>> {
    let page = core::num::NonZeroU32::new(64).expect("positive");
    EventStore::read(store, &EventQuery::first(store_id(), page))
        .await
        .expect("read back")
}

/// A registry that answers for one store and nothing else (ADR-0101).
#[derive(Debug)]
pub(crate) struct FakeOwners {
    pub(crate) store: StoreId,
    pub(crate) owner: StoreOwner,
}

impl StoreOwners for FakeOwners {
    fn owner_of(
        &self,
        store_id: StoreId,
    ) -> pos_ports::dynamic::BoxFuture<'_, Result<Option<StoreOwner>, PortError>> {
        let answer = (store_id == self.store).then_some(self.owner);
        Box::pin(async move { Ok(answer) })
    }
}

#[tokio::test]
async fn an_ingested_event_is_filed_under_the_registrys_tenant_not_the_one_it_claimed() {
    // production-readiness S2 / ADR-0101. Every store in the fleet stamped `ULID(1)` for tenant and
    // brand, so the column row-level isolation is defined on held one constant fleet-wide. The stamp
    // is what makes it mean something.
    let real_tenant = TenantId::new(Ulid::from_u128(0x7E_4A_47));
    let real_brand = BrandId::new(Ulid::from_u128(0xB_4A_4D));
    let cloud = Cloud::with_store_owners(
        FakeStore::new(),
        Arc::new(FakeOwners {
            store: store_id(),
            owner: StoreOwner {
                tenant_id: real_tenant,
                brand_id: real_brand,
            },
        }),
    );

    let events = fixtures::activations(store_id(), 1, 2);
    assert_ne!(
        events[0].tenant_id, real_tenant,
        "the fixture claims something else, which is the point"
    );

    cloud.ingest(&events).await.expect("ingest");

    let stored = read_back(cloud.store()).await;
    assert_eq!(stored.len(), 2);
    for event in &stored {
        assert_eq!(event.tenant_id, real_tenant);
        assert_eq!(event.brand_id, real_brand);
    }
}

#[tokio::test]
async fn an_event_from_a_store_the_registry_does_not_know_is_kept_rather_than_lost() {
    // A provisioned store has a registry row by construction, so this is a diagnostic, not a path.
    // Refusing would stall the fleet's ingest behind one lookup; dropping would turn a provisioning
    // bug into lost trading history. It keeps its own claim, and the warning names the store.
    let stranger = StoreId::new(Ulid::from_u128(0x5_7A_46));
    let cloud = Cloud::with_store_owners(
        FakeStore::new(),
        Arc::new(FakeOwners {
            store: stranger,
            owner: StoreOwner {
                tenant_id: TenantId::new(Ulid::from_u128(1)),
                brand_id: BrandId::new(Ulid::from_u128(1)),
            },
        }),
    );

    let events = fixtures::activations(store_id(), 1, 1);
    let claimed = events[0].tenant_id;
    let outcome = cloud.ingest(&events).await.expect("ingest");

    assert_eq!(outcome.appended, 1, "the event is stored, not dropped");
    let stored = read_back(cloud.store()).await;
    assert_eq!(stored.first().map(|event| event.tenant_id), Some(claimed));
}

#[tokio::test]
async fn ingest_is_idempotent_by_event_id() {
    let cloud = Cloud::new(FakeStore::new());
    let events = fixtures::activations(store_id(), 1, 4);

    let first = cloud.ingest(&events).await.expect("first ingest");
    assert_eq!(
        first,
        IngestOutcome {
            appended: 4,
            duplicates: 0
        }
    );

    // At-least-once delivery replays this batch; the cloud must store nothing and report duplicates.
    let second = cloud.ingest(&events).await.expect("replayed ingest");
    assert_eq!(
        second,
        IngestOutcome {
            appended: 0,
            duplicates: 4
        }
    );

    let total: u64 = cloud
        .daily_rollups(store_id())
        .await
        .expect("rollups")
        .iter()
        .map(|day| day.total_events)
        .sum();
    assert_eq!(total, 4, "a replay must not grow the log");
}

#[tokio::test]
async fn rollups_fold_events_by_trading_day_and_type() {
    let cloud = Cloud::new(FakeStore::new());
    cloud
        .ingest(&dated(1, 3, 2026, 3, 15))
        .await
        .expect("march ingest");
    cloud
        .ingest(&dated(100, 2, 2026, 7, 1))
        .await
        .expect("july ingest");

    let rollups = cloud.daily_rollups(store_id()).await.expect("rollups");
    assert_eq!(rollups.len(), 2, "two distinct trading days");

    let march = &rollups[0];
    assert_eq!(march.business_date, "2026-03-15");
    assert_eq!(march.total_events, 3);
    // Every activation carries the same event type, so it is the only key, counted three times.
    assert_eq!(
        march.by_type.get("device.activation.completed"),
        Some(&3),
        "counts are folded per event type"
    );

    let july = &rollups[1];
    assert_eq!(july.business_date, "2026-07-01");
    assert_eq!(july.total_events, 2);
}
