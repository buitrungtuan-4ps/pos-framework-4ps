// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The order intake and the relay's store-facing order routes, one of the sub-routers of
//! [`super::routes`].

use std::sync::Arc;

use axum::Router;
use pos_cloud::clock::SystemClock;
use pos_cloud::relay::OrderRelay;
use pos_cloud::{orders, relay};

use super::routes::RouteDeps;

/// The order intake and the relay's store-facing order routes.
pub(super) fn order_routes(deps: &RouteDeps<'_>) -> Router {
    let RouteDeps {
        store,
        orders_limiter,
        relay_wake,
        ..
    } = *deps;
    Router::new()
        // Public order intake + the cloud→store relay (ADR-0056, ADR-0061). The served `POST/GET
        // /v1/orders` calls the relay (an `OrderIn` over the durable per-store queue); the store
        // pulls and acks its queue over the store-facing `/sync/.../orders` routes. The relay
        // resolves the owning tenant and the per-store `order_relay` config from the config tree,
        // and the handler binds the request's store to the caller's tenant through the same
        // directory.
        .merge(orders::orders_router(
            OrderRelay::new(
                store.store_directory(),
                store.config_trees(),
                store.order_queue(),
                SystemClock,
                relay_wake.clone(),
            ),
            store.api_keys(),
            SystemClock,
            store.store_directory(),
            orders_limiter.clone(),
        ))
        .merge(relay::orders_sync_router(
            store.order_queue(),
            store.api_keys(),
            SystemClock,
            relay_wake.clone(),
            // The held request also tells a store that its configuration changed (ADR-0376).
            relay::config_news::ConfigNews::new(Arc::new(relay::config_news::TreeHeads(
                store.config_trees(),
            ))),
        ))
}
