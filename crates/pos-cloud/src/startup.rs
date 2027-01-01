// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The steps of the cloud's boot, in the order `run` takes them: the configuration, the store,
//! then the application over it.

pub(super) mod einvoice_command;
pub(super) mod events_command;
pub(super) mod guest;
pub(super) mod integrations;
pub(super) mod key_bundle;
pub(super) mod key_rotate;
pub(super) mod keys;
pub(super) mod loops;
mod order_routes;
pub(super) mod packages;
pub(super) mod routes;
mod store_lan;

use std::sync::Arc;

use blob_garage::S3Blobs;

use pos_cloud::audit::AuditRecorder;
use pos_cloud::cell::signed::{CellDirectory, Offer};
use pos_cloud::clock::SystemClock;
use pos_cloud::guest_progress::ProgressObserver;
use pos_cloud::http::CloudApp;
use pos_cloud::release_source::GithubReleases;
use pos_cloud::sold_out::SoldOutObserver;
use pos_cloud::wake::{RelayWake as _, SharedWake};
use pos_cloud::{Cloud, CloudConfig, ReleaseToken};
use store_postgres::{
    ConfigSaved, PostgresAdmin, PostgresApiKeys, PostgresConfigTrees, PostgresRollups,
    PostgresStore, PostgresWebhooks,
};

/// The HTTP application state `run` serves, over the store's PostgreSQL views.
pub(super) type App = CloudApp<
    PostgresStore,
    PostgresRollups,
    PostgresApiKeys,
    SystemClock,
    PostgresAdmin,
    PostgresConfigTrees,
    PostgresWebhooks,
>;

/// The boot configuration: the file `POS_CLOUD_CONFIG` names, parsed and range-checked.
pub(super) fn load_config() -> Result<CloudConfig, Box<dyn std::error::Error>> {
    let config_path = std::env::var("POS_CLOUD_CONFIG")
        .map_err(|_| "POS_CLOUD_CONFIG must name a configuration file")?;
    let config = CloudConfig::from_toml(&std::fs::read_to_string(&config_path)?)?;
    // Range checks serde cannot express (ADR-0090). Fail the boot rather than run with a value that
    // silently disables a control — a wrong `trusted_proxy_hops` is a wrong rate-limit key.
    config.validate()?;
    Ok(config)
}

/// Brings the schema up to this binary's for a command run beside a cloud that may be starting: under the
/// boot lock, as the cloud's own start is (ADR-0350 decision 3).
pub(super) async fn bring_schema_up(
    store: &PostgresStore,
) -> Result<(), Box<dyn std::error::Error>> {
    let _boot = store
        .job_leases()
        .hold_boot_lock()
        .await
        .map_err(|error| error.to_string())?;
    store.migrate().await.map_err(|error| error.to_string())?;
    Ok(())
}

/// The PostgreSQL store, over the pool of each half of a node.
pub(super) struct Stores {
    /// What the routes read and write through.
    pub(super) requests: PostgresStore,
    /// What the background jobs do.
    pub(super) jobs: PostgresStore,
}

/// The PostgreSQL store, connected and migrated, and QR ordering's one switch run over it.
///
/// QR ordering's one switch (ADR-0160 decision 5): once, before anything serves, every store's
/// switch is published from what it did. A store that could not be set is logged by id where it
/// failed; the run aborts the boot only when the stores cannot be listed or the run recorded.
///
/// Every committed save of a store's configuration raises `held`, which answers the order request
/// that store holds open to this node (ADR-0376).
pub(super) async fn open_store(
    config: &CloudConfig,
    held: &SharedWake,
) -> Result<Stores, Box<dyn std::error::Error>> {
    // Over a pool of its own with no limits: a node waits for another's boot, and a schema file takes as
    // long as it takes.
    let store = PostgresStore::connect(&config.database_url).map_err(|error| error.to_string())?;
    // Two nodes starting together migrate one after the other (ADR-0309 decision 5): the lock is
    // held across the migration, and released when `boot` is dropped.
    let boot = store
        .job_leases()
        .hold_boot_lock()
        .await
        .map_err(|error| error.to_string())?;
    store.migrate().await.map_err(|error| error.to_string())?;
    drop(boot);
    let connect = |settings| {
        PostgresStore::connect_with(&config.database_url, settings).map_err(|e| e.to_string())
    };
    let stores = Stores {
        requests: connect(config.database.requests())?,
        jobs: connect(config.database.jobs())?,
    };
    // Installed before the stores are shared.
    let held = held.clone();
    let saved = ConfigSaved::new(move |tenant, store, _version| held.queued(tenant, store));
    Ok(Stores {
        requests: stores.requests.with_config_saved(saved.clone()),
        jobs: stores.jobs.with_config_saved(saved),
    })
}

/// `service`, which in a cell of two servers refuses a write at once while nothing would confirm it
/// (ADR-0389), and the task that asks the database whether something would.
pub(super) fn with_standby_watch(
    service: axum::Router,
    config: &CloudConfig,
) -> Result<(axum::Router, tokio::task::JoinHandle<()>), Box<dyn std::error::Error>> {
    // On a connection of its own: the pool may be full of the commits that wait.
    let settings = store_postgres::PoolSettings {
        connections: 1,
        ..config.database.requests()
    };
    let store = PostgresStore::connect_with(&config.database_url, settings)
        .map_err(|error| error.to_string())?;
    let confirmed = pos_cloud::standby::Confirmed::default();
    let service = service.layer(axum::middleware::from_fn_with_state(
        confirmed.clone(),
        pos_cloud::standby::refuse_unconfirmed,
    ));
    let watch = tokio::spawn(confirmed.watch(move || {
        let store = store.clone();
        async move { store.commits_are_confirmed().await }
    }));
    Ok((service, watch))
}

/// The cloud's application layer over the store's one pool, with the store registry ingest stamps
/// each event's owner from, the anchor ledger, and the chain window.
pub(super) fn cloud(store: &PostgresStore) -> Cloud<PostgresStore> {
    // One pool, seven views of it: the event-store application layer, the materialised-rollup read
    // model the `/v1` dashboard answers from, the API-key store the `/v1` bearer check consults, the
    // super-admin store the `/admin` login and session guard use, the config-tree store the `/admin`
    // config routes author, the webhook-endpoint store the `/admin` webhook routes register into,
    // and the anchor ledger ingest files each store's published chain head in.
    // Stamped, not trusted: every ingested event's tenant and brand come from this registry lookup,
    // overwriting what the publishing box claimed
    // ([ADR-0101](../../../docs/adr/0101-the-cloud-stamps-the-tenant.md), production-readiness **S2**).
    // The tenant is the column row-level isolation is defined on, and until this line every store in
    // the fleet stamped the same constant.
    let cloud = Cloud::with_store_owners(store.clone(), Arc::new(store.store_directory()));
    // Every ingested `store.chain.anchored` event is offered to the anchor ledger
    // ([ADR-0131](../../../docs/adr/0131-a-chained-event-log.md) decision 4). A store's hash chain
    // catches careless editing and not fraud — the algorithm is in the source, so anyone holding the
    // shop's database file can rewrite a record and re-derive every later link. What makes the chain
    // mean something is this: a head recorded where the store cannot reach it.
    cloud
        .with_anchor_ledger(Arc::new(store.chain_anchors()))
        // And the log reader that recomputes the chain behind each accepted head
        // ([ADR-0132](../../../docs/adr/0132-the-cloud-recomputes-the-chain-it-holds.md)). The anchor
        // closes recomputation; this is what closes truncation, because a store cut back and traded
        // on leaves two different events claiming one position and only the events show it.
        .with_chain_window(Arc::new(store.chain_anchors()))
        // What each store's till sells out, for the guest's QR menu on every replica (ADR-0316).
        .with_observer(Arc::new(SoldOutObserver::new(store.qr_guest())))
        // What staff do with each guest's QR order, for the guest's order status (ADR-0317).
        .with_observer(Arc::new(ProgressObserver::new(store.qr_guest())))
}

/// The cloud's HTTP application state: the application layer, the store's views the routes read
/// and write, the audit recorder, and every limit and secret the configuration sets.
pub(super) fn cloud_app(
    cloud: &Cloud<PostgresStore>,
    store: &PostgresStore,
    config: &CloudConfig,
    audit: &Arc<dyn AuditRecorder>,
) -> App {
    CloudApp::new(
        cloud.clone(),
        store.rollups(),
        store.api_keys(),
        SystemClock,
        store.admin(),
        store.config_trees(),
        store.webhooks(),
    )
    .with_audit(Arc::clone(audit))
    .with_admin_session_ttl_secs(config.admin_session_ttl_secs)
    .with_admin_session_idle_ttl_secs(config.admin_session_idle_ttl_secs)
    .with_admin_invite_ttl_secs(config.admin_invite_ttl_secs)
    .with_login_rate_limit(
        config.admin_login_max_attempts,
        config.admin_login_window_secs,
    )
    .with_orders_rate_limit(config.orders_max_requests, config.orders_window_secs)
    .with_sync_rate_limit(config.sync_max_requests, config.sync_window_secs)
    .with_trusted_proxy_hops(config.trusted_proxy_hops)
    // Checked by `CloudConfig::validate` at boot, so a malformed list never reaches here.
    .with_webhook_allowed_hosts(config.webhook_allowed_hosts().unwrap_or_default())
    .with_admin_setup_token(config.admin_setup_token.clone())
    .with_internal_shared_secret(config.internal_shared_secret.clone())
    .with_rollback_settings(pos_cloud::http::rollback_settings(
        packages::settings_store(store),
        store.registry(),
        store.store_groups(),
        store.config_trees(),
    ))
}

/// The background loops this deployment turned on, for the health endpoint to check against.
pub(super) fn expected_tasks(config: &CloudConfig) -> Vec<String> {
    // The background loops this deployment turned on, for the health endpoint to check against: the
    // projector, webhook dispatcher and retention cron always run. A loop
    // in this set that has never ticked reads as unhealthy rather than being silently absent.
    let mut expected_tasks = vec![
        pos_cloud::health::ROLLUP_PROJECTOR.to_owned(),
        pos_cloud::health::WEBHOOK_DISPATCHER.to_owned(),
        pos_cloud::health::ALERT_EVALUATOR.to_owned(),
    ];
    // The retention cron always runs: records kept with their own expiry are masked whether or not
    // the cloud has a period of its own (ADR-0215).
    expected_tasks.push(pos_cloud::health::RETENTION.to_owned());
    // The e-invoice submitter always runs (ADR-0241).
    expected_tasks.push(pos_cloud::health::EINVOICE_SUBMITTER.to_owned());
    // Resolved alerts and expired sessions are kept for a configured time, always (ADR-0282).
    expected_tasks.push(pos_cloud::health::OPERATIONAL_RETENTION.to_owned());
    // People archived for longer than their tenant's period are masked, always (ADR-0362).
    expected_tasks.push(pos_cloud::health::PEOPLE_RETENTION.to_owned());
    // The event partition and archive job, unless both its halves are off (ADR-0308).
    if config.event_archive.partitions_ahead > 0 || config.event_archive.enabled {
        expected_tasks.push(pos_cloud::health::EVENT_ARCHIVE.to_owned());
    }
    expected_tasks
}

/// The object store OTA artifacts and store archives live in, where one is configured and usable.
pub(super) fn artifact_store(config: &CloudConfig) -> Option<S3Blobs> {
    // The OTA artifact route exists only where an object store is configured (ADR-0088). A cloud that
    // ships no edge releases needs none, and the alternative — a route answering with an empty
    // success — would tell a store it is up to date when nothing was ever published. An absent
    // endpoint is a `404`, which the adapter already reads as "the cloud publishes no such release".
    match config.artifacts.as_ref() {
        None => {
            tracing::info!(
                "no [artifacts] configured; the OTA artifact route is off and stores cannot fetch releases"
            );
            None
        }
        Some(artifacts) => match S3Blobs::new(
            &artifacts.endpoint,
            &artifacts.bucket,
            &artifacts.region,
            &artifacts.access_key_id,
            &artifacts.secret_access_key,
        ) {
            Ok(blobs) => Some(blobs),
            // Configured but unusable is a boot-time mistake worth being loud about, and not worth
            // refusing to start over: selling, config delivery and reporting are unaffected, and a
            // cloud that will not boot because OTA is misconfigured takes the fleet's dashboards
            // down with it.
            Err(error) => {
                tracing::error!(%error, "the [artifacts] endpoint is unusable; the OTA artifact route is off");
                None
            }
        },
    }
}

/// The forge the console fetches a signed release pair from, where one is configured.
pub(super) fn release_source(config: &CloudConfig) -> Option<GithubReleases> {
    // Where the console fetches a signed release pair from (ADR-0088 Amendment 4). Absent costs
    // nothing: the `/admin` upload route is unaffected, and cutting a release stays the `curl` per
    // target `docs/release-runbook.md` documents. Configured (the deploy writes it for a public
    // repository), the box needs outbound HTTPS to the forge — an operator's path, never a store's.
    match config.release_source.as_ref() {
        None => {
            tracing::info!(
                "no [release_source] configured; a release artifact reaches the cloud by upload only"
            );
            None
        }
        Some(source) => {
            tracing::info!(
                repository = %source.repository,
                api_base = %source.api_base,
                authenticated = source.token.is_some(),
                "the console can fetch a release artifact from the release source"
            );
            Some(GithubReleases::new(
                &source.api_base,
                &source.repository,
                source.token.as_ref().map(ReleaseToken::expose),
            ))
        }
    }
}

/// The vendor catalogue, and a warning when no `integration_secret` can seal the credentials a
/// connection carries.
pub(super) fn vendor_catalogue(
    config: &CloudConfig,
) -> Result<Arc<pos_providers::Registry>, Box<dyn std::error::Error>> {
    // The vendor catalogue (ADR-0153), built once at boot and refused here if two adapters claim
    // one id, so a malformed catalogue never serves. Shared by the catalogue read and the
    // connection routes, which check every write against it.
    let providers = Arc::new(pos_cloud::providers::registry()?);
    if config.integration_secret.is_none() {
        tracing::warn!(
            "cloud.toml has no integration_secret: vendor connections can be configured, but \
             any write that carries a credential is refused (ADR-0153)"
        );
    }
    Ok(providers)
}

/// How often a cell re-reads its directory file, so a new signed directory placed on the box is
/// taken up without a restart (ADR-0179 C2).
const DIRECTORY_RELOAD_INTERVAL: core::time::Duration = core::time::Duration::from_secs(300);

/// The cell's directory holder, and the task that re-reads its file when one is configured.
pub(super) type CellAndReload = (Arc<CellDirectory>, Option<tokio::task::JoinHandle<()>>);

/// Which cell this cloud is (ADR-0179 C1) and the directory it answers from (C2), named in the log
/// once, with a warning when its servers run outside its home country. That is never a refusal: the
/// operator decides. With a directory configured, the file is read now and re-read on an interval by
/// the returned task; a file that fails its check is logged and the directory held is kept.
pub(super) fn cell_directory(
    config: &CloudConfig,
) -> Result<CellAndReload, Box<dyn std::error::Error>> {
    let cell = config.cell()?;
    tracing::info!(cell_id = %cell.cell_id, configured = cell.configured, "serving as cell");
    if cell.runs_abroad() {
        tracing::warn!(
            cell_id = %cell.cell_id,
            home_country = ?cell.home_country.map(|code| code.as_str().to_owned()),
            runs_in = ?cell.runs_in.map(|code| code.as_str().to_owned()),
            "this cell's servers run outside its home country (ADR-0179)"
        );
    }
    let Some(source) = pos_cloud::cell::directory_source(config.cell.as_ref())? else {
        return Ok((Arc::new(CellDirectory::single(cell)), None));
    };
    let directory = Arc::new(CellDirectory::trusting(cell, source.key.clone()));
    // The first read is at boot, before anything serves, so the first answer is the file's.
    offer_directory_file(&directory, &source);
    let task = tokio::spawn({
        let directory = Arc::clone(&directory);
        async move {
            let mut ticks = tokio::time::interval(DIRECTORY_RELOAD_INTERVAL);
            ticks.tick().await;
            loop {
                ticks.tick().await;
                let (directory, source) = (Arc::clone(&directory), source.clone());
                // File reads block, so they run off the async workers.
                let _ = tokio::task::spawn_blocking(move || {
                    offer_directory_file(&directory, &source);
                })
                .await;
            }
        }
    });
    Ok((directory, Some(task)))
}

/// Reads the directory file and its signature and offers them, logging what became of it. A
/// refusal is logged when it first appears, not on every re-read.
fn offer_directory_file(directory: &CellDirectory, source: &pos_cloud::cell::DirectorySource) {
    let before = directory.last_refusal();
    let outcome =
        match pos_cloud::cell::read_directory_files(&source.path, &source.signature_path()) {
            Ok((document, signature)) => directory.offer(&document, &signature),
            Err(why) => {
                directory.record_refusal(why.clone());
                Err(why)
            }
        };
    match outcome {
        Ok(Offer::Accepted(version)) => {
            tracing::info!(directory_version = version, "accepted the cell directory");
        }
        Ok(Offer::Unchanged(_)) => {}
        Err(why) => {
            if before.as_deref() != Some(why.as_str()) {
                tracing::error!(
                    mode = ?directory.mode(),
                    "refused the cell directory, keeping the one held: {why}"
                );
            }
        }
    }
}
