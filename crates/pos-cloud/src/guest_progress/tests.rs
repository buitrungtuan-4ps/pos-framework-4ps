// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

use std::sync::Arc;

use pos_contract_tests::fixtures;
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::events::{
    SalesOrderConfirmedByStaff, SalesOrderLineFired, SalesOrderOpened, SalesOrderRejectedByStaff,
    SalesTableMerged,
};
use pos_proto::ids::{OrderId, OrderLineId, ReasonCodeId, StationId, StoreId, TableId, TenantId};
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::Open;
use pos_proto::{SalesChannel, Timestamp};

use super::{MemoryProgress, ProgressObserver, ProgressStore};
use crate::cloud::IngestObserver;

fn store() -> StoreId {
    StoreId::new(Ulid::from_u128(7))
}

fn tenant() -> TenantId {
    TenantId::new(Ulid::from_u128(1))
}

fn order(n: u128) -> OrderId {
    OrderId::new(Ulid::from_u128(50 + n))
}

fn opened(seed: u32, n: u128, channel: SalesChannel, table: bool) -> EventEnvelope<RawPayload> {
    fixtures::envelope(
        store(),
        seed,
        &SalesOrderOpened {
            order_id: order(n),
            channel: Open::from_known(channel),
            table_id: table.then(|| TableId::new(Ulid::from_u128(3))),
            guest_count: None,
            package_version_id: None,
            vendor_id: None,
            subject_id: None,
            tab_number: None,
            opened_by_action_id: None,
            order_type: None,
            sale_source: None,
        },
    )
}

fn fired(seed: u32, n: u128) -> EventEnvelope<RawPayload> {
    fixtures::envelope(
        store(),
        seed,
        &SalesOrderLineFired {
            order_id: order(n),
            order_line_id: OrderLineId::new(Ulid::from_u128(900 + u128::from(seed))),
            station_id: StationId::new(Ulid::from_u128(4)),
            fire_time: Timestamp::from_milliseconds_since_epoch(1).expect("an instant"),
        },
    )
}

async fn row(rows: &MemoryProgress, n: u128) -> Option<super::Progress> {
    rows.read(tenant(), store(), order(n)).await.expect("read")
}

#[tokio::test]
async fn only_a_guests_order_at_a_table_gets_a_row() {
    let rows = Arc::new(MemoryProgress::new());
    let observer = ProgressObserver::new(Arc::clone(&rows));
    observer
        .observe(&[
            opened(1, 1, SalesChannel::Qr, true),
            opened(2, 2, SalesChannel::DineIn, true),
            opened(3, 3, SalesChannel::Qr, false),
            fired(4, 2),
        ])
        .await;
    assert!(row(&rows, 1).await.is_some());
    assert!(row(&rows, 2).await.is_none(), "a server's order");
    assert!(row(&rows, 3).await.is_none(), "no table");
}

#[tokio::test]
async fn confirmed_then_fired_and_a_replay_changes_nothing() {
    let rows = Arc::new(MemoryProgress::new());
    let observer = ProgressObserver::new(Arc::clone(&rows));
    let batch = [
        opened(1, 1, SalesChannel::Qr, true),
        fixtures::envelope(
            store(),
            2,
            &SalesOrderConfirmedByStaff { order_id: order(1) },
        ),
        fired(3, 1),
    ];
    observer.observe(&batch).await;
    let first = row(&rows, 1).await.expect("a row");
    assert!(first.confirmed_ms.is_some() && first.sent_ms.is_some());
    observer.observe(&batch).await;
    assert_eq!(row(&rows, 1).await, Some(first));
}

#[tokio::test]
async fn a_refusal_keeps_its_reason() {
    let rows = Arc::new(MemoryProgress::new());
    let reason = ReasonCodeId::new(Ulid::from_u128(77));
    ProgressObserver::new(Arc::clone(&rows))
        .observe(&[
            opened(1, 1, SalesChannel::Qr, true),
            fixtures::envelope(
                store(),
                2,
                &SalesOrderRejectedByStaff {
                    order_id: order(1),
                    reason_code_id: reason,
                },
            ),
        ])
        .await;
    assert_eq!(
        row(&rows, 1).await.and_then(|row| row.refused),
        Some(reason)
    );
}

/// A guest's lines that joined the table's order are sent when the table's order next fires, and
/// not by a fire before they joined.
#[tokio::test]
async fn joined_lines_are_sent_when_the_tables_order_fires_after_the_join() {
    let rows = Arc::new(MemoryProgress::new());
    let observer = ProgressObserver::new(Arc::clone(&rows));
    observer
        .observe(&[
            opened(1, 1, SalesChannel::Qr, true),
            fired(2, 9),
            fixtures::envelope(
                store(),
                3,
                &SalesOrderConfirmedByStaff { order_id: order(1) },
            ),
            fixtures::envelope(
                store(),
                4,
                &SalesTableMerged {
                    target_order_id: order(9),
                    merged_order_id: order(1),
                },
            ),
        ])
        .await;
    assert!(row(&rows, 1).await.expect("a row").sent_ms.is_none());
    observer.observe(&[fired(5, 9)]).await;
    assert!(row(&rows, 1).await.expect("a row").sent_ms.is_some());
}
