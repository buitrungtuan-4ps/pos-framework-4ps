// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The event rail an activated store publishes its outbox on.

use std::sync::Arc;

use cloud_sync_http::{CloudConnection, HttpLink};
use pos_ports::key_vault::{KeyVault, SecretName};

use super::{vault_text, wait_for_shutdown};
use crate::app::Edge;
use crate::cloud_http::CloudHttpClient;
use crate::event_publish::EventPublisher;
use pos_edge_app::store::EdgeStore;

/// Spawns the event-publish loop for an activated store
/// ([ADR-0087](../../../../docs/adr/0087-edge-relay-and-event-publish.md)), over HTTPS to the cloud's own
/// `/sync/stores/{store_id}/events`
/// ([ADR-0143](../../../../docs/adr/0143-the-device-credential-syncs-and-events-travel-over-https.md)).
///
/// It presents the box's device credential even when a store key is set for the `/sync` loops, because
/// only the device credential is certain to carry `publish_events`: a store key issued before that scope
/// existed holds `read_config` and `relay_orders` alone. The cloud refuses a batch that names any store
/// but this one. The store trades either way, and its outbox holds until the cloud takes it.
pub(super) async fn spawn_event_publish<S, V>(
    edge: &Arc<Edge<S>>,
    cloud: &CloudConnection,
    vault: &V,
    shutdown_rx: &tokio::sync::watch::Receiver<bool>,
) -> Option<tokio::task::JoinHandle<()>>
where
    S: EdgeStore + Send + Sync + 'static,
    V: KeyVault,
{
    let Some(credential) = vault_text(vault, SecretName::DeviceCredential).await else {
        tracing::warn!(
            "no device credential could be read from the vault; the outbox is not being published \
             (the store still trades and keeps every event)"
        );
        return None;
    };
    let client = CloudHttpClient::over(cloud, credential);
    let handle = spawn_publisher(
        edge,
        HttpLink::new(client, edge.store_id()).for_the_outbox(),
        shutdown_rx,
    );
    tracing::info!("event publish enabled over HTTPS: the outbox is draining to the cloud");
    Some(handle)
}

/// Starts the publish loop over `link`.
///
/// The handle is kept, not dropped. A stop asks this loop for one last drain, and a drain nobody
/// waits for is a drain that does not happen: `serve_until` returns as soon as `axum::serve` has
/// finished, and the runtime it returns into stops polling every detached task. On a placement that
/// is torn down rather than restarted, those unpublished events go with the volume
/// ([ADR-0110](../../../../docs/adr/0110-edge-placement-is-a-deployment-axis.md)).
fn spawn_publisher<S, L>(
    edge: &Arc<Edge<S>>,
    link: L,
    shutdown_rx: &tokio::sync::watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()>
where
    S: EdgeStore + Send + Sync + 'static,
    L: pos_ports::message_link::MessageLink + 'static,
{
    // The release the store is running, stamped at build time (R1b). Was `CARGO_PKG_VERSION`,
    // which is `0.0.0` in every artifact — so every store told the cloud the same thing and the
    // OTA progress model could not tell one release from another.
    let publisher = EventPublisher::new(Arc::clone(edge), link, crate::version::tag());
    tokio::spawn(publisher.run(wait_for_shutdown(shutdown_rx.clone())))
}
