// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Counting the cloud's outbox by event type
//! ([ADR-0264](../../../../docs/adr/0264-the-outbox-counts-the-bills-waiting-to-be-sent.md)).
//!
//! By the envelope's own `event_type`: the cloud's outbox is the relay's, drained continuously, so
//! it stays shallow and needs no column of its own.

use pos_ports::PortError;
use pos_proto::events::EventType;
use pos_proto::ids::StoreId;

use crate::store::{PostgresStore, pool_unavailable, unavailable};

/// How many events of `event_type` wait in `store_id`'s outbox.
pub(crate) async fn depth_of(
    store: &PostgresStore,
    store_id: StoreId,
    event_type: EventType,
) -> Result<u64, PortError> {
    let connection = store.pool.get().await.map_err(pool_unavailable)?;
    let row = connection
        .query_one(
            "SELECT count(*) FROM event_outbox WHERE store_id = $1 \
             AND envelope->>'event_type' = $2",
            &[&store_id.to_string(), &event_type.as_str()],
        )
        .await
        .map_err(unavailable)?;
    let count: i64 = row.get(0);
    Ok(u64::try_from(count).unwrap_or(0))
}
