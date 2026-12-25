// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The cloud's background loops, each started by its own step, in the order `run` starts them:
//! the ingest cursor, the rollup projector, the retention cron, the webhook dispatcher, the alert
//! evaluator, the scheduled-publish activator, the people republisher, the metrics heartbeat, and
//! the config wake sender when `[nats]` is set.
//! Each says at start whether it is on, and each drains on the process's shutdown.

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
use pos_cloud::people_republish;
use pos_cloud::retention::{self, RetentionPolicy};
use pos_cloud::webhook::{self, TlsWebhookSender};
use pos_cloud::{Cloud, CloudConfig, cursor, dashboard, erasures};
use pos_ports::PortError;
use store_postgres::PostgresStore;
use tokio::task::JoinHandle;

use crate::{consumer_config, shutdown_signal};

/// The background loops the boot spawns before it binds, held so the shutdown can wind them down.
pub(crate) struct Loops {
    cursor: Option<JoinHandle<Result<(), PortError>>>,
    projector: JoinHandle<()>,
    retention: Option<JoinHandle<()>>,
    operational_retention: JoinHandle<()>,
    webhook: JoinHandle<()>,
    alert: JoinHandle<()>,
    scheduled_publish: JoinHandle<()>,
    people_republish: JoinHandle<()>,
    metrics: Option<JoinHandle<()>>,
    config_wake: Option<JoinHandle<()>>,
    einvoice: JoinHandle<()>,
}

impl Loops {
    /// Spawns the loops in boot order: the ingest cursor, the rollup projector, the retention
    /// cron, the webhook dispatcher, the alert evaluator, the scheduled-publish activator, the
    /// people republisher and the metrics heartbeat.
    pub(crate) async fn spawn(
        config: &CloudConfig,
        cloud: &Cloud<PostgresStore>,
        store: &PostgresStore,
        audit: &Arc<dyn AuditRecorder>,
        wakes: Option<WakeQueue>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let (cursor, stream_probe, consumer) = ingest_cursor(config, cloud).await?;
        let config_wake = wakes
            .zip(consumer)
            .map(|(queue, consumer)| config_wake_sender(queue, &consumer, store));
        let projector = rollup_projector(config, store);
        let retention = Some(retention_cron(config, store));
        let operational_retention = operational_retention(config, store);
        let webhook = webhook_dispatcher(config, store);
        let alert = alert_evaluator(config, store, stream_probe).await;
        let scheduled_publish = scheduled_publish_activator(config, store);
        let people_republish = people_republisher(store, audit);
        let metrics = metrics_heartbeat(config);
        let einvoice = einvoice_submitter(store);
        Ok(Self {
            cursor,
            projector,
            retention,
            operational_retention,
            webhook,
            alert,
            scheduled_publish,
            people_republish,
            metrics,
            config_wake,
            einvoice,
        })
    }

    /// Winds the loops down once the server has stopped, with the archive retention sweep spawned
    /// after the bind in its place after the retention cron. Their own shutdown signals have
    /// already fired (same SIGINT); this awaits each one's clean exit, or aborts a stuck one.
    pub(crate) async fn wind_down(self, archive_retention: Option<JoinHandle<()>>) {
        if let Some(task) = self.cursor {
            task.abort();
            let _ = task.await;
        }
        self.projector.abort();
        let _ = self.projector.await;
        if let Some(task) = self.retention {
            task.abort();
            let _ = task.await;
        }
        if let Some(task) = archive_retention {
            task.abort();
            let _ = task.await;
        }
        self.operational_retention.abort();
        let _ = self.operational_retention.await;
        self.webhook.abort();
        let _ = self.webhook.await;
        self.alert.abort();
        let _ = self.alert.await;
        self.scheduled_publish.abort();
        let _ = self.scheduled_publish.await;
        self.people_republish.abort();
        let _ = self.people_republish.await;
        if let Some(task) = self.metrics {
            task.abort();
            let _ = task.await;
        }
        if let Some(task) = self.config_wake {
            task.abort();
            let _ = task.await;
        }
        self.einvoice.abort();
        let _ = self.einvoice.await;
    }
}

/// The e-invoice submitter (ADR-0241), which always runs: it reads each active store's log for
/// issued invoices and submits them through the sandbox provider, the only one until the owner
/// chooses a vendor. `POS_DEMO_EINVOICE=refuse` or `=timeout` scripts the sandbox for a demo.
pub(crate) fn einvoice_submitter(store: &PostgresStore) -> JoinHandle<()> {
    let provider = pos_cloud::einvoice::sandbox::SandboxEInvoice::new();
    match std::env::var("POS_DEMO_EINVOICE").as_deref() {
        Ok("refuse") => provider.set_mode(pos_cloud::einvoice::sandbox::SandboxMode::Refuse),
        Ok("timeout") => provider.set_mode(pos_cloud::einvoice::sandbox::SandboxMode::TimeOut),
        _ => {}
    }
    tracing::info!("e-invoice submitter started, through the sandbox provider");
    tokio::spawn(pos_cloud::einvoice::feed::run(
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
            // A vendor's number for an invoice issued "number pending" (ADR-0251).
            numbers: Arc::new(pos_cloud::einvoice::vendor_numbers::Published {
                trees: store.config_trees(),
                clock: SystemClock,
            }),
        },
        provider,
        SystemClock,
        shutdown_signal(),
    ))
}

/// The production ingest feed, if configured, and the probe the alert evaluator reads the stream
/// through.
pub(crate) async fn ingest_cursor(
    config: &CloudConfig,
    cloud: &Cloud<PostgresStore>,
) -> Result<
    (
        Option<JoinHandle<Result<(), PortError>>>,
        Option<alerts::probe::CursorProbe>,
        Option<Arc<NatsConsumer>>,
    ),
    Box<dyn std::error::Error>,
> {
    // The production ingest feed, if configured: a durable NATS cursor driving the same
    // `Cloud::ingest` the HTTP re-push target uses. Absent config leaves the cursor off, so the
    // cloud still serves and still ingests re-pushes — useful for a reconciliation-only deployment.
    // The probe shares this connection: the fleet stream's ceiling is reconciled and its fill read
    // on the alert tick (ADR-0087 Amendment 2), and opening a second connection to ask the same
    // broker the same question would be a second thing to configure and to fail.
    let mut stream_probe = None;
    let mut shared = None;
    let cursor_task = if let Some(nats) = config.nats.clone() {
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
        stream_probe = Some(alerts::probe::CursorProbe::new(
            Arc::clone(&consumer),
            nats.max_messages,
            nats.max_bytes,
        ));
        shared = Some(Arc::clone(&consumer));
        Some(tokio::spawn(cursor::run(
            consumer,
            cloud.clone(),
            shutdown_signal(),
        )))
    } else {
        tracing::info!(
            "no [nats] config; ingest cursor off (reconciliation re-push only), and the fleet \
             stream's ceiling is left as the stores created it"
        );
        None
    };
    Ok((cursor_task, stream_probe, shared))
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
pub(crate) fn rollup_projector(config: &CloudConfig, store: &PostgresStore) -> JoinHandle<()> {
    // The rollup projector: the single writer of the materialised rollup the `/v1` dashboard reads.
    // Ingest only appends to the log; this sweeps the fleet on an interval and folds each store's
    // new events into its rollup, so a dashboard is never more than one interval stale. The store is
    // both the event log it reads and the catalog of stores it iterates.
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
    tokio::spawn(dashboard::projector::run(
        store.clone(),
        store.rollups(),
        // The custom values, and the config tree a confirmed erasure is taken off (ADR-0206).
        erasures::CustomProjection::new(store.custom_values(), store.config_trees(), SystemClock),
        store.clone(),
        SystemClock,
        store.task_health(),
        settings,
        shutdown_signal(),
    ))
}

/// The retention / PII-masking cron. It always runs: a record kept with its own expiry, such as a
/// delivery order's recipient under its store's retention (ADR-0215), is masked when that comes.
/// Records without one are swept only when a retention period is configured.
pub(crate) fn retention_cron(config: &CloudConfig, store: &PostgresStore) -> JoinHandle<()> {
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
    tokio::spawn(retention::run(
        store.subjects(),
        config.retention_days.map(RetentionPolicy::from_days),
        SystemClock,
        store.task_health(),
        interval,
        shutdown_signal(),
    ))
}

/// The operational-records sweep (ADR-0282 decision 6), which always runs, daily.
pub(crate) fn operational_retention(config: &CloudConfig, store: &PostgresStore) -> JoinHandle<()> {
    tracing::info!(
        days = config.operational_retention_days,
        "operational retention sweep started"
    );
    tokio::spawn(pos_cloud::operational_retention::run(
        store.clone(),
        config.operational_retention_days,
        SystemClock,
        store.task_health(),
        shutdown_signal(),
    ))
}

/// The webhook dispatcher, which always runs.
pub(crate) fn webhook_dispatcher(config: &CloudConfig, store: &PostgresStore) -> JoinHandle<()> {
    // The webhook dispatcher: loads the enabled endpoints fleet-wide each tick, re-vets each URL,
    // delivers the events after each cursor over TLS, and persists progress (ADR-0032, ADR-0038). It
    // always runs — with no registered endpoints it is a cheap per-tick no-op — and reads the same
    // event log the projector does, as the trusted role.
    let webhook_interval = Duration::from_secs(config.webhook_dispatch_interval_secs);
    let webhook_timeout = Duration::from_secs(config.webhook_delivery_timeout_secs);
    tracing::info!(
        interval_secs = config.webhook_dispatch_interval_secs,
        delivery_timeout_secs = config.webhook_delivery_timeout_secs,
        "webhook dispatcher started"
    );
    tokio::spawn(webhook::runner::run(
        store.clone(),
        store.webhooks(),
        TlsWebhookSender::new(webhook_timeout),
        SystemClock,
        store.task_health(),
        webhook::runner::DispatchSettings {
            interval: webhook_interval,
            // Checked by `CloudConfig::validate` at boot, so a malformed list never reaches here.
            allowed_hosts: config.webhook_allowed_hosts().unwrap_or_default(),
        },
        shutdown_signal(),
    ))
}

/// The alert evaluator, with the off-console channel when one is configured.
pub(crate) async fn alert_evaluator(
    config: &CloudConfig,
    store: &PostgresStore,
    stream_probe: Option<alerts::probe::CursorProbe>,
) -> JoinHandle<()> {
    // The dispatcher's delivery timeout, which the off-console channel shares.
    let webhook_timeout = Duration::from_secs(config.webhook_delivery_timeout_secs);
    // The alert evaluator (ADR-0073, Track O2): each tick it reads the fleet, task-health, and webhook
    // read models, decides which operational conditions are firing, and reconciles them against the
    // alert store (open/refresh/resolve). It always runs — with nothing wrong it is a cheap per-tick
    // no-op — and, like every loop, records its own health so the watcher is itself watched.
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
    tracing::info!(
        interval_secs = config.alert_eval_interval_secs,
        "alert evaluator started"
    );
    let alert_channel = alert_channel(config, webhook_timeout).await;
    tokio::spawn(alerts::evaluator::run(
        alerts::ReadModels {
            registry: store.registry(),
            fleet: store.fleet(),
            webhooks: store.webhooks(),
            // The same ledger ingest files chain findings into (ADR-0132), so a finding raises its
            // alert on the next tick (ADR-0073 amendment 2026-10-31).
            chain_findings: Some(Arc::new(store.chain_anchors())),
            einvoice_submissions: Some(Arc::new(store.einvoice_submissions())),
        },
        store.task_health(),
        store.alerts(),
        alert_channel,
        stream_probe,
        SystemClock,
        alert_thresholds,
        alert_interval,
        shutdown_signal(),
    ))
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
) -> JoinHandle<()> {
    // The scheduled-publish activator (ADR-0077, Track M3): applies effective-dated publishes (the
    // Tết-menu case) when their time arrives, through the same config tree the immediate publishes use.
    // It also settles releases (ADR-0125): a release's state is the roll-up of these same rows, so the
    // loop that applies them is the one that re-derives it.
    let scheduled_publish_interval = Duration::from_secs(config.scheduled_publish_interval_secs);
    tracing::info!(
        interval_secs = config.scheduled_publish_interval_secs,
        "scheduled-publish activator started"
    );
    tokio::spawn(pos_cloud::scheduling::run(
        store.scheduled_publishes(),
        store.config_trees(),
        store.config_releases(),
        store.task_health(),
        SystemClock,
        scheduled_publish_interval,
        shutdown_signal(),
    ))
}

/// The people republisher, draining the stores whose people need publishing again.
pub(crate) fn people_republisher(
    store: &PostgresStore,
    audit: &Arc<dyn AuditRecorder>,
) -> JoinHandle<()> {
    // The people republisher (ADR-0158): a migration that changes what roles grant queues the stores
    // whose people have been published (`people_republishes`, migration 0083), and this drains the
    // queue, at once and then every few minutes, publishing each store's people again exactly as
    // **Publish** on People does, under the system actor. A store whose node is already current is
    // given no new version; one that cannot be published keeps its row for the next drain.
    tracing::info!(
        interval_secs = people_republish::DRAIN_INTERVAL.as_secs(),
        "people republisher started"
    );
    tokio::spawn(people_republish::run(
        store.people_republishes(),
        store.people(),
        store.config_trees(),
        Arc::clone(audit),
        store.task_health(),
        SystemClock,
        people_republish::DRAIN_INTERVAL,
        shutdown_signal(),
    ))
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
) -> Option<JoinHandle<()>> {
    // The store-archive retention sweep (ADR-0124 slice 3). It needs the same object store the
    // archives were uploaded to, which is why it is spawned here rather than beside the subject
    // cron above — and only where archiving is on at all, because a sweep with nothing to sweep is
    // a daily query for no reason.
    //
    // Why it exists is not disk. A store's archive is its whole database, buyer details included
    // (ADR-0107), taken *before* the masking cron redacted them; capping the archive window below
    // the subject window is what makes that redaction eventually true in the copies too. The
    // configuration refuses to start with the two windows the wrong way round, so by the time this
    // spawns the ordering already holds.
    match (artifacts.cloned(), config.archive_key_secret.as_ref()) {
        (Some(blobs), Some(_secret)) => {
            let interval = Duration::from_secs(config.archive_retention_sweep_interval_secs);
            tracing::info!(
                archive_retention_days = config.archive_retention_days,
                interval_secs = config.archive_retention_sweep_interval_secs,
                "store-archive retention sweep started"
            );
            Some(tokio::spawn(archive_retention::run(
                store.archives(),
                blobs,
                archive_retention::ArchiveWindow::days(config.archive_retention_days),
                SystemClock,
                store.task_health(),
                interval,
                shutdown_signal(),
            )))
        }
        _other => None,
    }
}

/// The event partition and archive job (ADR-0308), unless the deployment turned off both its
/// halves. Partitions are kept ahead with no object store; archiving needs one and its switch.
pub(crate) fn event_archive(
    config: &CloudConfig,
    store: &PostgresStore,
    artifacts: Option<&S3Blobs>,
) -> Option<JoinHandle<()>> {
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
    Some(tokio::spawn(pos_cloud::event_archive::run(
        store.clone(),
        artifacts.cloned(),
        pos_cloud::event_archive::PublishedFacts(store.config_trees()),
        job.clone(),
        SystemClock,
        store.task_health(),
        shutdown_signal(),
    )))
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
    fn stuck<T: Send + 'static>(
        name: &'static str,
        stopped: &Arc<Mutex<Vec<&'static str>>>,
    ) -> JoinHandle<T> {
        let stopped = Stopped(name, Arc::clone(stopped));
        tokio::spawn(async move {
            let _stopped = stopped;
            core::future::pending::<T>().await
        })
    }

    #[tokio::test]
    async fn the_wind_down_aborts_every_stuck_loop_in_boot_order() {
        let stopped = Arc::new(Mutex::new(Vec::new()));
        let loops = Loops {
            cursor: Some(stuck("cursor", &stopped)),
            projector: stuck("projector", &stopped),
            retention: Some(stuck("retention", &stopped)),
            operational_retention: stuck("operational_retention", &stopped),
            webhook: stuck("webhook", &stopped),
            alert: stuck("alert", &stopped),
            scheduled_publish: stuck("scheduled_publish", &stopped),
            people_republish: stuck("people_republish", &stopped),
            metrics: Some(stuck("metrics", &stopped)),
            config_wake: Some(stuck("config_wake", &stopped)),
            einvoice: stuck("einvoice", &stopped),
        };
        let archive_retention = Some(stuck("archive_retention", &stopped));

        tokio::time::timeout(Duration::from_secs(10), loops.wind_down(archive_retention))
            .await
            .expect("the wind-down aborts a stuck loop rather than waiting on it");

        assert_eq!(
            *stopped.lock().expect("not poisoned"),
            [
                "cursor",
                "projector",
                "retention",
                "archive_retention",
                "operational_retention",
                "webhook",
                "alert",
                "scheduled_publish",
                "people_republish",
                "metrics",
                "config_wake",
                "einvoice",
            ]
        );
    }

    #[tokio::test]
    async fn the_wind_down_skips_the_loops_that_are_off() {
        let stopped = Arc::new(Mutex::new(Vec::new()));
        let loops = Loops {
            cursor: None,
            projector: stuck("projector", &stopped),
            retention: None,
            operational_retention: stuck("operational_retention", &stopped),
            webhook: stuck("webhook", &stopped),
            alert: stuck("alert", &stopped),
            scheduled_publish: stuck("scheduled_publish", &stopped),
            people_republish: stuck("people_republish", &stopped),
            metrics: None,
            config_wake: None,
            einvoice: stuck("einvoice", &stopped),
        };

        tokio::time::timeout(Duration::from_secs(10), loops.wind_down(None))
            .await
            .expect("the wind-down finishes");

        assert_eq!(
            *stopped.lock().expect("not poisoned"),
            [
                "projector",
                "operational_retention",
                "webhook",
                "alert",
                "scheduled_publish",
                "people_republish",
                "einvoice",
            ]
        );
    }
}
