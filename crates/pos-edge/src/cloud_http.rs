// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The edge's outbound cloud HTTP client and the config-pull, heartbeat, and order-relay transports
//! ([ADR-0085](../../../docs/adr/0085-edge-cloud-sync-transport.md),
//! [ADR-0087](../../../docs/adr/0087-edge-relay-and-event-publish.md)).
//!
//! The config-pull ([`config_client`](crate::config_client)), heartbeat
//! ([`heartbeat_client`](crate::heartbeat_client)), and order-relay
//! ([`relay_client`](crate::relay_client)) loops each hide their HTTP behind a seam so the loop logic
//! is tested with no socket. This module is the field implementation of those seams: one
//! small client ([`CloudHttpClient`]) over `cloud-sync-http`'s connection, reused by
//! [`ConfigHttpTransport`], [`HeartbeatHttpTransport`], and the order relay's
//! [`RelayHttpTransport`] ([ADR-0087](../../../docs/adr/0087-edge-relay-and-event-publish.md)).
//!
//! It dials exactly one trusted host — the store's own cloud, its base URL set at provisioning — so,
//! like `cloud-sync-http`, it resolves and connects the ordinary way; there is no SSRF surface to
//! defend. Every request carries the store's scoped `read_config` API key as a bearer (ADR-0037/0039),
//! the credential the `/sync` routes verify today; the key is supplied out-of-band (never in
//! `config.toml`, never committed — ADR-0085) and the caller passes it here.
//!
//! The socket lives in [`CloudConnection`], one for every loop of the store
//! ([ADR-0386](../../../docs/adr/0386-a-store-keeps-one-connection-to-the-cloud.md)); the interpretation
//! of a config-sync response is a pure function here, checked in the fast gate without a peer.

use core::fmt;
use core::time::Duration;
use std::sync::Arc;

/// Why a request to the cloud got no answer: it could not be reached, or did not answer in time. Carries a
/// reason for the store's log; the loops hold their last-known state either way.
pub use cloud_sync_http::TransportError as CloudHttpError;
use cloud_sync_http::{Again, CloudConnection, CloudRequest, HttpResponse, TransportError};
use hyper::Method;
use tokio_rustls::rustls::pki_types::CertificateDer;

use pos_proto::ids::StoreId;

use crate::config_client::{ConfigTransport, ConfigTransportError, SyncedConfig};
use crate::heartbeat_client::{HeartbeatError, HeartbeatReport, HeartbeatTransport};

/// How long any one request may take, end to end (resolve → connect → handshake → send → read). A
/// black-hole cloud must never wedge a loop; a timeout is an ordinary transport failure the loop
/// backs off from, and the store keeps trading locally meanwhile (ADR-0001).
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// How long a relay pull may take. The cloud **parks** a pull with nothing to give for up to 20
/// seconds ([ADR-0061](../../../docs/adr/0061-order-relay.md)) before answering with an empty batch,
/// so the ordinary [`REQUEST_TIMEOUT`] would cut every poll short and a quiet store would never see a
/// parked order (ADR-0087). This allows the full park plus margin.
const RELAY_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// The most a compressed answer may unpack to, for a route that states nothing else: the orders a pull
/// hands over, the store's translations and every short answer are far below it.
const ANSWER_LIMIT: usize = 8 * 1024 * 1024;

/// The same for the configuration, whose document of 300 dishes in four channels is under 1 MB.
const CONFIG_ANSWER_LIMIT: usize = 32 * 1024 * 1024;

/// A client of the store's own cloud, with the credential it presents.
///
/// Cheap to clone, and every clone shares one [`CloudConnection`]
/// ([ADR-0386](../../../docs/adr/0386-a-store-keeps-one-connection-to-the-cloud.md)): the edge opens one
/// and hands it to each loop, whatever credential the loop carries.
#[derive(Clone)]
pub struct CloudHttpClient {
    connection: CloudConnection,
    bearer: Arc<str>,
    timeout: Duration,
    /// The most an answer that came compressed may unpack to.
    answer_limit: usize,
}

impl fmt::Debug for CloudHttpClient {
    /// Redacts the bearer. The derived implementation printed the store's `read_config` API key in
    /// full, so any line that formatted a struct holding one of these carried a live credential —
    /// which ADR-0117 makes durable on a Windows store.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CloudHttpClient")
            .field("connection", &self.connection)
            .field("bearer", &"<redacted>")
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

impl CloudHttpClient {
    /// A client that presents `bearer` (the scoped `read_config` API key, or the box's device credential)
    /// on every request, over `connection`.
    #[must_use]
    pub fn over(connection: &CloudConnection, bearer: impl Into<String>) -> Self {
        Self {
            connection: connection.clone(),
            bearer: Arc::from(bearer.into()),
            timeout: REQUEST_TIMEOUT,
            answer_limit: ANSWER_LIMIT,
        }
    }

    /// [`Self::over`] a connection of its own to `base_url`, trusting the bundled Mozilla roots.
    ///
    /// # Errors
    ///
    /// [`TransportError`] if `base_url` is not an `https` URL with a host.
    pub fn new(base_url: &url::Url, bearer: impl Into<String>) -> Result<Self, TransportError> {
        Self::trusting(base_url, bearer, &[])
    }

    /// [`Self::new`], also trusting `extra_roots`: the roots of a private CA the store's cloud
    /// presents a certificate from (`cloud_ca_file` in `config.toml`).
    ///
    /// # Errors
    ///
    /// As [`Self::new`].
    pub fn trusting(
        base_url: &url::Url,
        bearer: impl Into<String>,
        extra_roots: &[CertificateDer<'static>],
    ) -> Result<Self, TransportError> {
        CloudConnection::trusting(base_url, extra_roots)
            .map(|connection| Self::over(&connection, bearer))
    }

    /// Overrides the default request timeout, builder-style.
    #[must_use]
    pub const fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// The same client reading compressed answers of up to `bytes` unpacked: each route that needs more
    /// than [`ANSWER_LIMIT`] says so (ADR-0386 decision 6).
    const fn with_answer_limit(mut self, bytes: usize) -> Self {
        self.answer_limit = bytes;
        self
    }

    /// One request, within the client's timeout. A black-hole cloud never wedges the caller.
    async fn send(
        &self,
        method: Method,
        path: &str,
        (content_type, body): (&str, Vec<u8>),
        again: Again,
    ) -> Result<HttpResponse, TransportError> {
        let request = CloudRequest {
            method,
            path,
            bearer: Some(&self.bearer),
            content_type,
            body,
            again,
            answer_limit: self.answer_limit,
        };
        self.connection.send(&request, self.timeout).await
    }

    /// Reads `path`. A read is asked again when its connection breaks.
    async fn get(&self, path: &str) -> Result<HttpResponse, TransportError> {
        let nothing = (JSON, Vec::new());
        self.send(Method::GET, path, nothing, Again::AfterABreak)
            .await
    }

    /// Sends `body` to `path` as JSON.
    async fn post(
        &self,
        path: &str,
        body: Vec<u8>,
        again: Again,
    ) -> Result<HttpResponse, TransportError> {
        self.send(Method::POST, path, (JSON, body), again).await
    }
}

/// What every body but an archive is.
const JSON: &str = "application/json";

/// `path`, asking for what the store does not hold yet.
fn since(path: &str, held_version: Option<&str>) -> String {
    match held_version {
        Some(held) => format!("{path}?held_version={held}"),
        None => path.to_owned(),
    }
}

// -------------------------------------------------------------------------------------------------
// Config-pull transport
// -------------------------------------------------------------------------------------------------

/// The store-facing config-sync response, mirroring `pos_cloud`'s `ConfigSyncResponse` (the edge must
/// not depend on the cloud crate). Only the two shapes the transport acts on are modelled.
#[derive(serde::Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum ConfigSyncWire {
    /// The store already holds the current version; apply nothing.
    UpToDate,
    /// The store should apply this update.
    Update {
        /// A full snapshot or a one-version delta.
        update: ConfigUpdateWire,
    },
}

/// The update inside an [`ConfigSyncWire::Update`], mirroring `pos_ports::config_store::ConfigUpdate`
/// (tag `update_kind`). The cloud sends snapshots alone (ADR-0387). A `Delta` is a patch no store
/// applies, so its fields are ignored and the transport pulls the whole document instead.
#[derive(serde::Deserialize)]
#[serde(tag = "update_kind", rename_all = "snake_case")]
enum ConfigUpdateWire {
    /// A complete document at a version — always applicable.
    Snapshot {
        /// The version this document is.
        config_version_id: String,
        /// The full effective config tree (merged Tenant→Brand→Store→Device).
        document: serde_json::Value,
    },
    /// A forward patch from one version to the next — not applied here.
    Delta {},
}

/// What one config pull told the transport to do.
enum ConfigPull {
    /// The store is current; nothing to apply.
    UpToDate,
    /// A full document to apply, at its version.
    Full(SyncedConfig),
    /// The cloud sent a delta; the edge needs a full snapshot instead (re-pull holding nothing).
    NeedFullSnapshot,
}

/// Maps a parsed config-sync response to the action to take. Pure, so the delta/snapshot/up-to-date
/// branching is a socket-free test.
fn interpret(wire: ConfigSyncWire) -> ConfigPull {
    match wire {
        ConfigSyncWire::UpToDate => ConfigPull::UpToDate,
        ConfigSyncWire::Update {
            update:
                ConfigUpdateWire::Snapshot {
                    config_version_id,
                    document,
                },
        } => ConfigPull::Full(SyncedConfig {
            config_version_id,
            document,
        }),
        ConfigSyncWire::Update {
            update: ConfigUpdateWire::Delta {},
        } => ConfigPull::NeedFullSnapshot,
    }
}

/// The field [`ConfigTransport`]: pulls the store's effective config from the cloud over HTTPS
/// ([ADR-0039](../../../docs/adr/0039-config-delivery.md), [ADR-0085](../../../docs/adr/0085-edge-cloud-sync-transport.md)).
///
/// The cloud may answer a pull with a full snapshot or a one-version delta. The edge does not yet
/// persist the last document, so it cannot apply a delta; on one, this re-pulls as a store holding
/// nothing, which the cloud must answer with a full snapshot — correct, at the cost of one extra
/// round-trip on an incremental publish. (Applying deltas in place is the flagged store-sqlite
/// follow-up, ADR-0085.)
#[derive(Debug, Clone)]
pub struct ConfigHttpTransport {
    client: CloudHttpClient,
    store_id: StoreId,
}

impl ConfigHttpTransport {
    /// Builds a config transport over `client` for `store_id`.
    #[must_use]
    pub fn new(client: CloudHttpClient, store_id: StoreId) -> Self {
        Self {
            client: client.with_answer_limit(CONFIG_ANSWER_LIMIT),
            store_id,
        }
    }

    /// One `GET /sync/stores/{store_id}/config`, reporting the held version if any.
    async fn pull(&self, held_version: Option<&str>) -> Result<ConfigPull, ConfigTransportError> {
        let path = format!("/sync/stores/{}/config", self.store_id);
        let HttpResponse { status, body, .. } = self
            .client
            .get(&since(&path, held_version))
            .await
            .map_err(|error| ConfigTransportError::new(error.to_string()))?;
        match status {
            200 => {
                let wire = serde_json::from_slice::<ConfigSyncWire>(&body).map_err(|error| {
                    ConfigTransportError::new(format!("the config response did not parse: {error}"))
                })?;
                Ok(interpret(wire))
            }
            // 404 is a store with nothing published yet — no config to apply, not a fault. Treat it as
            // "up to date with nothing" so the loop backs off calmly rather than erroring every pull.
            404 => Ok(ConfigPull::UpToDate),
            other => Err(ConfigTransportError::new(format!(
                "the cloud refused the config pull with status {other}"
            ))),
        }
    }
}

impl ConfigTransport for ConfigHttpTransport {
    async fn fetch(
        &self,
        held_version: Option<&str>,
    ) -> Result<Option<SyncedConfig>, ConfigTransportError> {
        match self.pull(held_version).await? {
            ConfigPull::UpToDate => Ok(None),
            ConfigPull::Full(synced) => Ok(Some(synced)),
            ConfigPull::NeedFullSnapshot => match self.pull(None).await? {
                ConfigPull::Full(synced) => Ok(Some(synced)),
                // Holding nothing, the cloud answers a published store with a snapshot; up-to-date or a
                // second delta would mean the config vanished under us — treat as nothing to apply.
                ConfigPull::UpToDate | ConfigPull::NeedFullSnapshot => Ok(None),
            },
        }
    }
}

// -------------------------------------------------------------------------------------------------
// Translation grid transport
// -------------------------------------------------------------------------------------------------

/// The field transport of the tenant's translation grid: one `GET /sync/stores/{store_id}/translations`
/// ([ADR-0043](../../../docs/adr/0043-translation-grid.md)), the grid whole.
#[derive(Debug, Clone)]
pub struct GridHttpTransport {
    client: CloudHttpClient,
    store_id: StoreId,
}

/// The grid as the cloud sends it.
#[derive(serde::Deserialize)]
struct GridWire {
    #[serde(default)]
    grid: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
}

impl GridHttpTransport {
    /// Builds a grid transport over `client` for `store_id`.
    #[must_use]
    pub fn new(client: CloudHttpClient, store_id: StoreId) -> Self {
        Self { client, store_id }
    }

    /// Pulls the grid whole.
    ///
    /// # Errors
    ///
    /// The reason, when the request fails, the cloud answers anything but `200`, or the answer does
    /// not parse.
    pub async fn pull(
        &self,
    ) -> Result<
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
        String,
    > {
        let path = format!("/sync/stores/{}/translations", self.store_id);
        let HttpResponse { status, body, .. } = self
            .client
            .get(&path)
            .await
            .map_err(|error| error.to_string())?;
        if status != 200 {
            return Err(format!(
                "the cloud refused the grid pull with status {status}"
            ));
        }
        serde_json::from_slice::<GridWire>(&body)
            .map(|wire| wire.grid)
            .map_err(|error| format!("the grid did not parse: {error}"))
    }
}

// -------------------------------------------------------------------------------------------------
// Heartbeat transport
// -------------------------------------------------------------------------------------------------

/// The field [`HeartbeatTransport`]: POSTs the store's liveness ping over HTTPS
/// ([ADR-0068](../../../docs/adr/0068-fleet-liveness.md), ADR-0085). The cloud advances `last_seen_at`
/// and answers `204`; anything else is a transport failure the loop retries next tick.
///
/// A report with nothing in it is sent as no body at all — the shape the route has always accepted —
/// so a store whose log could not be read keeps pinging exactly as it did before there was a body to
/// send.
#[derive(Debug, Clone)]
pub struct HeartbeatHttpTransport {
    client: CloudHttpClient,
    store_id: StoreId,
}

impl HeartbeatHttpTransport {
    /// Builds a heartbeat transport over `client` for `store_id`.
    #[must_use]
    pub fn new(client: CloudHttpClient, store_id: StoreId) -> Self {
        Self { client, store_id }
    }
}

impl HeartbeatTransport for HeartbeatHttpTransport {
    async fn beat(&self, report: HeartbeatReport) -> Result<(), HeartbeatError> {
        let path = format!("/sync/stores/{}/heartbeat", self.store_id);
        // Only the fields the store actually has an answer for. An empty body is the older edge,
        // and the cloud's route reads it as "nothing to report" rather than as zeros — so omitting a
        // key the box could not answer leaves whatever the cloud last recorded alone (ADR-0068,
        // ADR-0108), which is the difference between "did not say" and "nothing pending".
        let mut fields = serde_json::Map::new();
        if let Some(depth) = report.outbox_depth {
            fields.insert("outbox_depth".to_owned(), depth.into());
        }
        if let Some(generation) = report.lease_generation {
            fields.insert("lease_generation".to_owned(), generation.into());
        }
        crate::heartbeat_client::insert_delivery_fields(&mut fields, &report);
        // The same rule one level down (ADR-0112): the key is absent when the box did not look, and
        // present-and-empty when it looked and the store has no bound agent — which a manager
        // releasing the last terminal produces, and which the cloud has to record rather than ignore.
        if let Some(agents) = report.print_agents {
            let agents: Vec<serde_json::Value> = agents
                .into_iter()
                .map(|agent| {
                    let mut standing = serde_json::Map::new();
                    standing.insert(
                        "agent_device_id".to_owned(),
                        agent.agent_device_id.to_string().into(),
                    );
                    standing.insert(
                        "paired_device_id".to_owned(),
                        agent.paired_device_id.to_string().into(),
                    );
                    // Absent rather than zero when nothing is waiting, for the reason the field's own
                    // doc gives: an empty queue and a ticket queued this instant are different states.
                    if let Some(secs) = agent.oldest_unacknowledged_secs {
                        standing.insert("oldest_unacknowledged_secs".to_owned(), secs.into());
                    }
                    serde_json::Value::Object(standing)
                })
                .collect();
            fields.insert("print_agents".to_owned(), agents.into());
        }
        if let Some(package) = &report.package {
            fields.insert("package".to_owned(), package.to_json());
        }
        let body = if fields.is_empty() {
            Vec::new()
        } else {
            serde_json::to_vec(&serde_json::Value::Object(fields))
                .map_err(|error| HeartbeatError::new(error.to_string()))?
        };
        // Not sent again: the next one says more.
        let HttpResponse { status, .. } = self
            .client
            .post(&path, body, Again::Never)
            .await
            .map_err(|error| HeartbeatError::new(error.to_string()))?;
        match status {
            204 => Ok(()),
            other => Err(HeartbeatError::new(format!(
                "the cloud refused the heartbeat with status {other}"
            ))),
        }
    }
}

mod gateway;
mod relay;
pub use gateway::GatewayHttpTransport;
pub use relay::RelayHttpTransport;

// -------------------------------------------------------------------------------------------------
// OTA transport
// -------------------------------------------------------------------------------------------------

/// The bearer-carrying [`HttpTransport`](cloud_sync_http::HttpTransport) the OTA loop's `CloudSync`
/// runs on
/// ([ADR-0054](../../../docs/adr/0054-edge-cloud-http-client.md),
/// [ADR-0088](../../../docs/adr/0088-ota-artifact-hosting.md) Amendment 1).
///
/// `cloud-sync-http`'s own [`TlsHttpTransport`](cloud_sync_http::TlsHttpTransport) exists for the
/// activation exchange, which is deliberately unauthenticated — a box has no key yet. The artifact
/// fetch and the update report are on `/sync`, which requires the store's scoped key, and this
/// client already attaches it to every request. So the OTA loop composes `HttpCloudSync` over *this*
/// transport rather than that one; nothing else changes about the adapter.
///
/// It is this client with a longer timeout: the artifact's signature rides
/// `X-Pos-Artifact-Signature` and the body stays the raw binary.
#[derive(Debug, Clone)]
pub struct OtaHttpTransport {
    client: CloudHttpClient,
}

/// How long an artifact fetch may take.
///
/// Five minutes rather than the ordinary fifteen seconds: the response body is a whole edge binary,
/// and a store on a slow shop connection would otherwise time out every attempt and never update —
/// while the ordinary timeout stays short for the request-sized routes, which is what keeps a
/// black-hole cloud from wedging them.
pub const ARTIFACT_REQUEST_TIMEOUT: Duration = Duration::from_secs(300);

impl OtaHttpTransport {
    /// Builds an OTA transport over `client`, lengthening its timeout to allow for a binary-sized
    /// body.
    #[must_use]
    pub fn new(client: CloudHttpClient) -> Self {
        Self {
            client: client.with_timeout(ARTIFACT_REQUEST_TIMEOUT),
        }
    }
}

impl cloud_sync_http::HttpTransport for OtaHttpTransport {
    async fn post_json(
        &self,
        path: &str,
        body: Vec<u8>,
    ) -> Result<cloud_sync_http::HttpResponse, cloud_sync_http::TransportError> {
        self.client.post_json(path, body).await
    }

    async fn post_bytes(
        &self,
        path: &str,
        content_type: &str,
        body: Vec<u8>,
    ) -> Result<cloud_sync_http::HttpResponse, cloud_sync_http::TransportError> {
        self.client.post_bytes(path, content_type, body).await
    }
}

/// The keyed client is itself an [`HttpTransport`](cloud_sync_http::HttpTransport), at its own
/// timeout: what `cloud-sync-http`'s adapters run on when they call `/sync`. The event link rides it
/// as it is ([ADR-0143](../../../docs/adr/0143-the-device-credential-syncs-and-events-travel-over-https.md)),
/// and [`OtaHttpTransport`] is this with a longer timeout.
impl cloud_sync_http::HttpTransport for CloudHttpClient {
    async fn post_json(&self, path: &str, body: Vec<u8>) -> Result<HttpResponse, TransportError> {
        self.post(path, body, Again::Never).await
    }

    async fn post_events(&self, path: &str, body: Vec<u8>) -> Result<HttpResponse, TransportError> {
        self.post(path, body, Again::AfterSilence).await
    }

    async fn post_bytes(
        &self,
        path: &str,
        content_type: &str,
        body: Vec<u8>,
    ) -> Result<HttpResponse, TransportError> {
        self.send(Method::POST, path, (content_type, body), Again::Never)
            .await
    }
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use pos_proto::ids::StoreId;
    use pos_proto::ulid::Ulid;

    use super::relay::{relay_ack_path, relay_pull_path};
    use super::{
        ARTIFACT_REQUEST_TIMEOUT, CloudHttpClient, ConfigPull, ConfigSyncWire, OtaHttpTransport,
        RELAY_REQUEST_TIMEOUT, REQUEST_TIMEOUT, RelayHttpTransport, interpret, since,
    };
    use crate::relay_client::StoreOutcome;

    fn client() -> CloudHttpClient {
        CloudHttpClient::new(
            &url::Url::parse("https://acme.pos.example").expect("a valid base"),
            "pos_key_secret",
        )
        .expect("an https base builds")
    }

    #[test]
    fn a_plain_http_base_is_rejected() {
        let built = CloudHttpClient::new(
            &url::Url::parse("http://cloud.example").expect("parse"),
            "pos_key",
        );
        assert!(built.is_err(), "the cloud base URL must be https");
    }

    #[test]
    fn the_request_target_is_origin_rooted_with_the_query() {
        // Whatever path the base URL carried: `tests/cloud_answers.rs` asks a cloud whose URL has one.
        assert_eq!(
            since("/sync/stores/01STORE/config", Some("01V")),
            "/sync/stores/01STORE/config?held_version=01V",
        );
    }

    #[test]
    fn a_request_target_without_a_query_is_just_the_path() {
        let path = "/sync/stores/01STORE/config";
        assert_eq!(since(path, None), path);
    }

    #[test]
    fn an_up_to_date_response_is_nothing_to_apply() {
        let wire =
            serde_json::from_str::<ConfigSyncWire>(r#"{"status":"up_to_date"}"#).expect("parses");
        assert!(matches!(interpret(wire), ConfigPull::UpToDate));
    }

    #[test]
    fn a_snapshot_response_becomes_a_full_document() {
        let body = r#"{
            "status": "update",
            "update": {
                "update_kind": "snapshot",
                "config_version_id": "01VERSION",
                "store_id": "01STORE",
                "document": { "menu": { "channels": {} } }
            }
        }"#;
        let wire = serde_json::from_str::<ConfigSyncWire>(body).expect("parses");
        match interpret(wire) {
            ConfigPull::Full(synced) => {
                assert_eq!(synced.config_version_id, "01VERSION");
                assert!(
                    synced.document.get("menu").is_some(),
                    "the full document is carried"
                );
            }
            _ => panic!("a snapshot must interpret as a full document"),
        }
    }

    #[test]
    fn a_delta_response_asks_for_a_full_snapshot() {
        // The edge cannot apply a delta yet, so a delta must route to a snapshot re-pull, never be
        // mistaken for a full document.
        let body = r#"{
            "status": "update",
            "update": {
                "update_kind": "delta",
                "from_config_version_id": "01FROM",
                "to_config_version_id": "01TO",
                "store_id": "01STORE",
                "patch": { "menu": {} }
            }
        }"#;
        let wire = serde_json::from_str::<ConfigSyncWire>(body).expect("parses");
        assert!(matches!(interpret(wire), ConfigPull::NeedFullSnapshot));
    }

    #[test]
    fn the_relay_routes_are_the_clouds_sync_paths() {
        let store_id = StoreId::new(Ulid::from_u128(1));
        assert_eq!(
            relay_pull_path(store_id),
            format!("/sync/stores/{store_id}/orders"),
        );
        assert_eq!(
            relay_ack_path(store_id, "queued-7"),
            format!("/sync/stores/{store_id}/orders/queued-7/ack"),
        );
    }

    #[test]
    fn the_relay_transport_outlasts_the_clouds_long_poll() {
        // The regression this guards: the ordinary 15s timeout is shorter than the cloud's 20s park,
        // so a relay built on an unmodified client would time out every poll on a quiet store and
        // never see an order (ADR-0087).
        let transport = RelayHttpTransport::new(
            client(),
            StoreId::new(Ulid::from_u128(1)),
            crate::held_request::HeldRequest::default(),
        );
        assert_eq!(transport.client.timeout, RELAY_REQUEST_TIMEOUT);
        assert!(
            RELAY_REQUEST_TIMEOUT > Duration::from_secs(20),
            "the relay timeout must outlast the cloud's long-poll cap",
        );
        // The other transports are untouched: only the parked route pays for the longer wait.
        assert_eq!(client().timeout, REQUEST_TIMEOUT);
    }

    #[test]
    fn the_ota_transport_allows_for_a_binary_sized_body() {
        // The regression this guards: an edge binary over a shop's uplink does not arrive inside the
        // fifteen seconds a config pull is given, so a fetch on an unmodified client would time out
        // on every attempt and the store would never update — with a timeout, not a refusal, in the
        // log, which reads like a network fault rather than a misconfiguration.
        let transport = OtaHttpTransport::new(client());
        assert_eq!(transport.client.timeout, ARTIFACT_REQUEST_TIMEOUT);
        assert!(ARTIFACT_REQUEST_TIMEOUT > RELAY_REQUEST_TIMEOUT);
        assert_eq!(
            client().timeout,
            REQUEST_TIMEOUT,
            "and nothing else changes"
        );
    }

    #[test]
    fn an_ack_body_is_the_shape_the_cloud_parses() {
        // The cloud reads `StoreOutcome` with `#[serde(tag = "outcome")]`; a refusal must carry its
        // class and reason at the top level, not nested.
        let body = serde_json::to_value(StoreOutcome::Rejected {
            status: "invalid_argument".to_owned(),
            message: "an order must have at least one line".to_owned(),
        })
        .expect("the outcome serialises");
        assert_eq!(body["outcome"], "rejected");
        assert_eq!(body["status"], "invalid_argument");
        assert_eq!(body["message"], "an order must have at least one line");
    }
}
