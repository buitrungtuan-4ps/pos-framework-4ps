// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The `pos_cloud` entry point: load config, open the PostgreSQL store, serve.
//!
//! Thin by design ([ADR-0013](../../../docs/adr/0013-async-strategy.md)) — the ingest and rollup
//! logic lives in the library ([`pos_cloud`]) so it is tested against the fakes without a database.

use core::time::Duration;
use std::process::ExitCode;
use std::sync::Arc;

use tracing_subscriber::EnvFilter;

use link_nats::ConsumerConfig;
use pos_cloud::NatsIngestConfig;
use pos_cloud::audit::{AuditRecorder, AuditSink};
use pos_cloud::wake;

mod startup;

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "pos_cloud failed to start");
            ExitCode::FAILURE
        }
    }
}

/// Boots the cloud: config from `POS_CLOUD_CONFIG`, the PostgreSQL store migrated, the HTTP server
/// bound and served until shutdown.
async fn run() -> Result<(), Box<dyn std::error::Error>> {
    // `pos-cloud keys …` is an operator's command on the cloud's host, not a boot (ADR-0217).
    let args: Vec<String> = std::env::args().collect();
    if let Some(result) = startup::keys::command(&args).await {
        return result;
    }
    // `pos-cloud events restore …` brings an archived month back (ADR-0308).
    if let Some(result) = startup::events_command::command(&args).await {
        return result;
    }
    // `pos-cloud einvoice …` ends the hold a recovery put on e-invoices (ADR-0388).
    if let Some(result) = startup::einvoice_command::command(&args).await {
        return result;
    }
    let config = startup::load_config()?;
    let (cell, directory_reload) = startup::cell_directory(&config)?;
    // One signal for the held order requests: an order queued, or a configuration saved (ADR-0376).
    let relay_wake = wake::SharedWake::new();
    let stores = startup::open_store(&config, &relay_wake).await?;
    let store = stores.requests;
    let cloud = startup::cloud(&store);
    // The console audit recorder (ADR-0069): every `/admin` write route records who changed what to
    // the append-only `audit_log`, best-effort after the mutation. One recorder, shared as an
    // `Arc<dyn AuditRecorder>` across the CloudApp router and the registry sub-router, so a handler
    // can emit without threading an `AuditStore` generic through the already-large router types.
    let audit: Arc<dyn AuditRecorder> = Arc::new(AuditSink::new(store.audit()));
    let app = startup::cloud_app(&cloud, &store, &config, &audit);

    let artifacts = startup::artifact_store(&config);
    let inputs = startup::loops::LoopInputs {
        audit: &audit,
        artifacts: artifacts.as_ref(),
        keys: startup::keys::keys(&config, &store)?,
    };
    let loops = startup::loops::Loops::spawn(&config, &cloud, &stores.jobs, inputs).await?;

    let listener = tokio::net::TcpListener::bind(config.bind).await?;
    tracing::info!(bind = %config.bind, "pos_cloud listening");

    let expected_tasks = startup::expected_tasks(&config);
    let release_source = startup::release_source(&config);

    // Pulled out before `router` takes ownership: the intake sub-router and the `/sync` throttle
    // layer both need a handle, and the whole point of one process holding one limiter each is that
    // every route throttles against the same counter (roadmap **Q5**).
    let orders_limiter = app.orders_rate_limiter();
    let sync_throttle = app.sync_throttle();

    let chain_anchors: Arc<dyn pos_cloud::anchor::AnchorLedger> = Arc::new(store.chain_anchors());

    let providers = startup::vendor_catalogue(&config)?;
    let (package_catch_up, catch_up_worker) = startup::packages::package_catch_up(&store, &audit);
    let catch_up_task = tokio::spawn(catch_up_worker);

    let store_lan = startup::keys::store_lan_ca(&config, &store);
    let deps = startup::routes::RouteDeps {
        store: &store,
        config: &config,
        audit: &audit,
        chain_anchors: &chain_anchors,
        providers: &providers,
        artifacts: artifacts.as_ref(),
        release_source: release_source.as_ref(),
        expected_tasks: &expected_tasks,
        orders_limiter: &orders_limiter,
        relay_wake: &relay_wake,
        cell: &cell,
        package_catch_up: &package_catch_up,
        store_lan: store_lan.as_ref(),
    };
    let service = startup::routes::api_routes(app, &deps);
    let service = startup::guest::with_guest_ordering(service, &deps);
    let service = startup::keys::with_key_status(service, &store, store_lan.clone());
    let guest_host = config.guest_host().map_err(std::io::Error::other)?;
    // A valid API key used from outside its networks is refused (ADR-0287 decision 3): over every
    // keyed route, and inside the throttle `served` adds, so a flood is limited before any lookup.
    let service = service.layer(axum::middleware::from_fn_with_state(
        pos_cloud::api_key_networks::NetworkGuard::new(
            store.api_keys(),
            pos_cloud::clock::SystemClock,
            config.trusted_proxy_hops,
        ),
        pos_cloud::api_key_networks::guard,
    ));
    // In a cell of two servers, a write nothing would confirm is refused at once (ADR-0389).
    let confirmed = pos_cloud::standby::Confirmed::default();
    let service = service.layer(axum::middleware::from_fn_with_state(
        confirmed.clone(),
        pos_cloud::standby::refuse_unconfirmed,
    ));
    // On a connection of its own: the pool may be full of the commits that wait.
    let watched = startup::standby_watcher(&config)?;
    let standby_watch = tokio::spawn(confirmed.watch(move || {
        let store = watched.clone();
        async move { store.commits_are_confirmed().await }
    }));
    let service = startup::routes::served(service, sync_throttle, &cell, guest_host);
    axum::serve(listener, service)
        .with_graceful_shutdown(shutdown_signal())
        .await?;

    loops.wind_down().await;
    catch_up_task.abort();
    standby_watch.abort();
    if let Some(task) = directory_reload {
        task.abort();
    }
    Ok(())
}

/// Maps the config's NATS section to `link-nats`'s consumer configuration.
fn consumer_config(nats: &NatsIngestConfig) -> ConsumerConfig {
    ConsumerConfig {
        stream: nats.stream.clone(),
        durable: nats.durable.clone(),
        filter_subject: nats.filter_subject.clone(),
        subject: nats.subject.clone(),
        max_messages: nats.max_messages,
        max_bytes: nats.max_bytes,
        batch: nats.batch,
        expires: Duration::from_secs(nats.expires_secs),
    }
}

/// Resolves when the process is asked to stop (SIGINT / Ctrl-C), so both the HTTP server and the
/// ingest cursor shut down together.
async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
}
