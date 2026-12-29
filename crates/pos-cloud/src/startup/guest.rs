// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The guest QR routes' composition, apart from `routes.rs`, which is at its size limit: the
//! guest page and its reads (ADR-0224, ADR-0316) and the console's table codes (ADR-0072).

use std::sync::Arc;

use axum::Router;
use pos_cloud::clock::SystemClock;
use pos_cloud::config::TableLimit;
use pos_cloud::qr::TableTokenSecret;
use pos_cloud::qr_http::limit::{ProcessLimits, SharedLimits, TableLimiter};
use pos_cloud::qr_http::status::QueueLookup;
use pos_cloud::relay::OrderRelay;
use pos_cloud::{http, qr_http};

use super::routes::RouteDeps;

/// Guest QR ordering (ADR-0057), only when a signing secret is configured: the guest carries no
/// API key, so the HMAC-signed table token is the only credential and an absent secret leaves the
/// endpoint off (any token would be unverifiable). It forwards accepted orders into the same relay
/// `POST /v1/orders` uses, guardrailed by the store's `qr` config.
pub(crate) fn with_guest_ordering(service: Router, deps: &RouteDeps<'_>) -> Router {
    let RouteDeps {
        store,
        config,
        relay_wake,
        ..
    } = *deps;
    if let Some(secret) = config.table_token_secret.clone() {
        tracing::info!("QR ordering enabled (POST /v1/qr/orders)");
        // Written by the guest's menu reads, read by the console's QR sheet (ADR-0332).
        let old_addresses = Arc::new(pos_cloud::old_codes::OldAddresses::new(
            config.guest_qr.menu_cache_entries.saturating_mul(16),
        ));
        service
            .merge(qr_http::qr_router_serving(
                TableTokenSecret::new(secret.clone()),
                qr_http::PreviousTableSecret::from_config(config),
                OrderRelay::new(
                    store.store_directory(),
                    store.config_trees(),
                    store.order_queue(),
                    SystemClock,
                    relay_wake.clone(),
                ),
                store.config_trees(),
                SystemClock,
                qr_http::GuestServices {
                    sold_out: Arc::new(store.qr_guest()),
                    menu_cache_entries: config.guest_qr.menu_cache_entries,
                    table_limits: table_limits(config, store),
                    relay: Arc::new(QueueLookup(store.order_queue())),
                    progress: Arc::new(store.qr_guest()),
                    status_streams_max: config.guest_qr.status_streams_max,
                    old_addresses: Arc::clone(&old_addresses),
                    contact: Arc::new(store.config_trees()),
                },
            ))
            // Table QR minting (ADR-0072): each table's signed token, for the console's QR sheet.
            .merge(http::table_qr_router_seeing(
                store.floor(),
                store.admin(),
                SystemClock,
                TableTokenSecret::new(secret),
                config.guest_origin(),
                old_addresses,
            ))
    } else {
        tracing::warn!("no table_token_secret configured; the QR ordering endpoint is off");
        service
    }
}

/// Each table's counters, where `[guest_qr] table_limit` says (ADR-0317 decision 6).
fn table_limits(
    config: &pos_cloud::CloudConfig,
    store: &store_postgres::PostgresStore,
) -> Arc<dyn TableLimiter> {
    match config.guest_qr.table_limit {
        TableLimit::Process => Arc::new(ProcessLimits::new()),
        TableLimit::Shared => {
            tracing::info!("QR table limits are shared by every replica (PostgreSQL)");
            Arc::new(SharedLimits::new(store.qr_guest()))
        }
    }
}
