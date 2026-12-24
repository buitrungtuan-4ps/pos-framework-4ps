// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The renewal of an activated store server's store-LAN intermediate
//! ([ADR-0281](../../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)
//! decision 2).

use std::path::Path;

use cloud_sync_http::HttpCloudSync;
use pos_ports::key_vault::{KeyVault, SecretName};
use pos_proto::ids::StoreId;
use tokio_rustls::rustls::pki_types::CertificateDer;

use super::{vault_text, wait_for_shutdown};
use crate::cloud_http::{CloudHttpClient, OtaHttpTransport};
use crate::store_lan::{StoreLanKey, chain_path, renew};

/// Spawns the renewal loop, over the box's device credential: the cloud issues an intermediate
/// only to the store server's own credential, never to a store key an administrator issued. Without
/// a credential, a key or a client nothing is spawned, said once, and the store serves HTTP.
pub(super) async fn spawn_renewal<V: KeyVault>(
    store_id: StoreId,
    (cloud_url, roots): (&url::Url, &[CertificateDer<'static>]),
    vault: &V,
    state_dir: &Path,
    shutdown_rx: &tokio::sync::watch::Receiver<bool>,
) {
    let Some(credential) = vault_text(vault, SecretName::DeviceCredential).await else {
        tracing::warn!(
            "no device credential could be read; the store-LAN intermediate is not renewed"
        );
        return;
    };
    let key = match StoreLanKey::load_or_create(vault).await {
        Ok(key) => key,
        Err(error) => {
            tracing::warn!(%error, "no store-LAN key; the store serves HTTP only");
            return;
        }
    };
    let client = match CloudHttpClient::trusting(cloud_url, credential, roots) {
        Ok(client) => client,
        Err(error) => {
            tracing::error!(%error, "the store-LAN renewal client could not be built");
            return;
        }
    };
    tokio::spawn(renew::run(
        HttpCloudSync::new(
            OtaHttpTransport::new(client),
            store_id,
            crate::version::target(),
        ),
        crate::clock::SystemClock,
        store_id,
        key,
        chain_path(state_dir),
        wait_for_shutdown(shutdown_rx.clone()),
    ));
}
