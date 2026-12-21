// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store-LAN HTTPS port beside the HTTP one
//! ([ADR-0281](../../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)),
//! composed onto what [`super::compose`] built: `/api/pair/ca` on both ports, which transport each
//! paired device used, the HTTP port's narrowing under `REQUIRED`, and the supervisor that keeps the
//! HTTPS port open while the mode and a certificate allow.

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use pos_ports::key_vault::KeyVault;
use pos_proto::ClockSource as _;
use pos_proto::store_lan::StoreLanTlsMode;

use crate::clock::SystemClock;
use crate::config::EdgeConfig;
use crate::store_lan::devices::{DeviceTransports, Transport};
use crate::store_lan::leaf::LanNames;
use crate::store_lan::serve::{HttpsPlan, StoreLanStatus};
use crate::store_lan::{StoreLanKey, chain_path, demo, http_side};

/// What the HTTPS side reads from `config.toml`, taken before the configuration moves.
#[derive(Clone, Debug)]
pub(super) struct HttpsBits {
    https_bind: SocketAddr,
    store_id: String,
    names_from: (Option<IpAddr>, IpAddr),
    state_dir: PathBuf,
}

impl HttpsBits {
    pub(super) fn of(config: &EdgeConfig) -> Self {
        Self {
            https_bind: config.https_bind,
            store_id: config.store_id.to_string(),
            names_from: (config.advertised_host(), config.bind.ip()),
            state_dir: crate::state_access::state_dir(&config.store_path),
        }
    }

    /// The plan for an activated store server: its own key from `vault`, and the chain file in its
    /// state directory. `None`, said once, when the vault cannot keep a key.
    pub(super) async fn plan<V: KeyVault>(&self, vault: &V) -> Option<HttpsPlan> {
        match StoreLanKey::load_or_create(vault).await {
            Ok(key) => Some(self.with_key(key, chain_path(&self.state_dir), None)),
            Err(error) => {
                tracing::warn!(%error, "no store-LAN key; the store serves HTTP only");
                None
            }
        }
    }

    /// The demonstration store's plan, when `POS_EDGE_DEMO_HTTPS_BIND` names an address: a key
    /// and a chain made now ([`demo`]), on loopback. A store with a cloud never asks for it.
    pub(super) fn demo_plan(&self) -> Option<HttpsPlan> {
        let bind: SocketAddr = std::env::var("POS_EDGE_DEMO_HTTPS_BIND")
            .ok()?
            .parse()
            .ok()?;
        let key = StoreLanKey::ephemeral().ok()?;
        let now_secs = SystemClock
            .now()
            .as_milliseconds_since_epoch()
            .div_euclid(1000);
        let chain = demo::throwaway_chain(&key, &self.store_id, now_secs).ok()?;
        let path = std::env::temp_dir().join(format!(
            "pos-edge-demo-{}-{}",
            std::process::id(),
            crate::store_lan::CHAIN_FILE
        ));
        crate::store_lan::save_chain(&path, &key, &chain.grant).ok()?;
        let names = LanNames {
            addresses: [bind.ip()].into_iter().collect(),
            host: None,
        };
        let mut plan = self.with_key(key, path, Some(names));
        plan.bind = bind;
        Some(plan)
    }

    fn with_key(
        &self,
        key: StoreLanKey,
        chain_path: PathBuf,
        fixed: Option<LanNames>,
    ) -> HttpsPlan {
        HttpsPlan {
            bind: self.https_bind,
            key,
            chain_path,
            store_id: self.store_id.clone(),
            names_from: self.names_from,
            fixed_names: fixed,
        }
    }
}

/// The HTTPS side: the status every part reads, and the devices each transport served.
#[derive(Clone, Debug, Default)]
pub(super) struct HttpsSide {
    pub(super) status: Arc<StoreLanStatus>,
    pub(super) devices: Arc<DeviceTransports>,
}

impl HttpsSide {
    /// `app` with `/api/pair/ca`, which every store serves, HTTPS or not.
    pub(super) fn with_routes(&self, app: Router) -> Router {
        app.merge(crate::http::pair_ca::pair_ca_router(Arc::clone(
            &self.status,
        )))
    }

    /// The HTTP port's app, and the HTTPS supervisor spawned when there is a `plan`. `mode` reads
    /// the store's published mode.
    pub(super) fn serve(
        &self,
        app: &Router,
        plan: Option<HttpsPlan>,
        mode: impl Fn() -> StoreLanTlsMode + Send + 'static,
        shutdown_rx: &tokio::sync::watch::Receiver<bool>,
    ) -> Router {
        let tagged = |transport| {
            app.clone()
                .layer(axum::Extension(transport))
                .layer(axum::Extension(Arc::clone(&self.devices)))
        };
        if let Some(plan) = plan {
            // The demonstration store has no cloud to publish a mode, and serves HTTPS only when
            // asked to: it offers it.
            let demonstration = plan.is_demonstration();
            let mode = move || {
                if demonstration {
                    StoreLanTlsMode::Offered
                } else {
                    mode()
                }
            };
            tokio::spawn(crate::store_lan::serve::run(
                plan,
                mode,
                tagged(Transport::Https),
                Arc::clone(&self.status),
                shutdown_rx.clone(),
                || {
                    SystemClock
                        .now()
                        .as_milliseconds_since_epoch()
                        .div_euclid(1000)
                },
            ));
        }
        tagged(Transport::Http).layer(axum::middleware::from_fn_with_state(
            Arc::clone(&self.status),
            http_side::http_port_layer,
        ))
    }
}
