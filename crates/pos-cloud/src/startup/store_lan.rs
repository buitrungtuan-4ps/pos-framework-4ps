// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store-LAN CA's routes and the issuer activation and a claim hand a store server its
//! intermediate through
//! ([ADR-0281](../../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)),
//! apart from `routes.rs`, which is at its size limit.

use std::sync::Arc;

use axum::Router;
use pos_cloud::clock::SystemClock;
use pos_cloud::http;
use pos_cloud::store_lan_ca::authority::{IssuerOf, StoreLanCa};

use super::routes::RouteDeps;

/// The store-LAN CA's console view and a store server's renewal (ADR-0281).
pub(super) fn store_lan_routes(deps: &RouteDeps<'_>) -> Router {
    let RouteDeps {
        store, store_lan, ..
    } = *deps;
    http::store_lan_router(
        (store_lan.map(Arc::clone), store.config_trees()),
        store.api_keys(),
        store.settings(),
        store.registry(),
        (store.store_groups(), store.config_trees()),
        store.admin(),
        SystemClock,
    )
}

/// The activation and claim routes' issuer: the CA when the cloud has one.
fn store_lan_issuer(
    store_lan: Option<&Arc<dyn StoreLanCa>>,
) -> Arc<dyn pos_cloud_devices::store_lan::StoreLanIssuer> {
    match store_lan {
        Some(ca) => Arc::new(IssuerOf(Arc::clone(ca))),
        None => Arc::new(pos_cloud_devices::store_lan::NoStoreLan),
    }
}

/// `/activate` and the claim routes, which hand a box that sends its store-LAN public key an
/// intermediate (ADR-0281 decision 2).
pub(super) fn activation_and_claim_routes(deps: &RouteDeps<'_>) -> Router {
    let RouteDeps {
        store,
        audit,
        cell,
        store_lan,
        ..
    } = *deps;
    Router::new()
        // A named cell issues codes with its id as their prefix, and answers a prefix naming
        // another cell from its directory (ADR-0181).
        .merge(pos_cloud_devices::routes::activation_router_issuing(
            // A redeemed code allocates a store with none its e-invoice symbol (ADR-0240).
            pos_cloud::einvoice::automatic::AllocatingActivations::new(
                store.activation_codes(),
                store.config_trees(),
                SystemClock,
                Arc::clone(audit),
                Arc::new(store.einvoice_symbols()),
            ),
            store.admin(),
            SystemClock,
            Arc::clone(audit),
            Arc::clone(cell) as Arc<dyn pos_cloud_devices::routes::ActivationCell>,
            store_lan_issuer(store_lan),
        ))
        // A box installed with no store claims itself (ADR-0148): it shows a code, a console user
        // binds it to a device slot, and the box collects its credential once.
        .merge(http::claim_router_issuing(
            store.claims(),
            store.admin(),
            SystemClock,
            Arc::clone(audit),
            store_lan_issuer(store_lan),
        ))
}
