// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a heartbeat says of the outbox: how much waits in it, and when nothing did
//! ([ADR-0385](../../../docs/adr/0385-a-report-is-live-says-up-to-when-it-is-complete-and-is-checked-against-the-log.md)
//! decision 4). A batch of events says the same of itself (`cloud_sync_http::HttpLink::for_the_outbox`).

use core::num::NonZeroU32;
use std::sync::Arc;

use pos_edge_app::store::EdgeStore;
use pos_ports::event_store::LogPosition;
use pos_proto::ids::EventId;
use pos_proto::ulid::Ulid;

use crate::app::Edge;

/// The store looked, and had nothing left to send
/// ([ADR-0385](../../../docs/adr/0385-a-report-is-live-says-up-to-when-it-is-complete-and-is-checked-against-the-log.md)
/// decision 4). Everything it had committed by `looked` is acknowledged, `last_event_id` the last of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AllSent {
    /// When it began to look, by the running clock no one can set.
    pub looked: tokio::time::Instant,
    /// The last event it had committed, or `None` for a store that has committed none.
    pub last_event_id: Option<EventId>,
}

impl AllSent {
    /// The heartbeat body's `all_sent` field. The age counts the longest the request may take on its way, so
    /// the cloud never reads it as younger than it is.
    pub(crate) fn to_json(self) -> serde_json::Value {
        let age = self.looked.elapsed() + cloud_sync_http::REQUEST_TIMEOUT;
        let age_ms = u64::try_from(age.as_millis()).unwrap_or(u64::MAX);
        match self.last_event_id {
            Some(id) => serde_json::json!({ "age_ms": age_ms, "last_event_id": id.to_string() }),
            None => serde_json::json!({ "age_ms": age_ms }),
        }
    }
}

/// Whether nothing waits to be sent, and the last event committed. The last event is read before the outbox:
/// one committed in between waits, or was sent, and either way nothing claimed here is missing.
pub(crate) async fn all_sent<S>(edge: &Edge<S>) -> Option<AllSent>
where
    S: EdgeStore + Send + Sync,
{
    let looked = tokio::time::Instant::now();
    let (store, store_id) = (edge.store(), edge.store_id());
    let read = async {
        let last = match store.chain_head(store_id).await? {
            None => None,
            Some(head) => {
                let before = LogPosition {
                    position: head.seq.saturating_sub(1),
                    event_id: EventId::new(Ulid::from_u128(u128::MAX)),
                };
                let last = store.read_committed(store_id, Some(before), NonZeroU32::MIN);
                match last.await?.first() {
                    Some(event) => Some(event.envelope.event_id),
                    // Sent long ago and no longer kept: there is no event to name.
                    None => return Ok(None),
                }
            }
        };
        let waiting = store.outbox_depth(store_id).await?;
        Ok::<_, pos_ports::PortError>((waiting == 0).then_some(AllSent {
            looked,
            last_event_id: last,
        }))
    };
    read.await.unwrap_or_else(|error| {
        tracing::warn!(%error, "could not read whether everything is sent; the heartbeat does not say");
        None
    })
}

/// How far behind the store's event publishing is, or `None` if its log could not be read.
///
/// Deliberately not "0 on failure": zero is the *good* answer, so reporting it for a store whose log
/// is unreadable would report the healthiest possible state for the least healthy one.
pub(crate) async fn outbox_depth<S>(edge: &Arc<Edge<S>>) -> Option<u64>
where
    S: EdgeStore + Send + Sync,
{
    match edge.store().outbox_depth(edge.store_id()).await {
        Ok(depth) => {
            // The same depth the status bar grades (ADR-0137): recording it here is what logs a
            // threshold crossing on a box nobody is looking at.
            edge.sync().record_depth(depth, tokio::time::Instant::now());
            Some(depth)
        }
        Err(error) => {
            tracing::warn!(%error, "could not read the outbox depth; the heartbeat reports none");
            None
        }
    }
}
