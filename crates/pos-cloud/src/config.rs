// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Cloud configuration.
//!
//! The process's own boot configuration: where to bind, how to reach PostgreSQL, and — optionally —
//! the NATS cursor that feeds ingest in production ([`crate::cursor`]). The four-level
//! Tenant→Brand→Store→Device config tree the cloud *serves* (`docs/roadmap.md` P7) is a later slice;
//! this is not that.

use std::net::SocketAddr;

use serde::Deserialize;

use crate::webhook::sign::SigningSecret;

mod alert_email;
mod database;
mod einvoice;
mod guest_qr;
mod job_lease;
mod projector;
pub use alert_email::{AlertEmail, SmtpTls};
pub use database::DatabaseConfig;
pub use einvoice::EInvoiceConfig;
pub use guest_qr::{GuestQrConfig, TableLimit};
pub use job_lease::JobLeaseConfig;
pub use projector::ProjectorConfig;

/// How many messages one cursor pull gathers, when the config does not say.
const fn default_batch() -> usize {
    256
}

/// How long one cursor pull waits for a full batch, in seconds, when the config does not say.
const fn default_expires_secs() -> u64 {
    5
}

/// The subject every store publishes to when the config does not say: the one the console's
/// new-store wizard writes into each store's `config.toml`
/// ([ADR-0087](../../../docs/adr/0087-edge-relay-and-event-publish.md) Amendment 1).
fn default_fleet_subject() -> String {
    "pos.fleet.events".to_owned()
}

/// The fleet stream's message ceiling when the config does not say — the same figure the edge
/// creates a fresh stream with, so an operator who never edits it sees no change
/// ([ADR-0087](../../../docs/adr/0087-edge-relay-and-event-publish.md) Amendment 2).
const fn default_nats_max_messages() -> i64 {
    1_000_000
}

/// The fleet stream's byte ceiling when the config does not say — 1 GiB, matching the edge's
/// first-boot floor for the same reason.
const fn default_nats_max_bytes() -> i64 {
    1_073_741_824
}

/// How often the rollup projector sweeps the fleet, in seconds, when the config does not say.
const fn default_projector_interval_secs() -> u64 {
    30
}

/// How long a super-admin session is valid, in seconds, when the config does not say — eight hours,
/// a working day, after which the admin signs in again ([ADR-0034](../../../docs/adr/0034-super-admin-auth.md)).
/// Since [ADR-0067](../../../docs/adr/0067-multi-admin-console-rbac.md) slice 4 this is the **absolute
/// cap**: a session can never live past `login + this`, however active it is.
const fn default_admin_session_ttl_secs() -> u64 {
    8 * 60 * 60
}

/// How long a console-admin session may sit idle before it expires, in seconds, when the config does
/// not say — thirty minutes ([ADR-0067](../../../docs/adr/0067-multi-admin-console-rbac.md) slice 4).
/// A real request slides the session forward by this window (up to the absolute cap
/// [`default_admin_session_ttl_secs`]); the lightweight liveness poll does not, so a genuinely idle
/// session still times out. Kept well below the absolute cap so the idle timeout actually bites.
const fn default_admin_session_idle_ttl_secs() -> u64 {
    30 * 60
}

/// How long a console-admin invitation stays acceptable, in seconds, when the config does not say —
/// three days, ample to hand the invite link over out-of-band ([ADR-0067](../../../docs/adr/0067-multi-admin-console-rbac.md)).
const fn default_admin_invite_ttl_secs() -> u64 {
    3 * 24 * 60 * 60
}

/// How often the retention cron sweeps for records past their period, in seconds, when the config
/// does not say — daily, ample for a period measured in months ([ADR-0035](../../../docs/adr/0035-retention-and-pii-masking.md)).
/// A month of sealed archives, which is a recovery reach measured in weeks rather than the days a
/// tighter window would give and the years an unbounded one would.
const fn default_archive_retention_days() -> u32 {
    30
}

/// How long resolved alerts and expired console sessions are kept, in days, when the config does not
/// say ([ADR-0282](../../../docs/adr/0282-alerts-can-be-emailed-and-operational-records-are-kept-for-a-configured-time.md)
/// decision 6).
const fn default_operational_retention_days() -> u32 {
    90
}

const fn default_retention_sweep_interval_secs() -> u64 {
    24 * 60 * 60
}

/// How many sign-in attempts one client (IP, and later email) may make within the rate-limit window
/// before `/admin/login` refuses with a `429`, when the config does not say — ten, generous for a
/// fat-fingered password/TOTP yet far below what an online brute-force needs
/// ([ADR-0067](../../../docs/adr/0067-multi-admin-console-rbac.md) slice 5).
/// How many `/v1/orders` calls one tenant may make within the window, when the config does not say
/// — 300, which at the one-minute default window is five orders a second for a whole integrator.
/// A busy store takes single-digit orders a minute, so this is generous by design; it exists to
/// bound a runaway retry loop, not to shape normal traffic (roadmap **Q5**).
const fn default_orders_max_requests() -> usize {
    300
}

/// The sliding rate-limit window for `/v1/orders`, in seconds, when the config does not say — one
/// minute, so the limit reads as a per-second rate (roadmap **Q5**).
const fn default_orders_window_secs() -> u64 {
    60
}

/// How many `/sync/*` requests one client connection may make within the window, when the config
/// does not say — 600, ten a second. A healthy store polls the relay every five seconds and pulls
/// config far less often, so this is around fifty times its normal rate; what it stops is a box
/// wedged in a tight retry loop costing the cloud a database round trip per iteration
/// (roadmap **Q5**).
const fn default_sync_max_requests() -> usize {
    600
}

/// The sliding rate-limit window for `/sync/*`, in seconds, when the config does not say — one
/// minute (roadmap **Q5**).
const fn default_sync_window_secs() -> u64 {
    60
}

const fn default_admin_login_max_attempts() -> usize {
    10
}

/// The sliding rate-limit window for `/admin/login`, in seconds, when the config does not say — five
/// minutes ([ADR-0067](../../../docs/adr/0067-multi-admin-console-rbac.md) slice 5).
const fn default_admin_login_window_secs() -> u64 {
    5 * 60
}

/// How often the webhook dispatcher sweeps the enabled fleet, in seconds, when the config does not
/// say — ten seconds, prompt enough that a subscriber sees an event soon after it lands
/// ([ADR-0032](../../../docs/adr/0032-webhooks.md)).
const fn default_webhook_dispatch_interval_secs() -> u64 {
    10
}

/// How long one webhook delivery may take before it is abandoned as failed, in seconds, when the
/// config does not say — ten seconds, so a black-hole endpoint cannot wedge the dispatch loop
/// ([ADR-0038](../../../docs/adr/0038-webhook-tls-sender.md)).
const fn default_webhook_delivery_timeout_secs() -> u64 {
    10
}

/// How often the metrics heartbeat samples, in seconds, when the monitoring profile is on but the
/// config does not say — 60, the low end of `docs/capacity-and-reliability.md`'s 60–120s sparse
/// sampling cadence.
const fn default_metrics_interval_secs() -> u64 {
    60
}

/// How often the alert evaluator sweeps the read models, in seconds, when the config does not say —
/// one minute ([ADR-0073](../../../docs/adr/0073-alerting.md), Track O2).
const fn default_alert_eval_interval_secs() -> u64 {
    60
}

/// How often the scheduled-publish activator checks for due publishes, in seconds. Thirty seconds is
/// fine granularity for an effective-dated publish (a Tết menu switching at midnight is not to the
/// second) and cheap — one indexed query per tick (ADR-0077, Track M3).
const fn default_scheduled_publish_interval_secs() -> u64 {
    30
}

/// How long a store may be silent before an alert fires, in seconds, when the config does not say —
/// five minutes (the O2 minimum set; the Fleet screen's own online view stays at three).
const fn default_alert_store_offline_secs() -> u64 {
    5 * 60
}

/// The relay backlog count at or above which a store's queue alerts, when the config does not say.
const fn default_alert_relay_backlog_max() -> u64 {
    100
}

/// How long the oldest still-pending relayed order may sit before the queue alerts, in seconds, when
/// the config does not say — fifteen minutes.
const fn default_alert_relay_oldest_secs() -> u64 {
    15 * 60
}

/// Extra seconds past a background loop's own interval before its silence alerts as stale, when the
/// config does not say.
const fn default_alert_projector_stale_slack_secs() -> u64 {
    60
}

/// Whether a cloud whose database nobody copies says so, when the config does not say.
const fn default_alert_backup_behind() -> bool {
    true
}

/// How long a print agent's oldest unacknowledged job may wait before it alerts, when the config
/// does not say — five minutes, half the edge's `JOB_TTL`
/// ([ADR-0112](../../../docs/adr/0112-print-agents.md)), so the alert arrives while the tickets it is
/// about can still be saved.
const fn default_alert_print_agent_stalled_secs() -> u64 {
    5 * 60
}

/// The share of a store's database volume, in percent, below which its free space alerts, when the
/// config does not say ([ADR-0284](../../../docs/adr/0284-a-store-reports-its-free-disk-and-the-cloud-alerts-before-it-fills.md)).
const fn default_alert_store_disk_free_percent() -> u32 {
    10
}

/// The free space, in MiB, below which a store's volume alerts whatever its size, when the config
/// does not say (ADR-0284).
const fn default_alert_store_disk_free_mib() -> u64 {
    2048
}

/// Percent-of-capacity at or above which the store→cloud stream alerts, when the config does not say —
/// eighty (`docs/capacity-and-reliability.md`).
const fn default_alert_jetstream_capacity_percent() -> u32 {
    80
}

/// How many proxies in front of this process are trusted to have appended to `X-Forwarded-For`, when
/// the config does not say — **one**, the TLS-terminating Caddy of ADR-0044, which is what every
/// posture except `TLS_MODE=external` deploys.
const fn default_trusted_proxy_hops() -> usize {
    1
}

/// How the `pos_cloud` process boots.
#[derive(Debug, Clone, Deserialize)]
pub struct CloudConfig {
    /// The address the HTTP server binds.
    pub bind: SocketAddr,
    /// The PostgreSQL connection string, in libpq form
    /// (`host=… port=… user=… dbname=…`).
    pub database_url: String,
    /// `[database]`: the connections a node keeps, and how long anything may wait on them.
    #[serde(default)]
    pub database: DatabaseConfig,
    /// The NATS cursor that drives ingest. Absent means the cursor is off and events arrive only
    /// through the `/internal/ingest` reconciliation re-push.
    #[serde(default)]
    pub nats: Option<NatsIngestConfig>,
    /// How often the rollup projector sweeps the fleet to keep dashboards current, in seconds.
    #[serde(default = "default_projector_interval_secs")]
    pub projector_interval_secs: u64,
    /// How the background jobs' leases are held (`[job_lease]`,
    /// [ADR-0309](../../../docs/adr/0309-the-clouds-background-jobs-run-on-one-node-under-a-postgresql-lease.md)).
    #[serde(default)]
    pub job_lease: JobLeaseConfig,
    /// `[projector]`: how many stores a pass projects at once, and how long kept bills last.
    #[serde(default)]
    pub projector: ProjectorConfig,

    /// `[einvoice]`: how many invoices of a connection are submitted at once.
    #[serde(default)]
    pub einvoice: EInvoiceConfig,
    /// How long a super-admin session cookie stays valid, in seconds — the **absolute cap** a session
    /// can never live past ([ADR-0034](../../../docs/adr/0034-super-admin-auth.md),
    /// [ADR-0067](../../../docs/adr/0067-multi-admin-console-rbac.md) slice 4).
    #[serde(default = "default_admin_session_ttl_secs")]
    pub admin_session_ttl_secs: u64,
    /// How long a console-admin session may sit idle before it expires, in seconds — the sliding idle
    /// window, bounded by [`Self::admin_session_ttl_secs`]
    /// ([ADR-0067](../../../docs/adr/0067-multi-admin-console-rbac.md) slice 4).
    #[serde(default = "default_admin_session_idle_ttl_secs")]
    pub admin_session_idle_ttl_secs: u64,
    /// How many `/admin/login` attempts one client may make within
    /// [`Self::admin_login_window_secs`] before the endpoint refuses with a `429`
    /// ([ADR-0067](../../../docs/adr/0067-multi-admin-console-rbac.md) slice 5).
    #[serde(default = "default_admin_login_max_attempts")]
    pub admin_login_max_attempts: usize,
    /// The sliding rate-limit window for `/admin/login`, in seconds
    /// ([ADR-0067](../../../docs/adr/0067-multi-admin-console-rbac.md) slice 5).
    #[serde(default = "default_admin_login_window_secs")]
    pub admin_login_window_secs: u64,
    /// How many `POST`/`GET /v1/orders` calls one **tenant** may make within
    /// [`Self::orders_window_secs`] before the intake refuses with a `429` (roadmap **Q5**).
    /// Per tenant, not per connection: the intake is shared between integrators, so what is worth
    /// preventing is one marketplace's runaway loop consuming the capacity the others need.
    #[serde(default = "default_orders_max_requests")]
    pub orders_max_requests: usize,
    /// The sliding rate-limit window for `/v1/orders`, in seconds (roadmap **Q5**).
    #[serde(default = "default_orders_window_secs")]
    pub orders_window_secs: u64,
    /// How many store-facing `/sync/*` requests one **client connection** may make within
    /// [`Self::sync_window_secs`] before a `429` (roadmap **Q5**). Per connection, and checked
    /// before authentication: the store id lives in the caller-supplied path, so keying on it would
    /// let anyone exhaust a named shop's budget.
    #[serde(default = "default_sync_max_requests")]
    pub sync_max_requests: usize,
    /// The sliding rate-limit window for `/sync/*`, in seconds (roadmap **Q5**).
    #[serde(default = "default_sync_window_secs")]
    pub sync_window_secs: u64,
    /// How long a console-admin invitation stays acceptable, in seconds
    /// ([ADR-0067](../../../docs/adr/0067-multi-admin-console-rbac.md)).
    #[serde(default = "default_admin_invite_ttl_secs")]
    pub admin_invite_ttl_secs: u64,
    /// The one-time super-admin setup token that gates first-boot enrolment
    /// ([ADR-0045](../../../docs/adr/0045-first-boot-admin-enrolment.md)). **No default**: when it is
    /// absent the `/admin/setup` route is off (a `404`). `bootstrap.sh` mints it into this file on the
    /// first deploy and it is removed once the first super-admin is enrolled.
    #[serde(default)]
    pub admin_setup_token: Option<String>,
    /// How long personal data is retained before the cron masks it, in days
    /// ([ADR-0035](../../../docs/adr/0035-retention-and-pii-masking.md)). **No default**: the period
    /// is a legal decision, not a code guess, so when it is absent the retention cron does not run at
    /// all (masking on a guessed schedule would erase data early or keep it too long, both
    /// violations). Set it from the country's configured value.
    #[serde(default)]
    pub retention_days: Option<u32>,
    /// How often the retention cron sweeps for records past their period, in seconds.
    #[serde(default = "default_retention_sweep_interval_secs")]
    pub retention_sweep_interval_secs: u64,
    /// How many days a store's sealed archive is kept before the cloud removes it
    /// ([ADR-0124](../../../docs/adr/0124-a-store-that-can-be-restored.md)). Defaults to 30.
    ///
    /// **This must stay below [`Self::retention_days`], and [`Self::validate`] enforces it.** An
    /// archive is a store's whole database, buyer details included (ADR-0107), taken *before* the
    /// masking cron redacted them. Keeping archives longer than the subject window would mean the
    /// redaction was true in the live row and false in the copy — the masking would look done and
    /// would not be. Capping the archive window below it is what makes it eventually true
    /// everywhere, with nobody having to remember.
    ///
    /// Unlike `retention_days` this **does** have a default, and the difference is deliberate: a
    /// guessed masking period erases personal data early or keeps it too long, both violations,
    /// whereas a guessed archive window only decides how far back a restore can reach — and a
    /// default that keeps a month of backups is a better failure than one that keeps none.
    /// `0` is refused: an archive deleted the moment it lands is a backup that never existed.
    #[serde(default = "default_archive_retention_days")]
    pub archive_retention_days: u32,
    /// How long resolved alerts and expired console sessions are kept, in days, from 7 to 3650
    /// (ADR-0282 decision 6). A daily sweep deletes what is older; open alerts and live sessions are
    /// never touched.
    #[serde(default = "default_operational_retention_days")]
    pub operational_retention_days: u32,
    /// How the event partition and archive job runs (ADR-0308). Archiving is off by default; how
    /// long events stay is the cell database's policy rows, not this.
    #[serde(default)]
    pub event_archive: crate::event_archive::EventArchiveConfig,
    /// The guest QR page's deployment limits, the `[guest_qr]` table ([`GuestQrConfig`]).
    #[serde(default)]
    pub guest_qr: GuestQrConfig,
    /// How often the archive-retention sweep runs, in seconds. Defaults to daily.
    #[serde(default = "default_retention_sweep_interval_secs")]
    pub archive_retention_sweep_interval_secs: u64,
    /// How often the webhook dispatcher sweeps the enabled fleet, in seconds
    /// ([ADR-0032](../../../docs/adr/0032-webhooks.md)).
    #[serde(default = "default_webhook_dispatch_interval_secs")]
    pub webhook_dispatch_interval_secs: u64,
    /// How long one webhook delivery may take before it is abandoned as failed, in seconds
    /// ([ADR-0038](../../../docs/adr/0038-webhook-tls-sender.md)).
    #[serde(default = "default_webhook_delivery_timeout_secs")]
    pub webhook_delivery_timeout_secs: u64,
    /// The only hosts a webhook may be registered for or delivered to, as host names, IP literals
    /// or `*.example.com` patterns (ADR-0287 decision 5). It narrows the SSRF rules, never widens
    /// them. Empty, the default: any public host.
    #[serde(default)]
    pub webhook_allowed_hosts: Vec<String>,
    /// The secret the cloud signs and verifies table QR tokens with
    /// ([ADR-0057](../../../docs/adr/0057-qr-ordering.md)). **No default**: a guest QR order carries no
    /// API key — the signed token is its only credential — so without a secret the `/v1/qr/orders`
    /// endpoint is off (any token would be unverifiable). `bootstrap.sh` mints it into this file, the
    /// same way it mints the admin setup token; it never leaves the server.
    #[serde(default)]
    pub table_token_secret: Option<String>,
    /// The table-token secret before the last rotation, still accepted for verification until
    /// [`Self::table_token_secret_previous_until_time`] so printed QR codes keep working while new
    /// ones are printed ([ADR-0280](../../../docs/adr/0280-every-key-belongs-to-the-deployment-that-generated-it.md)
    /// rule 3). Never used to mint. `pos-cloud keys rotate table-token` writes both keys.
    #[serde(default)]
    pub table_token_secret_previous: Option<String>,
    /// Until when (Unix milliseconds) [`Self::table_token_secret_previous`] is accepted. Without it
    /// the previous secret is not accepted at all: an overlap always ends.
    #[serde(default)]
    pub table_token_secret_previous_until_time: Option<i64>,
    /// The guest page's own host, such as `order.example.com`
    /// ([ADR-0283](../../../docs/adr/0283-the-guest-page-gets-its-own-host-a-kiosk-is-locked-to-its-address-and-vendor-webhooks-are-limited-after-the-signature.md)
    /// decision 1, security finding G1). When set, that host serves only `/qr/*`, `/v1/qr/*` and
    /// `/health`, the console's host redirects `/qr/` there, and the console prints table codes
    /// with it. **No default**: it needs a DNS name the deployer owns; `bootstrap.sh` writes it from
    /// `GUEST_DOMAIN`. Unset, the guest page stays on the console's host as before.
    #[serde(default)]
    pub guest_host: Option<String>,
    /// The shared secret the three `/internal/*` routes require in `X-Pos-Internal-Key`
    /// ([ADR-0097](../../../docs/adr/0097-internal-route-authentication.md)).
    ///
    /// **Required**, unlike the two secrets above: [`validate`](CloudConfig::validate) refuses to
    /// start without it. Absence cannot mean "authentication off" here, because this struct is not
    /// `#[serde(deny_unknown_fields)]` — so `internal_shared_secet`, one transposed letter, would
    /// deserialise to `None` and leave a mode-0600 file that reads as armed in front of an open
    /// surface. A boot refusal is the only way that typo is loud.
    ///
    /// `bootstrap.sh` mints it into this file. It is cloud-side only and never reaches a store box:
    /// one transport serves both `/activate` and `/internal/*`, so an edge that attached it
    /// unconditionally would send it to an unauthenticated pre-activation endpoint.
    #[serde(default)]
    pub internal_shared_secret: Option<InternalSecret>,
    /// The box-local secret every store's archive key is wrapped under
    /// ([ADR-0124](../../../docs/adr/0124-a-store-that-can-be-restored.md) Amendment 1). 64
    /// hexadecimal characters — `openssl rand -hex 32`.
    ///
    /// **Optional, and its absence turns store archives off rather than weakening them.** Without
    /// it the two `/sync` archive routes are not mounted at all and boot says so, on the same
    /// principle as `[artifacts]`: a route that always answers `503` is worse than one honestly
    /// absent. What is *not* acceptable is storing a usable key in a column, because
    /// `deploy/backup.sh` ships a `pg_dump` of this database to the same off-box tier the archives
    /// sync to — so a plaintext key would travel to the same bucket as the ciphertext it opens.
    ///
    /// `bootstrap.sh` mints it into this file, like `internal_shared_secret`, and it never leaves
    /// the box. It is emphatically not a store's key: a till receives only its own, over `/sync`.
    #[serde(default)]
    pub archive_key_secret: Option<crate::archive::ArchiveSecret>,
    /// The box-local key every vendor connection's secret fields are sealed under
    /// ([ADR-0153](../../../docs/adr/0153-a-vendor-is-a-provider-the-cloud-chooses.md) decision 4).
    /// 64 hexadecimal characters — `openssl rand -hex 32`.
    ///
    /// **Optional.** Without it the connection routes still read and write settings, and refuse a
    /// write that carries a secret with a `503` that names this key, rather than store a password
    /// in the clear. Kept out of the database for the reason `archive_key_secret` is: the off-box
    /// `pg_dump` must not carry a key beside the ciphertext it opens. `bootstrap.sh` mints it, and
    /// losing it orphans every secret sealed under it, so it is never rotated in place.
    #[serde(default)]
    pub integration_secret: Option<crate::connections::ConnectionSecret>,
    /// Where the environment key that wraps every tenant key is kept
    /// ([ADR-0217](../../../docs/adr/0217-secrets-are-sealed-under-versioned-tenant-keys.md)
    /// decision 5): `file` (the default), `integration_secret` itself, for development and
    /// demonstrations only; or `systemd-creds`, the versioned keys systemd decrypted from the
    /// host's TPM2-sealed credentials into [`Self::key_credentials_dir`]. Production must not run
    /// on `file`.
    #[serde(default)]
    pub key_keeper: crate::keys::KeeperChoice,
    /// The directory the `systemd-creds` keeper reads `pos-cloud-environment-key-v<N>` from.
    /// Unset, `$CREDENTIALS_DIRECTORY`, which systemd sets for a service that loads credentials.
    #[serde(default)]
    pub key_credentials_dir: Option<std::path::PathBuf>,
    /// The optional monitoring profile (metrics-vm → `VictoriaMetrics`,
    /// [ADR-0031](../../../docs/adr/0031-cloud-adapter-transports.md)). **No default / off**: per
    /// `docs/capacity-and-reliability.md` the monitoring profile is off below ~50 stores in favour of
    /// sparse sampling straight into PostgreSQL, so a pilot cell leaves this unset and emits no
    /// telemetry. Set it only when the `monitoring` compose profile is running.
    #[serde(default)]
    pub metrics: Option<MetricsConfig>,
    /// How often the alert evaluator sweeps the read models, in seconds
    /// ([ADR-0073](../../../docs/adr/0073-alerting.md), Track O2).
    #[serde(default = "default_alert_eval_interval_secs")]
    pub alert_eval_interval_secs: u64,
    /// Where newly-opened alerts are pushed off-console, or unset for console-only alerting
    /// ([ADR-0073](../../../docs/adr/0073-alerting.md) slice 4).
    ///
    /// **Unset is a supported posture, not a gap.** The in-console channel — the `alerts` table the
    /// notification bell reads — is the primary one and always runs. This adds the push that wakes
    /// somebody at 02:00, and a deployment that watches its console during the hours it cares about
    /// does not need it.
    ///
    /// One URL for the whole deployment rather than one per tenant: the conditions delivered here
    /// include server-wide ones (the projector is unhealthy, the stream is near capacity) that belong
    /// to no tenant. It is SSRF-vetted at boot through the same [`crate::webhook::vet`] the tenant
    /// webhooks use, so a private or link-local address is refused there rather than here.
    #[serde(default)]
    pub alert_webhook_url: Option<String>,
    /// The HMAC secret newly-opened alert batches are signed with, required whenever
    /// [`Self::alert_webhook_url`] is set (ADR-0073 slice 4, ADR-0032's signature scheme).
    ///
    /// Unsigned alerts would let anyone who learns the URL post fabricated ones — "every store is
    /// offline" is a convincing thing to be told — so a URL without a secret is a boot refusal rather
    /// than a warning. Generate it with `openssl rand -hex 32` and give the same value to the
    /// receiver.
    #[serde(default)]
    pub alert_webhook_secret: Option<SigningSecret>,
    /// The deployer's SMTP server for the email alert channel, or `None` for no email
    /// ([ADR-0282](../../../docs/adr/0282-alerts-can-be-emailed-and-operational-records-are-kept-for-a-configured-time.md)).
    /// Armed beside the webhook, not instead of it.
    #[serde(default)]
    pub alert_email: Option<AlertEmail>,
    /// How often the scheduled-publish activator applies due publishes, in seconds
    /// ([ADR-0077](../../../docs/adr/0077-campaigns-and-scheduling.md), Track M3).
    #[serde(default = "default_scheduled_publish_interval_secs")]
    pub scheduled_publish_interval_secs: u64,
    /// How long a store may be silent before a store-offline alert fires, in seconds (ADR-0073).
    #[serde(default = "default_alert_store_offline_secs")]
    pub alert_store_offline_secs: u64,
    /// The relay backlog count at or above which a store's queue alerts (ADR-0073).
    #[serde(default = "default_alert_relay_backlog_max")]
    pub alert_relay_backlog_max: u64,
    /// How long the oldest pending relayed order may sit before the queue alerts, in seconds (ADR-0073).
    #[serde(default = "default_alert_relay_oldest_secs")]
    pub alert_relay_oldest_secs: u64,
    /// Extra seconds past a loop's interval before its silence alerts as stale (ADR-0073).
    #[serde(default = "default_alert_projector_stale_slack_secs")]
    pub alert_projector_stale_slack_secs: u64,
    /// Whether copies of this database that stop, or were never set up, raise an alert (ADR-0388). Turned off
    /// where the database is a provider's, who then keeps its copies.
    #[serde(default = "default_alert_backup_behind")]
    pub alert_backup_behind: bool,
    /// How long a print agent's oldest unacknowledged job may wait before it alerts, in seconds
    /// ([ADR-0112](../../../docs/adr/0112-print-agents.md)).
    #[serde(default = "default_alert_print_agent_stalled_secs")]
    pub alert_print_agent_stalled_secs: u64,
    /// A store's free disk alerts below this percent of its database volume (ADR-0284).
    #[serde(default = "default_alert_store_disk_free_percent")]
    pub alert_store_disk_free_percent: u32,
    /// A store's free disk alerts below this many MiB, whatever the volume's size (ADR-0284).
    #[serde(default = "default_alert_store_disk_free_mib")]
    pub alert_store_disk_free_mib: u64,
    /// Percent-of-capacity at or above which the store→cloud stream alerts (ADR-0073). The evaluator
    /// applies it the day a cloud-side JetStream capacity probe is wired (a flagged follow-up).
    #[serde(default = "default_alert_jetstream_capacity_percent")]
    pub alert_jetstream_capacity_percent: u32,
    /// How many proxies in front of this process are trusted to have appended to `X-Forwarded-For`
    /// ([ADR-0090](../../../docs/adr/0090-tls-postures.md)).
    ///
    /// It is the **client address the `/admin/login` rate limit keys on**, counted back from the
    /// right of the chain, so getting it wrong is a security matter in both directions: too few hops
    /// and a client can choose its own bucket, too many and every caller behind the same proxy
    /// shares one. One is right behind the bundled Caddy alone; a deployment whose own load balancer
    /// terminates TLS in front of it (`TLS_MODE=external`) has two, and `bootstrap.sh` derives the
    /// value from the posture rather than leaving it to be remembered.
    ///
    /// Zero is refused at load ([`CloudConfig::validate`]): it would resolve to no address at all,
    /// collapsing every request onto one shared bucket while reading like "trust nothing".
    #[serde(default = "default_trusted_proxy_hops")]
    pub trusted_proxy_hops: usize,
    /// Where OTA release artifacts are stored, over the `BlobStore` port
    /// ([ADR-0088](../../../docs/adr/0088-ota-artifact-hosting.md)).
    ///
    /// **No default, and absent is a valid deployment**: a cloud that never ships an edge release
    /// needs no object store, and the artifact route is simply off — a store asking for bytes gets a
    /// refusal that says the cloud hosts no artifacts, rather than a confusing empty success. That
    /// matches how `table_token_secret` gates QR ordering and `retention_days` gates the masking
    /// cron: a capability nobody configured is a capability that does not run.
    ///
    /// `bootstrap.sh` fills this in. Garage mints its own S3 credentials — they cannot be generated
    /// ahead of time the way the database password can — so the script creates the bucket, mints a
    /// key, grants it, and writes the result here. It is not a step anyone performs by hand.
    #[serde(default)]
    pub artifacts: Option<ArtifactsConfig>,
    /// Where the console fetches a signed release pair from
    /// ([ADR-0088](../../../docs/adr/0088-ota-artifact-hosting.md) Amendment 4).
    ///
    /// **Absent is a valid deployment**: the `/admin` fetch route then refuses, naming this block,
    /// the upload route is unaffected, and cutting a release means moving the pair by hand exactly
    /// as `docs/release-runbook.md` describes. Set, the console's button works — the box then needs
    /// outbound HTTPS to the forge, and a private repository needs a token. `deploy/bootstrap.sh`
    /// writes it once when the cloud is deployed from a public repository, and never touches a
    /// block it finds.
    #[serde(default)]
    pub release_source: Option<ReleaseSourceConfig>,
    /// Which cell this cloud is ([ADR-0179](../../../docs/adr/0179-cells-the-directory-and-the-front-door.md)
    /// C1): its cell id, an optional country alias, its home country, its base URL and the country
    /// its servers run in.
    ///
    /// **Absent is level 0**, the single cell under [`crate::cell::DEFAULT_CELL_ID`]; present, it is
    /// checked at boot by [`Self::cell`].
    #[serde(default)]
    pub cell: Option<crate::cell::CellSection>,
    /// The other cells this one reads daily rollups from, for an HQ that spans cells (ADR-0179
    /// C10). Absent is no federation. Each source names a cell the signed directory lists, an API
    /// key that cell issued with the `read_rollups` scope, and the stores to read.
    #[serde(default)]
    pub federation: Option<crate::cell::federation::FederationSection>,
}

/// The forge the cloud fetches signed edge releases from
/// ([ADR-0088](../../../docs/adr/0088-ota-artifact-hosting.md) Amendment 4).
///
/// The cloud reads a release's assets and stores the pairs it finds. It signs nothing and verifies
/// nothing as an authority — the edge checks the minisign signature against the anchor baked into
/// its own binary before it stages anything, so a compromised forge can make an update *fail* and
/// can never make a box install code.
#[derive(Debug, Clone, Deserialize)]
pub struct ReleaseSourceConfig {
    /// The repository releases are published to, as `owner/name`.
    pub repository: String,
    /// A read token for a **private** repository. Absent for a public one, which needs no
    /// credential; it is sent to the forge's own API host and to nothing the forge redirects to.
    #[serde(default)]
    pub token: Option<ReleaseToken>,
    /// The forge's REST base, for a self-hosted instance. Defaults to GitHub's.
    #[serde(default = "default_release_api_base")]
    pub api_base: String,
}

/// GitHub's REST base — what a fork hosting its releases anywhere else overrides.
fn default_release_api_base() -> String {
    "https://api.github.com".to_owned()
}

/// The object store OTA release artifacts live in
/// ([ADR-0088](../../../docs/adr/0088-ota-artifact-hosting.md)).
///
/// Four values, all of which Garage produces on the box: the cloud reaches its own object store over
/// the box's private network, so the endpoint is plain `http://` — TLS terminates at the proxy, and
/// this connection never leaves the machine.
#[derive(Debug, Clone, Deserialize)]
pub struct ArtifactsConfig {
    /// The S3 endpoint, as `http://host:port`.
    pub endpoint: String,
    /// The bucket artifacts are written to and read from.
    pub bucket: String,
    /// The S3 region name. Garage's own default is `garage`; it is a signing input, not a location.
    #[serde(default = "default_artifacts_region")]
    pub region: String,
    /// The access key id `garage key create` minted.
    pub access_key_id: String,
    /// The secret half of that key.
    pub secret_access_key: String,
}

/// Garage's own default region name. It participates in the `SigV4` signature and has to match what
/// the server was configured with; it does not name a geography.
fn default_artifacts_region() -> String {
    "garage".to_owned()
}

/// The optional monitoring profile: where the sparse metrics heartbeat imports, and how often.
#[derive(Debug, Clone, Deserialize)]
pub struct MetricsConfig {
    /// The `VictoriaMetrics` JSON-import base URL (an `http://host:port`; the cloud reaches its own
    /// backend over the box's private network, so plain `http` — TLS terminates at the proxy, P8).
    pub url: String,
    /// How often the heartbeat samples, in seconds.
    #[serde(default = "default_metrics_interval_secs")]
    pub sample_interval_secs: u64,
}

/// Where the ingest cursor reads, and how it batches.
///
/// Mirrors `link-nats`'s `ConsumerConfig`, kept as plain data here so config parsing needs no NATS
/// types; `main.rs` maps it across.
#[derive(Debug, Clone, Deserialize)]
pub struct NatsIngestConfig {
    /// The NATS server URL (e.g. `127.0.0.1:4222`).
    pub url: String,
    /// The JetStream stream to consume — the stream the fleet's stores publish to.
    pub stream: String,
    /// The durable consumer name. Stable across restarts, which is what makes the cursor durable.
    pub durable: String,
    /// Restrict the cursor to this subject, or empty for every subject the stream captures.
    #[serde(default)]
    pub filter_subject: String,
    /// The subject every store publishes to, which the stream captures. Read only when the stream
    /// does not exist yet, so a cloud started before any store creates it rather than refusing to
    /// start. The fleet's one subject by default; a fork that renames it renames it here and in
    /// every store's `config.toml` together (ADR-0087 Amendment 1).
    #[serde(default = "default_fleet_subject")]
    pub subject: String,
    /// The most messages one pull gathers before returning.
    #[serde(default = "default_batch")]
    pub batch: usize,
    /// How long one pull waits for a full batch before returning what it has, in seconds.
    #[serde(default = "default_expires_secs")]
    pub expires_secs: u64,
    /// The fleet stream's message ceiling, or `-1` for unlimited
    /// ([ADR-0087](../../../docs/adr/0087-edge-relay-and-event-publish.md) Amendment 2).
    ///
    /// **The ceiling belongs here rather than on the till** because it is a property of the estate —
    /// how many stores, and how long an outage they must ride out — and only this box knows that.
    /// The edge's constants create the stream on a fresh deployment and cannot move it afterwards:
    /// its `ensure_stream` is a create-or-get, which by design does not reconcile a stream that
    /// already exists. The cloud reconciles it on every alert tick.
    #[serde(default = "default_nats_max_messages")]
    pub max_messages: i64,
    /// The fleet stream's byte ceiling, or `-1` for unlimited. Same ownership as
    /// [`max_messages`](Self::max_messages).
    #[serde(default = "default_nats_max_bytes")]
    pub max_bytes: i64,
}

impl CloudConfig {
    /// Parses configuration from TOML text.
    ///
    /// # Errors
    ///
    /// [`toml::de::Error`] if the text is not a valid configuration document.
    pub fn from_toml(text: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(text)
    }

    /// `integration_secret` is optional, and malformed is refused: absent is a posture (a secret is
    /// refused on the route that would store it, and says so), while a typo would make every sealed
    /// credential unopenable and would not be noticed until a vendor call failed.
    fn validate_integration_secret(&self) -> Result<(), String> {
        match &self.integration_secret {
            Some(secret) if !secret.is_well_formed() => Err(format!(
                "integration_secret must be exactly {} hexadecimal characters — it is a 32-byte \
                 key, not a passphrase. Generate one with `openssl rand -hex 32`. Remove the key \
                 entirely to run without sealed vendor credentials (ADR-0153)",
                crate::connections::KEY_TEXT_LEN
            )),
            _ => Ok(()),
        }
    }

    /// Checks the values that are only *meaningful* in a range serde cannot express.
    ///
    /// Kept separate from [`Self::from_toml`] because a range violation is not a parse error and
    /// pretending it is would mean fabricating a [`toml::de::Error`]. The binary calls this straight
    /// after parsing, so an out-of-range value stops the boot rather than becoming a live default.
    ///
    /// # Errors
    ///
    /// A human-readable message naming the field, when a value cannot be honoured.
    pub fn validate(&self) -> Result<(), String> {
        self.validate_proxy_hops()?;
        self.validate_internal_secret()?;
        self.validate_archive_key()?;
        self.validate_integration_secret()?;
        self.validate_archive_retention()?;
        if !(7..=3650).contains(&self.operational_retention_days) {
            return Err(format!(
                "operational_retention_days must be from 7 to 3650, not {}",
                self.operational_retention_days
            ));
        }
        self.job_lease.validate()?;
        self.database.validate()?;
        self.guest_qr.validate()?;
        self.projector.validate()?;
        self.einvoice.validate()?;
        self.event_archive.validate()?;
        self.validate_alert_webhook()?;
        self.webhook_allowed_hosts()?;
        if let Some(email) = &self.alert_email {
            email.validate()?;
        }
        self.guest_host()?;
        self.validate_release_source()?;
        self.cell()?;
        crate::cell::directory_source(self.cell.as_ref())?;
        if let Some(federation) = &self.federation {
            federation.validate()?;
        }
        Ok(())
    }

    /// The webhook host allow-list, checked (ADR-0287 decision 5).
    ///
    /// # Errors
    ///
    /// A message naming an entry that is not a host name, IP literal or `*.` pattern.
    pub fn webhook_allowed_hosts(&self) -> Result<crate::webhook::AllowedHosts, String> {
        crate::webhook::AllowedHosts::new(&self.webhook_allowed_hosts)
    }

    /// Which cell this cloud is: the `[cell]` section checked, or the level-0 cell when there is
    /// none (ADR-0179 C1).
    ///
    /// # Errors
    ///
    /// A message naming the `[cell]` key that cannot be honoured.
    pub fn cell(&self) -> Result<crate::cell::Cell, String> {
        crate::cell::resolve(self.cell.as_ref())
    }

    /// The guest page's own host, read and checked, or `None` when `guest_host` is not set
    /// (ADR-0283 decision 1).
    ///
    /// # Errors
    ///
    /// A message naming what is wrong with `guest_host`.
    pub fn guest_host(&self) -> Result<Option<crate::guest_host::GuestHost>, String> {
        self.guest_host
            .as_deref()
            .map(crate::guest_host::GuestHost::parse)
            .transpose()
    }

    /// The guest page's origin the console prints table codes with, when `guest_host` is set
    /// (ADR-0283 decision 1). [`Self::validate`] has already refused a malformed one.
    #[must_use]
    pub fn guest_origin(&self) -> Option<String> {
        self.guest_host()
            .ok()
            .flatten()
            .map(|guest| guest.origin().to_owned())
    }

    /// `trusted_proxy_hops` is at least one.
    fn validate_proxy_hops(&self) -> Result<(), String> {
        if self.trusted_proxy_hops == 0 {
            // Zero would index past the end of every forwarded chain, so `client_ip` returns `None`
            // and the whole fleet shares one `ip:unknown` rate-limit bucket — a denial of service
            // that reads, in the config file, like the cautious choice.
            return Err(
                "trusted_proxy_hops must be at least 1: it counts back from the right of                  X-Forwarded-For, so 0 resolves to no address at all and collapses every caller                  onto one rate-limit bucket (ADR-0090)"
                    .to_owned(),
            );
        }
        Ok(())
    }

    /// `internal_shared_secret` is set and long enough (ADR-0097).
    fn validate_internal_secret(&self) -> Result<(), String> {
        match &self.internal_shared_secret {
            None => {
                return Err(format!(
                    "internal_shared_secret is required: the /internal routes refuse every request \
                     without it, and this file is not checked for unknown keys, so a misspelled key \
                     name would look set and be absent. Generate one with `openssl rand -hex 32` \
                     (at least {MIN_INTERNAL_SECRET_LEN} characters) — ADR-0097"
                ));
            }
            Some(secret) if secret.expose().len() < MIN_INTERNAL_SECRET_LEN => {
                // The length, not the value: a refusal that quoted the secret would put it in a log.
                return Err(format!(
                    "internal_shared_secret must be at least {MIN_INTERNAL_SECRET_LEN} characters \
                     (got {}) — ADR-0097",
                    secret.expose().len()
                ));
            }
            Some(_) => {}
        }
        Ok(())
    }

    /// `archive_key_secret`, when set, is a 32-byte key in hex (ADR-0124).
    fn validate_archive_key(&self) -> Result<(), String> {
        // Absent is a posture (store archives off, said at boot); malformed is a typo that would
        // make every archive key unwrappable and would not be noticed until a restore.
        if let Some(secret) = &self.archive_key_secret
            && !secret.is_well_formed()
        {
            return Err(format!(
                "archive_key_secret must be exactly {} hexadecimal characters — it is a 32-byte                  key, not a passphrase. Generate one with `openssl rand -hex 32`. Remove the key                  entirely to run without store archives (ADR-0124)",
                crate::archive::KEY_TEXT_LEN
            ));
        }
        Ok(())
    }

    /// The archive window is at least a day and below the subject window (ADR-0124).
    fn validate_archive_retention(&self) -> Result<(), String> {
        // Zero would delete an archive on the sweep that follows the upload, which is a backup that
        // never existed — and would look, in the file, like the tidy choice.
        if self.archive_retention_days == 0 {
            return Err(
                "archive_retention_days must be at least 1: a zero window removes an archive on \
                 the first sweep after it arrives, so the store has no backup at all. Set it from \
                 how far back a restore must be able to reach (ADR-0124)"
                    .to_owned(),
            );
        }
        // The rule ADR-0124's retention decision rests on. Refused rather than warned: a fleet that
        // kept archives past the subject window would have a masking cron that looks done and is
        // not, and nobody would find out — there is no symptom until somebody opens an archive.
        if let Some(subject_days) = self.retention_days
            && self.archive_retention_days >= subject_days
        {
            return Err(format!(
                "archive_retention_days ({}) must be below retention_days ({subject_days}): a \
                 store archive is its whole database, buyer details included, taken before the \
                 masking cron redacted them — an archive window at or past the subject window \
                 keeps that personal data alive in a copy after it was erased from the original \
                 (ADR-0124, ADR-0035)",
                self.archive_retention_days
            ));
        }
        Ok(())
    }

    /// The alert webhook's URL and secret come as a pair, the secret long enough (ADR-0073).
    fn validate_alert_webhook(&self) -> Result<(), String> {
        // An alert webhook without a secret would deliver unsigned batches, which a receiver cannot
        // tell from a forgery. The URL itself is vetted at boot, not here — that needs DNS.
        match (&self.alert_webhook_url, &self.alert_webhook_secret) {
            (Some(_), None) => {
                return Err(format!(
                    "alert_webhook_secret is required when alert_webhook_url is set: an unsigned \
                     alert batch is indistinguishable from a forged one. Generate one with \
                     `openssl rand -hex 32` (at least {MIN_INTERNAL_SECRET_LEN} characters) and give \
                     the same value to the receiver — ADR-0073"
                ));
            }
            (Some(_), Some(secret)) if secret.expose_secret().len() < MIN_INTERNAL_SECRET_LEN => {
                // The length, not the value.
                return Err(format!(
                    "alert_webhook_secret must be at least {MIN_INTERNAL_SECRET_LEN} characters \
                     (got {}) — ADR-0073",
                    secret.expose_secret().len()
                ));
            }
            (None, Some(_)) => {
                // Not fatal, but it means somebody set half the pair and believes alerts are being
                // delivered. Naming it is the whole point of `deny_unknown_fields` being absent here.
                return Err(
                    "alert_webhook_secret is set but alert_webhook_url is not: nothing is delivered. \
                     Set the URL, or remove the secret — ADR-0073"
                        .to_owned(),
                );
            }
            // Both set is armed; neither is console-only. Both are fine, and neither needs a word.
            (None, None) | (Some(_), Some(_)) => {}
        }
        Ok(())
    }

    /// A release source names `owner/name` and reaches its forge over https (ADR-0088).
    fn validate_release_source(&self) -> Result<(), String> {
        // Checked at load rather than at the first fetch: a `owner/name` typo would otherwise surface
        // as a `404` from the forge, which reads exactly like "that release does not exist" and sends
        // an operator looking at the wrong thing.
        if let Some(source) = &self.release_source {
            let segments: Vec<&str> = source.repository.split('/').collect();
            if segments.len() != 2 || segments.iter().any(|segment| segment.is_empty()) {
                return Err(format!(
                    "release_source.repository must be `owner/name` (got `{}`) — ADR-0088",
                    source.repository
                ));
            }
            if !source.api_base.starts_with("https://") {
                return Err(format!(
                    "release_source.api_base must be an https:// URL (got `{}`): the fetch carries a \
                     token and reads bytes a fleet will install, and plain http gives an observer \
                     both — ADR-0088",
                    source.api_base
                ));
            }
        }
        Ok(())
    }
}

/// The shortest `internal_shared_secret` that boots: 32 hex characters, what `openssl rand -hex 16`
/// gives. `bootstrap.sh` mints twice that; this is the floor below which a hand-set value is refused
/// rather than the length anyone should choose.
pub const MIN_INTERNAL_SECRET_LEN: usize = 32;

/// A read token for the release source, redacted from [`fmt::Debug`]
/// ([ADR-0088](../../../docs/adr/0088-ota-artifact-hosting.md) Amendment 4).
///
/// Same shape as [`InternalSecret`] and for the same reason: [`CloudConfig`] derives `Debug`, and a
/// forge token that reached a log would be a credential leaked to wherever that log goes.
#[derive(Clone, Deserialize)]
#[serde(transparent)]
pub struct ReleaseToken(String);

impl ReleaseToken {
    /// Wraps a token string.
    #[must_use]
    pub fn new(token: impl Into<String>) -> Self {
        Self(token.into())
    }

    /// The raw token, for the one `Authorization` header that needs it. Named to be conspicuous in
    /// a diff.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Debug for ReleaseToken {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("ReleaseToken(redacted)")
    }
}

/// The `/internal` shared secret, redacted from [`fmt::Debug`]
/// ([ADR-0097](../../../docs/adr/0097-internal-route-authentication.md)).
///
/// [`CloudConfig`] derives `Debug` and already carries three plaintext secrets; this one does not
/// join them. Shaped after `webhook::sign::SigningSecret` — private field, hand-written `Debug`, and
/// an accessor named to be conspicuous at every call site that reads the raw value.
#[derive(Clone, Deserialize)]
#[serde(transparent)]
pub struct InternalSecret(String);

impl InternalSecret {
    /// Wraps a secret string.
    #[must_use]
    pub fn new(secret: impl Into<String>) -> Self {
        Self(secret.into())
    }

    /// The raw secret, for the one comparison that needs it. Named to be conspicuous in a diff.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Debug for InternalSecret {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("InternalSecret(redacted)")
    }
}

#[cfg(test)]
mod tests;
