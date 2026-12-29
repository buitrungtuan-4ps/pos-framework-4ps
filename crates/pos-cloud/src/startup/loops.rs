// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The cloud's background loops ([ADR-0309](../../../../docs/adr/0309-the-clouds-background-jobs-run-on-one-node-under-a-postgresql-lease.md)).
//!
//! Most are **jobs that run on one node at a time**: the ingest cursor, the rollup projector, the
//! retention cron, the operational retention sweep, the queued-order expiry, the sweep that masks people
//! who have left, the store-archive retention sweep, the event
//! partition and archive job, the webhook
//! dispatcher, the alert evaluator, the scheduled-publish activator, the people republisher, the
//! e-invoice submitter and the key re-seal pass. Every node registers all of them with
//! [`job_lease::run`], and each runs on whichever node holds its lease. Each says at boot how it
//! is configured, and the supervisor says when this node starts or stops running it.
//!
//! The rest run **on every node**, because their input is that node's own: the config wake sender
//! (the saves this node made) and the metrics heartbeat (this node's liveness). Each drains on the
//! process's shutdown.

use core::time::Duration;
use std::sync::Arc;

use blob_garage::S3Blobs;
use link_nats::NatsConsumer;
use metrics_vm::VmMetrics;
use pos_cloud::alerts::{self, AlertThresholds};
use pos_cloud::archive_retention;
use pos_cloud::audit::AuditRecorder;
use pos_cloud::clock::SystemClock;
use pos_cloud::config_wakes::{self, WakeQueue};
use pos_cloud::job_lease::{self, LeasedJob, PostgresLeases};
use pos_cloud::keys::Keys;
use pos_cloud::people_republish;
use pos_cloud::retention::{self, RetentionPolicy};
use pos_cloud::webhook::{self, TlsWebhookSender};
use pos_cloud::{Cloud, CloudConfig, cursor, dashboard, erasures};
use store_postgres::PostgresStore;
use tokio::task::JoinHandle;

use crate::{consumer_config, shutdown_signal};

/// What the loops need beyond the configuration and the store.
pub(crate) struct LoopInputs<'a> {
    /// The console audit recorder the people republisher and the re-seal pass write to.
    pub(crate) audit: &'a Arc<dyn AuditRecorder>,
    /// The queue of config-tree saves this node wakes stores for, when `[nats]` is set.
    pub(crate) wakes: Option<WakeQueue>,
    /// The object store store archives live in, where one is configured.
    pub(crate) artifacts: Option<&'a S3Blobs>,
    /// The keys the re-seal pass moves values to, when the cloud has keys.
    pub(crate) keys: Option<Keys>,
}

/// The background loops the boot spawns before it binds, held so the shutdown can wind them down.
pub(crate) struct Loops {
    leased: JoinHandle<()>,
    metrics: Option<JoinHandle<()>>,
    config_wake: Option<JoinHandle<()>>,
}

impl Loops {
    /// Registers the leased jobs, in the order they are listed in the module documentation, and
    /// starts their supervisor and this node's own loops.
    pub(crate) async fn spawn(
        config: &CloudConfig,
        cloud: &Cloud<PostgresStore>,
        store: &PostgresStore,
        inputs: LoopInputs<'_>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let (cursor, consumer) = ingest_cursor(config, cloud).await?;
        let config_wake = inputs
            .wakes
            .zip(consumer.as_ref())
            .map(|(queue, consumer)| config_wake_sender(queue, consumer, store));
        let mut jobs: Vec<LeasedJob> = cursor.into_iter().collect();
        jobs.push(rollup_projector(config, store));
        jobs.push(retention_cron(config, store));
        jobs.push(operational_retention(config, store));
        jobs.push(order_expiry(store, inputs.keys.clone()));
        jobs.push(people_retention(store));
        jobs.extend(archive_retention_sweep(config, store, inputs.artifacts));
        jobs.extend(event_archive(config, store, inputs.artifacts));
        jobs.push(webhook_dispatcher(config, store));
        jobs.push(alert_evaluator(&Arc::new(config.clone()), store, consumer));
        jobs.push(scheduled_publish_activator(config, store));
        jobs.push(people_republisher(store, inputs.audit));
        jobs.push(einvoice_submitter(config, store));
        jobs.extend(super::keys::reseal_job(inputs.keys, store, inputs.audit));
        let metrics = metrics_heartbeat(config);
        let timings = config.job_lease.timings();
        tracing::info!(
            jobs = jobs.len(),
            heartbeat_secs = config.job_lease.heartbeat_secs,
            lease_secs = config.job_lease.lease_secs,
            "background jobs run on one node at a time, each on the node that holds its lease"
        );
        let leased = tokio::spawn(job_lease::run(
            PostgresLeases::new(store.job_leases(), timings),
            timings,
            jobs,
            shutdown_signal(),
        ));
        Ok(Self {
            leased,
            metrics,
            config_wake,
        })
    }

    /// Winds the loops down once the server has stopped. Their own shutdown signals have already
    /// fired (same SIGINT); this awaits each one's clean exit, or aborts a stuck one. Aborting the
    /// supervisor aborts every job it runs.
    pub(crate) async fn wind_down(self) {
        self.leased.abort();
        let _ = self.leased.await;
        if let Some(task) = self.metrics {
            task.abort();
            let _ = task.await;
        }
        if let Some(task) = self.config_wake {
            task.abort();
            let _ = task.await;
        }
    }
}

/// A leased job built afresh by `start` each time this node takes its lease.
fn job<F>(name: &'static str, start: impl Fn() -> F + Send + Sync + 'static) -> LeasedJob
where
    F: Future<Output = ()> + Send + 'static,
{
    LeasedJob::new(name, move || Box::pin(start()))
}

/// The e-invoice submitter (ADR-0241), which always runs: it reads each active store's log for
/// issued invoices and submits them through the sandbox provider, the only one until the owner
/// chooses a vendor. `POS_DEMO_EINVOICE=refuse` or `=timeout` scripts the sandbox for a demo.
pub(crate) fn einvoice_submitter(config: &CloudConfig, store: &PostgresStore) -> LeasedJob {
    let at_once = core::num::NonZeroUsize::new(config.einvoice.submissions_at_once)
        .unwrap_or(core::num::NonZeroUsize::MIN);
    tracing::info!(
        at_once,
        "e-invoice submitter started, through the sandbox provider"
    );
    let store = store.clone();
    job(pos_cloud::health::EINVOICE_SUBMITTER, move || {
        let provider = pos_cloud::einvoice::sandbox::SandboxEInvoice::new();
        match std::env::var("POS_DEMO_EINVOICE").as_deref() {
            Ok("refuse") => provider.set_mode(pos_cloud::einvoice::sandbox::SandboxMode::Refuse),
            Ok("timeout") => provider.set_mode(pos_cloud::einvoice::sandbox::SandboxMode::TimeOut),
            _ => {}
        }
        pos_cloud::einvoice::feed::run(
            store.clone(),
            store.clone(),
            Arc::new(store.einvoice_submissions()),
            // A void of an invoiced bill is corrected under the store's `einvoice.correction_kind`.
            pos_cloud::einvoice::corrections::Corrector {
                settings: Arc::new(pos_cloud::einvoice::corrections::Trees(
                    store.config_trees(),
                )),
                ledger: Arc::new(store.einvoice_symbols()),
                // A store's correction request waits here for HQ (ADR-0250).
                requests: Arc::new(store.einvoice_correction_requests()),
                // A void that arrived before its bill's invoice waits for it (ADR-0349).
                voids: Arc::new(store.einvoice_held_voids()),
                // A vendor's number for an invoice issued "number pending" (ADR-0251).
                numbers: Arc::new(pos_cloud::einvoice::vendor_numbers::Published {
                    trees: store.config_trees(),
                    clock: SystemClock,
                }),
            },
            (provider, at_once),
            (store.task_health(), SystemClock),
            shutdown_signal(),
        )
    })
}

/// The production ingest cursor, if configured, and the NATS connection it opened, which the alert
/// evaluator's stream probe and the config wake sender share.
pub(crate) async fn ingest_cursor(
    config: &CloudConfig,
    cloud: &Cloud<PostgresStore>,
) -> Result<(Option<LeasedJob>, Option<Arc<NatsConsumer>>), Box<dyn std::error::Error>> {
    // The production ingest feed, if configured: a durable NATS cursor driving the same
    // `Cloud::ingest` the HTTP re-push target uses. Absent config leaves the cursor off, so the
    // cloud still serves and still ingests re-pushes — useful for a reconciliation-only deployment.
    // The probe shares this connection: the fleet stream's ceiling is reconciled and its fill read
    // on the alert tick (ADR-0087 Amendment 2), and opening a second connection to ask the same
    // broker the same question would be a second thing to configure and to fail. The cursor is a
    // leased job, so one node consumes, in the stream's order, as one node always did.
    let Some(nats) = config.nats.clone() else {
        tracing::info!(
            "no [nats] config; ingest cursor off (reconciliation re-push only), and the fleet \
             stream's ceiling is left as the stores created it"
        );
        return Ok((None, None));
    };
    let consumer = Arc::new(
        NatsConsumer::connect(&nats.url, consumer_config(&nats))
            .await
            .map_err(|error| error.to_string())?,
    );
    tracing::info!(
        stream = %nats.stream,
        durable = %nats.durable,
        max_messages = nats.max_messages,
        max_bytes = nats.max_bytes,
        "ingest cursor started"
    );
    let (shared, cloud) = (Arc::clone(&consumer), cloud.clone());
    let cursor = job("ingest_cursor", move || {
        let (consumer, cloud) = (Arc::clone(&shared), cloud.clone());
        async move {
            if let Err(error) = cursor::run(consumer, cloud, shutdown_signal()).await {
                tracing::error!(%error, "the ingest cursor stopped");
            }
        }
    });
    Ok((Some(cursor), Some(consumer)))
}

/// The config wake sender, on the cursor's own connection rather than a second one (ADR-0195).
fn config_wake_sender(
    queue: WakeQueue,
    consumer: &NatsConsumer,
    store: &PostgresStore,
) -> JoinHandle<()> {
    let client = consumer.client();
    tracing::info!("config wakes enabled: a publish wakes its stores over NATS");
    tokio::spawn(config_wakes::run(
        queue,
        move |store_id, wake| {
            let client = client.clone();
            async move { link_nats::publish_config_wake(&client, store_id, &wake).await }
        },
        (
            store.task_health(),
            SystemClock,
            config_wakes::CONFIG_WAKE_TICK,
        ),
        shutdown_signal(),
    ))
}

/// The rollup projector, the single writer of the materialised rollup the `/v1` dashboard reads.
pub(crate) fn rollup_projector(config: &CloudConfig, store: &PostgresStore) -> LeasedJob {
    // The rollup projector: the single writer of the materialised rollup the `/v1` dashboard reads.
    // Ingest only appends to the log; this sweeps the fleet on an interval and folds each store's
    // new events into its rollup, so a dashboard is never more than one interval stale. The store is
    // both the event log it reads and the catalog of stores it iterates. Its lease is what keeps it
    // the single writer when the cell runs more than one node.
    let settings = dashboard::projector::FleetSettings {
        interval: Duration::from_secs(config.projector_interval_secs),
        concurrency: core::num::NonZeroUsize::new(config.projector.concurrency)
            .unwrap_or(core::num::NonZeroUsize::MIN),
        pass: pos_cloud_reports::dashboard::rows::pass::PassSettings {
            kept_days: Some(config.projector.kept_days),
            ..Default::default()
        },
    };
    tracing::info!(
        interval_secs = config.projector_interval_secs,
        concurrency = config.projector.concurrency,
        kept_days = config.projector.kept_days,
        "rollup projector started"
    );
    let store = store.clone();
    job("rollup_projector", move || {
        dashboard::projector::run(
            store.clone(),
            store.rollups(),
            // The custom values, and the config tree a confirmed erasure is taken off (ADR-0206).
            erasures::CustomProjection::new(
                store.custom_values(),
                store.config_trees(),
                SystemClock,
            ),
            store.clone(),
            SystemClock,
            store.task_health(),
            settings,
            shutdown_signal(),
        )
    })
}

/// The retention / PII-masking cron. It always runs: a record kept with its own expiry, such as a
/// delivery order's recipient under its store's retention (ADR-0215), is masked when that comes.
/// Records without one are swept only when a retention period is configured.
pub(crate) fn retention_cron(config: &CloudConfig, store: &PostgresStore) -> LeasedJob {
    // The period is a legal decision, not a code default (ADR-0035), so an absent `retention_days`
    // masks nothing on a guessed schedule: only the records whose expiry was decided when they were
    // kept are masked then. Masking (not deletion) keeps the books reconcilable, and erasure/access
    // requests stay escalated to the Data Protection contact, never on this cron.
    let interval = Duration::from_secs(config.retention_sweep_interval_secs);
    if let Some(days) = config.retention_days {
        tracing::info!(
            retention_days = days,
            interval_secs = config.retention_sweep_interval_secs,
            "retention/PII-masking cron started"
        );
    } else {
        tracing::warn!(
            interval_secs = config.retention_sweep_interval_secs,
            "no retention_days configured; the PII-masking cron masks only records kept with their \
             own expiry (set it from the country's configured retention period — ADR-0035)"
        );
    }
    let (store, policy) = (store.clone(), config.retention_days);
    job("retention", move || {
        retention::run(
            store.subjects(),
            policy.map(RetentionPolicy::from_days),
            SystemClock,
            store.task_health(),
            interval,
            shutdown_signal(),
        )
    })
}

/// The operational-records sweep (ADR-0282 decision 6), which always runs, daily.
pub(crate) fn operational_retention(config: &CloudConfig, store: &PostgresStore) -> LeasedJob {
    tracing::info!(
        days = config.operational_retention_days,
        "operational retention sweep started"
    );
    let (store, days) = (store.clone(), config.operational_retention_days);
    job("operational_retention", move || {
        pos_cloud::operational_retention::run(
            store.clone(),
            days,
            SystemClock,
            store.task_health(),
            shutdown_signal(),
        )
    })
}

/// The job that expires queued orders their store was not handed in time and tells vendors of refused ones
/// (ADR-0377), which always runs. Two loops, so expiring never waits for a vendor.
pub(crate) fn order_expiry(store: &PostgresStore, keys: Option<Keys>) -> LeasedJob {
    let store = store.clone();
    job(pos_cloud::health::ORDER_EXPIRY, move || {
        let expiry = pos_cloud::order_expiry::run(
            store.order_queue(),
            SystemClock,
            store.task_health(),
            shutdown_signal(),
        );
        let refusals = pos_cloud::order_refusals::run(
            store.order_queue(),
            super::integrations::vendor_calls(&store, keys.as_ref()),
            SystemClock,
            store.task_health(),
            shutdown_signal(),
        );
        async move {
            tokio::join!(expiry, refusals);
        }
    })
}

/// The sweep that masks people who have left (ADR-0362 decision 3), which always runs, daily, and masks
/// nobody of a tenant that has set no period.
pub(crate) fn people_retention(store: &PostgresStore) -> LeasedJob {
    let store = store.clone();
    job("people_retention", move || {
        pos_cloud_people::leavers::run(
            store.people(),
            SystemClock,
            store.task_health(),
            shutdown_signal(),
        )
    })
}

/// The webhook dispatcher, which always runs.
pub(crate) fn webhook_dispatcher(config: &CloudConfig, store: &PostgresStore) -> LeasedJob {
    // The webhook dispatcher: loads the enabled endpoints fleet-wide each tick, re-vets each URL,
    // delivers the events after each cursor over TLS, and persists progress (ADR-0032, ADR-0038). It
    // always runs — with no registered endpoints it is a cheap per-tick no-op — and reads the same
    // event log the projector does, as the trusted role. Its lease keeps one node delivering.
    let webhook_interval = Duration::from_secs(config.webhook_dispatch_interval_secs);
    let webhook_timeout = Duration::from_secs(config.webhook_delivery_timeout_secs);
    tracing::info!(
        interval_secs = config.webhook_dispatch_interval_secs,
        delivery_timeout_secs = config.webhook_delivery_timeout_secs,
        "webhook dispatcher started"
    );
    // Checked by `CloudConfig::validate` at boot, so a malformed list never reaches here.
    let allowed_hosts = config.webhook_allowed_hosts().unwrap_or_default();
    let store = store.clone();
    job("webhook_dispatcher", move || {
        webhook::runner::run(
            store.clone(),
            store.webhooks(),
            TlsWebhookSender::new(webhook_timeout),
            SystemClock,
            store.task_health(),
            webhook::runner::DispatchSettings {
                interval: webhook_interval,
                allowed_hosts: allowed_hosts.clone(),
            },
            shutdown_signal(),
        )
    })
}

/// The alert evaluator, with the off-console channel when one is configured.
pub(crate) fn alert_evaluator(
    config: &Arc<CloudConfig>,
    store: &PostgresStore,
    consumer: Option<Arc<NatsConsumer>>,
) -> LeasedJob {
    // The alert evaluator (ADR-0073, Track O2): each tick it reads the fleet, task-health, and webhook
    // read models, decides which operational conditions are firing, and reconciles them against the
    // alert store (open/refresh/resolve). It always runs — with nothing wrong it is a cheap per-tick
    // no-op — and, like every loop, records its own health so the watcher is itself watched. Its
    // lease keeps one node sending each alert.
    tracing::info!(
        interval_secs = config.alert_eval_interval_secs,
        "alert evaluator started"
    );
    let (config, store) = (Arc::clone(config), store.clone());
    job("alert_evaluator", move || {
        let (config, store, consumer) = (Arc::clone(&config), store.clone(), consumer.clone());
        async move { evaluate_alerts(&config, &store, consumer).await }
    })
}

/// One run of the alert evaluator, until shutdown: the channel is armed and vetted at each start.
async fn evaluate_alerts(
    config: &CloudConfig,
    store: &PostgresStore,
    consumer: Option<Arc<NatsConsumer>>,
) {
    // The dispatcher's delivery timeout, which the off-console channel shares.
    let webhook_timeout = Duration::from_secs(config.webhook_delivery_timeout_secs);
    let alert_interval = Duration::from_secs(config.alert_eval_interval_secs);
    let alert_thresholds = AlertThresholds {
        store_offline_secs: config.alert_store_offline_secs,
        relay_backlog_max: config.alert_relay_backlog_max,
        relay_oldest_secs: config.alert_relay_oldest_secs,
        jetstream_capacity_percent: config.alert_jetstream_capacity_percent,
        projector_stale_slack_secs: config.alert_projector_stale_slack_secs,
        print_agent_stalled_secs: config.alert_print_agent_stalled_secs,
        store_disk_free_percent: config.alert_store_disk_free_percent,
        store_disk_free_mib: config.alert_store_disk_free_mib,
    };
    let stream_probe = consumer.zip(config.nats.as_ref()).map(|(consumer, nats)| {
        alerts::probe::CursorProbe::new(consumer, nats.max_messages, nats.max_bytes)
    });
    let alert_channel = alert_channel(config, webhook_timeout).await;
    alerts::evaluator::run(
        alerts::ReadModels {
            registry: store.registry(),
            fleet: store.fleet(),
            webhooks: store.webhooks(),
            // The same ledger ingest files chain findings into (ADR-0132), so a finding raises its
            // alert on the next tick (ADR-0073 amendment 2026-10-31).
            chain_findings: Some(Arc::new(store.chain_anchors())),
            einvoice_submissions: Some(Arc::new(store.einvoice_submissions())),
            late_events: Some(Arc::new(store.clone())),
            unserved_orders: Some(Arc::new(store.order_queue())),
            expired_orders: Some(Arc::new(store.order_queue())),
        },
        store.task_health(),
        store.alerts(),
        alert_channel,
        stream_probe,
        SystemClock,
        alert_thresholds,
        alert_interval,
        shutdown_signal(),
    )
    .await;
}

/// The off-console alert channels: the webhook, when `alert_webhook_url` and its secret are
/// configured and the URL passes the SSRF vetting, and email, when `[alert_email]` is (ADR-0282).
async fn alert_channel(
    config: &CloudConfig,
    webhook_timeout: Duration,
) -> Option<
    alerts::BothChannels<alerts::WebhookAlertChannel<TlsWebhookSender>, alerts::EmailAlertChannel>,
> {
    let email = config.alert_email.clone().map(|settings| {
        // The host only: the recipients are people's addresses and the password is the deployer's.
        tracing::info!(smtp_host = %settings.smtp_host, "alert email channel armed");
        alerts::EmailAlertChannel::new(settings)
    });
    alerts::BothChannels::of(alert_webhook(config, webhook_timeout).await, email)
}

/// The webhook channel, when configured and vetted (ADR-0073 slice 4).
async fn alert_webhook(
    config: &CloudConfig,
    webhook_timeout: Duration,
) -> Option<alerts::WebhookAlertChannel<TlsWebhookSender>> {
    // The off-console channel (ADR-0073 slice 4), when one is configured. The URL is SSRF-vetted here
    // rather than per tick: a boot refusal is the right place to learn the ops endpoint resolves to a
    // private address, and re-vetting every minute would put a DNS lookup on the alert path.
    match (&config.alert_webhook_url, &config.alert_webhook_secret) {
        (Some(url), Some(secret)) => match webhook::vet_blocking(url).await {
            Ok(destination) => {
                tracing::info!(destination = %destination.url, "alert webhook channel armed");
                Some(alerts::WebhookAlertChannel::new(
                    TlsWebhookSender::new(webhook_timeout),
                    destination,
                    secret.clone(),
                ))
            }
            Err(rejection) => {
                // Not fatal: console alerting still works, and refusing to boot would take the whole
                // cloud down over a mistyped ops URL. Loud, though — somebody believes this is armed.
                tracing::error!(
                    %rejection,
                    "alert_webhook_url was refused; alerts stay console-only until it is corrected"
                );
                None
            }
        },
        // Console-only. Validated in pairs at load (`CloudConfig::validate`), so a half-set pair
        // never reaches here.
        _ => None,
    }
}

/// The scheduled-publish activator, which also settles releases.
pub(crate) fn scheduled_publish_activator(
    config: &CloudConfig,
    store: &PostgresStore,
) -> LeasedJob {
    // The scheduled-publish activator (ADR-0077, Track M3): applies effective-dated publishes (the
    // Tết-menu case) when their time arrives, through the same config tree the immediate publishes use.
    // It also settles releases (ADR-0125): a release's state is the roll-up of these same rows, so the
    // loop that applies them is the one that re-derives it.
    let scheduled_publish_interval = Duration::from_secs(config.scheduled_publish_interval_secs);
    tracing::info!(
        interval_secs = config.scheduled_publish_interval_secs,
        "scheduled-publish activator started"
    );
    let store = store.clone();
    job("scheduled_publish", move || {
        pos_cloud::scheduling::run(
            store.scheduled_publishes(),
            store.config_trees(),
            store.config_releases(),
            store.task_health(),
            SystemClock,
            scheduled_publish_interval,
            shutdown_signal(),
        )
    })
}

/// The people republisher, draining the stores whose people need publishing again.
pub(crate) fn people_republisher(
    store: &PostgresStore,
    audit: &Arc<dyn AuditRecorder>,
) -> LeasedJob {
    // The people republisher (ADR-0158): a migration that changes what roles grant queues the stores
    // whose people have been published (`people_republishes`, migration 0083), and this drains the
    // queue, at once and then every few minutes, publishing each store's people again exactly as
    // **Publish** on People does, under the system actor. A store whose node is already current is
    // given no new version; one that cannot be published keeps its row for the next drain.
    tracing::info!(
        interval_secs = people_republish::DRAIN_INTERVAL.as_secs(),
        "people republisher started"
    );
    let (store, audit) = (store.clone(), Arc::clone(audit));
    job("people_republish", move || {
        people_republish::run(
            store.people_republishes(),
            store.people(),
            store.config_trees(),
            Arc::clone(&audit),
            store.task_health(),
            SystemClock,
            people_republish::DRAIN_INTERVAL,
            shutdown_signal(),
        )
    })
}

/// The monitoring profile's heartbeat, when `[metrics]` is configured.
pub(crate) fn metrics_heartbeat(config: &CloudConfig) -> Option<JoinHandle<()>> {
    // The optional monitoring profile (metrics-vm → VictoriaMetrics, ADR-0031): a sparse liveness
    // heartbeat off the sales path, gated by [metrics] and off by default. Per
    // `docs/capacity-and-reliability.md` the profile is off below ~50 stores in favour of sparse
    // sampling, so a pilot cell leaves it unset. The sink's own bounded queue drops under pressure,
    // so a slow or dead backend never touches trading.
    if let Some(metrics) = config.metrics.as_ref() {
        match VmMetrics::connect(&metrics.url) {
            Ok(sink) => {
                let interval = Duration::from_secs(metrics.sample_interval_secs);
                tracing::info!(
                    url = %metrics.url,
                    interval_secs = metrics.sample_interval_secs,
                    "metrics heartbeat started (monitoring profile on)"
                );
                Some(tokio::spawn(pos_cloud::metrics::run(
                    sink,
                    SystemClock,
                    interval,
                    shutdown_signal(),
                )))
            }
            Err(error) => {
                tracing::error!(%error, "metrics url is not usable; the monitoring heartbeat is off");
                None
            }
        }
    } else {
        tracing::info!(
            "no [metrics] configured; the monitoring profile is off (sparse-sampling posture \
             below ~50 stores)"
        );
        None
    }
}

/// The store-archive retention sweep, where archiving is on at all.
pub(crate) fn archive_retention_sweep(
    config: &CloudConfig,
    store: &PostgresStore,
    artifacts: Option<&S3Blobs>,
) -> Option<LeasedJob> {
    // The store-archive retention sweep (ADR-0124 slice 3). It needs the same object store the
    // archives were uploaded to, and runs only where archiving is on at all, because a sweep with
    // nothing to sweep is a daily query for no reason.
    //
    // Why it exists is not disk. A store's archive is its whole database, buyer details included
    // (ADR-0107), taken *before* the masking cron redacted them; capping the archive window below
    // the subject window is what makes that redaction eventually true in the copies too. The
    // configuration refuses to start with the two windows the wrong way round, so by the time this
    // spawns the ordering already holds.
    let (Some(blobs), Some(_secret)) = (artifacts.cloned(), config.archive_key_secret.as_ref())
    else {
        return None;
    };
    let interval = Duration::from_secs(config.archive_retention_sweep_interval_secs);
    tracing::info!(
        archive_retention_days = config.archive_retention_days,
        interval_secs = config.archive_retention_sweep_interval_secs,
        "store-archive retention sweep started"
    );
    let (store, days) = (store.clone(), config.archive_retention_days);
    Some(job("archive_retention", move || {
        archive_retention::run(
            store.archives(),
            blobs.clone(),
            archive_retention::ArchiveWindow::days(days),
            SystemClock,
            store.task_health(),
            interval,
            shutdown_signal(),
        )
    }))
}

/// The event partition and archive job (ADR-0308), unless the deployment turned off both its
/// halves. Partitions are kept ahead with no object store; archiving needs one and its switch.
pub(crate) fn event_archive(
    config: &CloudConfig,
    store: &PostgresStore,
    artifacts: Option<&S3Blobs>,
) -> Option<LeasedJob> {
    let job = &config.event_archive;
    if job.partitions_ahead == 0 && !job.enabled {
        tracing::info!("event partitions and archiving are both off ([event_archive])");
        return None;
    }
    if job.enabled && artifacts.is_none() {
        tracing::warn!(
            "[event_archive] enabled is set but no [artifacts] object store is configured; \
             partitions are kept ahead and nothing is archived"
        );
    }
    tracing::info!(
        enabled = job.enabled,
        partitions_ahead = job.partitions_ahead,
        interval_secs = job.interval_secs,
        "event partition and archive job started"
    );
    let (store, artifacts, job) = (store.clone(), artifacts.cloned(), job.clone());
    Some(self::job("event_archive", move || {
        pos_cloud::event_archive::run(
            store.clone(),
            artifacts.clone(),
            pos_cloud::event_archive::PublishedFacts(store.config_trees()),
            job.clone(),
            SystemClock,
            store.task_health(),
            shutdown_signal(),
        )
    }))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    /// Writes its name to `stopped` when the loop holding it is dropped, which an aborted task
    /// is when its handle is awaited.
    struct Stopped(&'static str, Arc<Mutex<Vec<&'static str>>>);

    impl Drop for Stopped {
        fn drop(&mut self) {
            if let Ok(mut stopped) = self.1.lock() {
                stopped.push(self.0);
            }
        }
    }

    /// A loop that never ends on its own, as one stuck past its shutdown signal would be.
    fn stuck(name: &'static str, stopped: &Arc<Mutex<Vec<&'static str>>>) -> JoinHandle<()> {
        let stopped = Stopped(name, Arc::clone(stopped));
        tokio::spawn(async move {
            let _stopped = stopped;
            core::future::pending::<()>().await;
        })
    }

    #[tokio::test]
    async fn the_wind_down_aborts_every_stuck_loop_in_boot_order() {
        let stopped = Arc::new(Mutex::new(Vec::new()));
        let loops = Loops {
            leased: stuck("leased", &stopped),
            metrics: Some(stuck("metrics", &stopped)),
            config_wake: Some(stuck("config_wake", &stopped)),
        };

        tokio::time::timeout(Duration::from_secs(10), loops.wind_down())
            .await
            .expect("the wind-down aborts a stuck loop rather than waiting on it");

        assert_eq!(
            *stopped.lock().expect("not poisoned"),
            ["leased", "metrics", "config_wake"]
        );
    }

    #[tokio::test]
    async fn the_wind_down_skips_the_loops_that_are_off() {
        let stopped = Arc::new(Mutex::new(Vec::new()));
        let loops = Loops {
            leased: stuck("leased", &stopped),
            metrics: None,
            config_wake: None,
        };

        tokio::time::timeout(Duration::from_secs(10), loops.wind_down())
            .await
            .expect("the wind-down finishes");

        assert_eq!(*stopped.lock().expect("not poisoned"), ["leased"]);
    }
}
