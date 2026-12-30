// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The integration routes: the vendor catalogue, connections, gateway endpoints, and the
//! integrations publish. Out of `routes.rs`, which is at its size limit (ADR-0170 decision 3).

use std::sync::Arc;

use axum::Router;
use pos_cloud::clock::SystemClock;
use pos_cloud::connectors::answer::{VendorCalls, https_vendor_calls};
use pos_cloud::connectors::recipient::CloudRecipients;
use pos_cloud::gateway::call::GatewayTransport;
use pos_cloud::http;
use pos_cloud::keys::Keys;
use pos_cloud::relay::OrderRelay;
use pos_cloud::wake::SharedWake;
use store_postgres::{PostgresConfigTrees, PostgresConnections, PostgresStore};

use super::routes::RouteDeps;

/// The vendor catalogue, connections, and integrations.
pub(super) fn integration_routes(deps: &RouteDeps<'_>) -> Router {
    let RouteDeps {
        store,
        config,
        audit,
        providers,
        cell,
        relay_wake,
        ..
    } = *deps;
    // The keys every secret is sealed under (ADR-0217, `super::keys`).
    // The boot has already stopped if the keeper's keys cannot be read.
    let keys = super::keys::keys(config, store).ok().flatten();
    Router::new()
        // The vendor catalogue (ADR-0153): every provider compiled into this binary, with the
        // settings schema the console draws a connection form from.
        .merge(http::provider_catalogue_router(
            Arc::clone(providers),
            store.admin(),
            SystemClock,
        ))
        // A tenant's vendor connections (ADR-0153): per-record CRUD, every write checked against
        // the provider's schema and every secret sealed under the tenant's key before it is
        // stored. Reads answer which secrets are set, never their values.
        .merge(http::connection_router(
            store.connections(),
            Arc::clone(providers),
            keys.clone(),
            store.admin(),
            SystemClock,
            Arc::clone(audit),
            // Each connection's processing country is compared with this (ADR-0179 C7).
            cell.cell().home_country,
        ))
        // A tenant's gateway endpoints (ADR-0198 decisions 2 to 5): the https targets a store's
        // lookups name by id, each URL vetted by the webhook guard and each secret header sealed
        // under the tenant's key before it is stored.
        .merge(http::gateway_endpoint_router(
            store.gateway_endpoints(),
            keys.clone(),
            store.admin(),
            SystemClock,
            Arc::clone(audit),
        ))
        // A store's external calls through the cloud (ADR-0198): the store's credential with the
        // call_gateway scope, its tenant's enabled endpoint, the limits and the breaker, then the
        // call over the outbound HTTPS client behind the webhook guard.
        .merge(pos_cloud::gateway::sync::https_gateway_call_router(
            store.gateway_endpoints(),
            store.gateway_calls(),
            store.api_keys(),
            SystemClock,
            keys.clone(),
        ))
        // Whether each connection works, and "Thử kết nối" (ADR-0270): the newest runs the cloud
        // kept for each, and one test that checks what the cloud holds and reaches the vendor.
        .merge(http::integration_health_router(
            store.connections(),
            runs(store),
            Arc::clone(providers),
            keys.clone(),
            Arc::new(http::HttpsReach::new()),
            store.admin(),
            SystemClock,
            Arc::clone(audit),
        ))
        .merge(delivery_routes(store, keys.as_ref(), relay_wake))
        // Sending a store the connections that serve it (ADR-0153 decision 5): its own, its
        // brand's, its tenant's, resolved into the `integrations` node on its Store layer. A
        // publish like every other node, so it is console.config.publish, not the authoring
        // permission.
        .merge(http::config_integrations_router(
            store.connections(),
            Arc::clone(providers),
            store.registry(),
            store.config_trees(),
            store.admin(),
            SystemClock,
            Arc::clone(audit),
        ))
}

/// A delivery vendor's own webhook (ADR-0083 decision 3), and the store's read of the recipient a
/// relayed order names (ADR-0215 decision 3).
fn delivery_routes(store: &PostgresStore, keys: Option<&Keys>, relay_wake: &SharedWake) -> Router {
    Router::new()
        // A delivery vendor's own webhook (ADR-0083 decision 3): verified under the secret sealed on
        // the tenant's store-scoped connection, mapped through its item map, and submitted to the
        // same relay `POST /v1/orders` uses. One connector per vendor; the sandbox one for now.
        .merge(pos_cloud::connectors::route::connector_router(
            (
                store.connections(),
                OrderRelay::new(
                    store.store_directory(),
                    store.config_trees(),
                    store.order_queue(),
                    SystemClock,
                    relay_wake.clone(),
                ),
                recipients(store),
            ),
            SystemClock,
            vec![Arc::new(pos_cloud::connectors::demo::DemoConnector)],
            (keys.cloned(), runs(store)),
        ))
        // A store's answer to a delivery vendor (ADR-0215 decision 4): accept, reject, ready or
        // busy, sent on by the vendor's connector to its connection's answer_url over the guarded
        // outbound client.
        .merge(pos_cloud::connectors::answer::https_delivery_answer_router(
            (store.connections(), store.order_queue()),
            store.api_keys(),
            SystemClock,
            vec![Arc::new(pos_cloud::connectors::demo::DemoConnector)],
            (keys.cloned(), runs(store)),
        ))
        .merge(recipient_routes(store))
}

/// Calls to delivery vendors that no store asks for: the refusals of ADR-0377 decision 4, over the same
/// guarded outbound client as a store's answers.
pub(crate) fn vendor_calls(
    store: &PostgresStore,
    keys: Option<&Keys>,
) -> VendorCalls<PostgresConnections, SystemClock, impl GatewayTransport + Send + Sync + use<>> {
    https_vendor_calls(
        store.connections(),
        SystemClock,
        vec![Arc::new(pos_cloud::connectors::demo::DemoConnector)],
        (keys.cloned(), runs(store)),
    )
}

/// What each connection last did (ADR-0270), kept in the cloud's database.
fn runs(store: &PostgresStore) -> Arc<dyn pos_cloud::integration_runs::IntegrationRuns> {
    Arc::new(store.integration_runs())
}

/// A delivery order's recipient, kept apart on the cloud under its store's retention (ADR-0215
/// decision 3).
fn recipients(store: &PostgresStore) -> CloudRecipients<PostgresConfigTrees> {
    CloudRecipients::new(store.subjects(), store.config_trees())
}

/// The store-facing read of the recipient a relayed delivery order names (ADR-0215 decision 3):
/// `relay_orders`, the credential's own store, one subject at a time.
fn recipient_routes(store: &PostgresStore) -> Router {
    pos_cloud::connectors::recipient::recipient_sync_router(
        recipients(store),
        store.api_keys(),
        SystemClock,
    )
}
