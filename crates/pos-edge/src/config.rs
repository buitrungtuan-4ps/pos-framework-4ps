// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The edge's configuration.
//!
//! A store server is configured by activation and by the cloud config tree
//! ([ADR-0004](../../../docs/adr/0004-cloud-owned-configuration.md)), not by an operator editing
//! files. What lives here is the *bootstrap* configuration the binary needs before it can talk to
//! anything: where to listen, and which store it is. The hot-reloadable cloud configuration, with
//! last-known-good retention ([`docs/roadmap.md`](../../../docs/roadmap.md) P5), layers on top of
//! this in a later slice.

use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use pos_proto::ids::StoreId;
use serde::Deserialize;

use crate::error::EdgeError;

// Moved into pos-edge-printing with the printing that reads them (ADR-0170 decision 4);
// re-exported so `crate::config::ValueSource` and `log_in_force` resolve as before.
pub use pos_edge_printing::config::ValueSource;
pub(crate) use pos_edge_printing::config::log_in_force;

/// The default listen address: every interface, so any device on the store LAN can reach it, on a
/// memorable high port. Pairing (a later slice) is what makes reaching it safe.
const DEFAULT_BIND: &str = "0.0.0.0:8787";

/// The bootstrap configuration a `pos_edge` process needs to start.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeConfig {
    /// The address the HTTP server binds. Defaults to [`DEFAULT_BIND`].
    #[serde(default = "default_bind")]
    pub bind: SocketAddr,
    /// The address the store-LAN HTTPS port binds while the store's `store_lan_tls` mode is
    /// `OFFERED` or `REQUIRED`
    /// ([ADR-0281](../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)).
    /// Defaults to every interface on port 8443. Nothing listens there while the mode is `OFF`.
    #[serde(default = "default_https_bind")]
    pub https_bind: SocketAddr,
    /// Which store this machine is. Assigned at activation ([ADR-0003](../../../docs/adr/0003-cattle-not-pets.md));
    /// it identifies the event log this edge owns and is not itself PII.
    pub store_id: StoreId,
    /// The LAN IP to put in the pairing URL ([ADR-0030](../../../docs/adr/0030-pairing-and-offline-auth.md)),
    /// pinned by a DHCP reservation. `None` falls back to the bind address when it is a concrete
    /// interface, and otherwise the operator reads the IP off the console.
    #[serde(default)]
    pub advertised_ip: Option<IpAddr>,
    /// This edge's own public origin, for a store whose devices are **not** on its LAN
    /// ([ADR-0111](../../../docs/adr/0111-a-second-origin-may-address-the-edge.md)).
    ///
    /// When set it wins over [`Self::advertised_host`] in the pairing URL, because a box that has
    /// been given a public origin is a box whose devices cannot reach it by LAN address. When absent
    /// — every `EDGE_PLACEMENT_IN_STORE` store — nothing changes: the raw-IP form ADR-0030 argues
    /// for is minted exactly as it is today, and it does not move.
    ///
    /// **`https` is required, not preferred**, and [`Self::validate`] refuses anything else at
    /// start-up. A pairing URL carries a code that is redeemed for a bearer token; a bearer crossing
    /// a WAN in clear text is a bearer given away. ADR-0030's second field constraint — an in-browser
    /// camera needs a secure context — bites harder here too, because the hosted form is the one an
    /// operator is most likely to scan rather than type.
    ///
    /// It lives here rather than in the config tree, and that is not an inconsistency with the
    /// `origins` node: [ADR-0004](../../../docs/adr/0004-configuration-model.md) already drew this
    /// line and named this exact exception. The allow-list says *who may address the edge*, which is
    /// a fleet decision the cloud owns; this says *where this box is*, which is a fact about one
    /// machine's network that its operator knows and the cloud does not.
    #[serde(default)]
    pub public_origin: Option<url::Url>,
    /// The base URL of this store's cloud ([ADR-0085](../../../docs/adr/0085-edge-cloud-sync-transport.md)),
    /// written into `config.toml` at provisioning ([ADR-0065](../../../docs/adr/0065-cloud-org-registry.md)).
    /// When set, the edge runs its config-pull and heartbeat loops against it (authenticated with the
    /// scoped `read_config` key from `POS_EDGE_SYNC_KEY`); when absent, the edge runs LAN-only and
    /// spawns no cloud loops, exactly as a demo or a not-yet-provisioned box does. It is not a secret —
    /// the credential is — so it lives here rather than in the environment.
    #[serde(default)]
    pub cloud_url: Option<url::Url>,
    /// A PEM file of extra root certificates to trust the cloud's certificate from, for a cloud
    /// whose certificate comes from a private CA ([`crate::cloud_roots`]). Added to the bundled
    /// public roots, never instead of them, for every client that dials [`Self::cloud_url`]. Absent,
    /// only the public roots are trusted. Not a secret: a root certificate is public by design.
    #[serde(default)]
    pub cloud_ca_file: Option<PathBuf>,
    /// Where the SQLite event store lives ([ADR-0015](../../../docs/adr/0015-sqlite-access.md)).
    /// Relative to the working directory the service unit sets. Defaults to `store.sqlite`.
    #[serde(default = "default_store_path")]
    pub store_path: PathBuf,
    /// Where this store publishes its committed events
    /// ([ADR-0087](../../../docs/adr/0087-edge-relay-and-event-publish.md)). Absent means the edge
    /// runs no event-publish loop: it still trades, and its outbox simply grows until a stream is
    /// configured. The server **URL** is deliberately not here — it is the one field that would carry
    /// a credential, so it comes from the environment (see [`NatsConfig`]).
    #[serde(default)]
    pub nats: Option<NatsConfig>,
    /// **Deprecated** ([ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
    /// decision 6): how many minutes a signed-in device may sit idle before its sign-in stops
    /// counting ([ADR-0091](../../../docs/adr/0091-durable-edge-auth-state.md)). The store's
    /// configuration sets it now, as `session.sign_in_idle_timeout_minutes`, and that value wins.
    ///
    /// Kept so a box that sets it here keeps its window until the console sets one: it applies
    /// only while the published configuration sets none, and the edge logs a warning at start-up
    /// when it is the window in use. Absent, the window is thirty minutes. `0` is refused by
    /// [`Self::validate`], because a zero window signs a device out between its own two requests.
    ///
    /// Sign-in survives a restart, which is what stops a power blip or an OTA install making every
    /// member of staff re-enter a PIN mid-service. The cost of that is a till carried off while
    /// signed in as a manager, and this window is what bounds it: past it, the device is treated as
    /// signed out.
    #[serde(default)]
    pub sign_in_idle_timeout_minutes: Option<u64>,
    /// Where to load printing fonts from
    /// ([ADR-0102](../../../docs/adr/0102-printing-any-script.md)).
    ///
    /// A thermal printer's firmware carries a few hundred glyphs, which is not Vietnamese and is
    /// nowhere near Japanese or Devanagari, so anything outside plain ASCII is drawn by this box and
    /// sent as a raster. That needs fonts, and fonts are a deployment asset rather than framework
    /// code — a framework that embedded one would ship every store several megabytes it will not
    /// print and still not cover the next country.
    ///
    /// Every `.ttf`, `.otf` and `.ttc` under each directory, subdirectories included, is considered:
    /// directories in the order given, and within one the plain sans-serif families first and then
    /// filename order. That order is the fallback order. A face is kept only if it adds a character
    /// the store prints — Latin and Vietnamese always, plus whatever the synced menu, floor and
    /// receipt header use — so a Windows font directory no longer fills memory with scripts the shop
    /// never prints. Defaults to the standard system font directories for the platform, which is
    /// where the packages `deploy/edge/README.md` names install to.
    ///
    /// A box that loads no font still trades and still prints ASCII; it refuses the lines it cannot
    /// draw, and says which scripts it can print at start-up.
    #[serde(default = "default_font_directories")]
    pub font_directories: Vec<PathBuf>,
    /// **Deprecated** ([ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
    /// decision 6): how tall printed text is, in printer dots per em. The store's configuration
    /// sets it now, as `printing.font_size_dots`, and that value wins from the next print.
    ///
    /// Only applies to rasterised lines. A line the printer's own character set covers is still sent
    /// as text and drawn in the firmware's font, which this does not change.
    ///
    /// Kept so a box that sets it here keeps its size until the console sets one: it applies only
    /// while the store's configuration sets none, and the edge logs a warning while it is the size
    /// in use. Absent or `0`, the size is 24, a comfortable receipt body at the 203 dpi every common
    /// thermal printer runs at.
    #[serde(default)]
    pub font_size_dots: Option<u16>,
    /// **Deprecated** as a number, and kept as the off-switch
    /// ([ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
    /// decision 6): how many hours between sealed off-box archives of this store's database
    /// ([ADR-0124](../../../docs/adr/0124-a-store-that-can-be-restored.md)). The store's
    /// configuration sets the interval now, as `backup.interval_hours`, and that value wins.
    ///
    /// An archive is a `VACUUM INTO` copy of the whole database, compressed and encrypted at the
    /// till, shipped to the cloud, and never readable by it. The interval is the recovery point: a
    /// store on the default loses at most a day of trading if its disk dies, and lowering it costs
    /// one snapshot's worth of disk and uplink each time.
    ///
    /// A number here is kept so a box keeps its interval until the console sets one: it applies
    /// only while the store's configuration sets none, and the edge logs a warning while it is the
    /// interval in use. Absent, the interval is a day.
    ///
    /// `0` turns archiving off, for a box on a metered link whose operator has arranged something
    /// else. It is the one off-switch: no published value switches archiving off, and none
    /// overrides this. It is announced as a warning at start-up rather than accepted quietly — a
    /// store with no backups is a fact somebody should have to see in the log.
    ///
    /// Archiving also requires a cloud: a box with no [`Self::cloud_url`], no scoped sync key, or a
    /// cloud without archive storage configured has nowhere to ship to, and says so.
    #[serde(default)]
    pub backup_interval_hours: Option<u64>,
    /// The time server this box measures its own clock against (roadmap-v3 PF4, [`crate::sntp`]),
    /// as a host name or an IP address, always on port 123. Defaults to
    /// [`DEFAULT_SNTP_SERVER`](crate::sntp::DEFAULT_SNTP_SERVER).
    ///
    /// The edge only *measures*: the operating system still sets the clock. Point this at the time
    /// server the store's network already uses when outbound UDP 123 to the internet is blocked,
    /// or the measurement fails every time and says so once in the log.
    ///
    /// An empty string turns the measurement off. It is announced as a warning at start-up rather
    /// than accepted quietly, because a clock drifting unwatched files sales under the wrong day.
    #[serde(default = "default_sntp_server")]
    pub sntp_server: String,
}

/// [`crate::sntp::DEFAULT_SNTP_SERVER`], owned, for serde.
fn default_sntp_server() -> String {
    crate::sntp::DEFAULT_SNTP_SERVER.to_owned()
}

/// The standard font directories for this platform.
///
/// Not a guess at one distribution's layout: each entry is where that platform's own font packages
/// install to, so a box that ran the install step in `deploy/edge/README.md` is already covered and
/// `font_directories` only has to be set for a font kept somewhere else.
fn default_font_directories() -> Vec<PathBuf> {
    if cfg!(windows) {
        vec![PathBuf::from(r"C:\Windows\Fonts")]
    } else {
        vec![
            PathBuf::from("/usr/share/fonts/truetype"),
            PathBuf::from("/usr/share/fonts/opentype"),
            PathBuf::from("/usr/local/share/fonts"),
        ]
    }
}

/// The JetStream stream this store publishes into
/// ([ADR-0087](../../../docs/adr/0087-edge-relay-and-event-publish.md)).
///
/// Both fields must match the cloud consumer's `stream` / `filter_subject`, or the events land
/// somewhere nothing reads. Neither is a secret, which is why they live in `config.toml` while the
/// server URL does not.
///
/// **Both are fleet-wide, and identical on every store** ([ADR-0087](../../../docs/adr/0087-edge-relay-and-event-publish.md)
/// Amendment 1): the cloud binds one durable consumer to one named stream, so per-store streams
/// would be ingested one store deep, and a per-store *subject* inside a shared stream would be
/// refused for every box after the first — the handshake's create-or-get does not add a subject to a
/// stream that already exists. The store the event came from is inside the event, not in the
/// subject.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct NatsConfig {
    /// The stream name — one for the fleet, `POS_FLEET`, matching `cloud.toml`'s `[nats] stream`.
    pub stream: String,
    /// The subject every event is published to — `pos.fleet.events`, the same on every store.
    pub subject: String,
}

impl EdgeConfig {
    /// Builds a configuration directly, for tests and the on-fakes example.
    #[must_use]
    pub fn new(bind: SocketAddr, store_id: StoreId) -> Self {
        Self {
            bind,
            https_bind: default_https_bind(),
            store_id,
            advertised_ip: None,
            public_origin: None,
            cloud_url: None,
            cloud_ca_file: None,
            store_path: default_store_path(),
            nats: None,
            sign_in_idle_timeout_minutes: None,
            font_directories: default_font_directories(),
            font_size_dots: None,
            backup_interval_hours: None,
            sntp_server: default_sntp_server(),
        }
    }

    /// How long a signed-in device may idle when the store's configuration sets no window: this
    /// file's deprecated value, or [`DEFAULT_SIGN_IN_IDLE_TIMEOUT`](crate::auth::DEFAULT_SIGN_IN_IDLE_TIMEOUT).
    #[must_use]
    pub fn sign_in_idle_timeout(&self) -> Duration {
        self.sign_in_idle_timeout_minutes
            .map_or(crate::auth::DEFAULT_SIGN_IN_IDLE_TIMEOUT, |minutes| {
                Duration::from_secs(minutes.saturating_mul(60))
            })
    }

    /// Rejects a configuration that would misbehave rather than starting with it.
    ///
    /// # Errors
    ///
    /// [`EdgeError::Config`] when `sign_in_idle_timeout_minutes` is zero: a zero window signs a
    /// device out between its own two requests, which looks like a broken till rather than like a
    /// policy. A deployment that wants the pre-S0d behaviour uses the revoke-all break-glass after a
    /// restart instead.
    ///
    /// [`EdgeError::Config`] when `public_origin` is not `https` with a host. Refused at start-up
    /// rather than at mint time, because the alternative is a box that runs happily and hands an
    /// operator a URL that gives away a bearer token the first time anyone scans it (ADR-0111).
    pub fn validate(&self) -> Result<(), EdgeError> {
        if self.sign_in_idle_timeout_minutes == Some(0) {
            return Err(EdgeError::Config(
                "sign_in_idle_timeout_minutes must be at least 1: a zero window signs a device out \
                 between its own two requests (ADR-0091)"
                    .to_owned(),
            ));
        }
        if let Some(origin) = &self.public_origin {
            if origin.scheme() != "https" {
                return Err(EdgeError::Config(format!(
                    "public_origin must be https, got {}: a pairing URL carries a code redeemed for \
                     a bearer token, and a bearer crossing a WAN in clear text is a bearer given \
                     away (ADR-0111)",
                    origin.scheme(),
                )));
            }
            if origin.host_str().is_none() {
                return Err(EdgeError::Config(
                    "public_origin must name a host: it is the address a device pairs against \
                     (ADR-0111)"
                        .to_owned(),
                ));
            }
        }
        Ok(())
    }

    /// The host to advertise in the pairing URL: the configured `advertised_ip`, or the bind IP when
    /// it names a concrete interface (not `0.0.0.0`/`::`), or `None` when only the operator knows it.
    #[must_use]
    pub fn advertised_host(&self) -> Option<IpAddr> {
        self.advertised_ip.or_else(|| {
            let ip = self.bind.ip();
            if ip.is_unspecified() { None } else { Some(ip) }
        })
    }

    /// Parses a configuration from TOML.
    ///
    /// # Errors
    ///
    /// [`EdgeError::ConfigParse`] if the text is not valid configuration — an unknown key, a missing
    /// `store_id`, or a malformed address.
    pub fn from_toml_str(text: &str) -> Result<Self, EdgeError> {
        toml::from_str(text).map_err(EdgeError::ConfigParse)
    }

    /// Reads and parses the configuration file at `path`.
    ///
    /// # Errors
    ///
    /// [`EdgeError::ConfigRead`] if the file cannot be read, or [`EdgeError::ConfigParse`] if its
    /// contents are not valid configuration.
    pub fn load(path: &Path) -> Result<Self, EdgeError> {
        let text = std::fs::read_to_string(path).map_err(|source| EdgeError::ConfigRead {
            path: path.display().to_string(),
            source,
        })?;
        Self::from_toml_str(&text)
    }
}

/// The serde default for [`EdgeConfig::bind`]. Infallible: [`DEFAULT_BIND`] is a valid literal, and a
/// unit test proves it.
fn default_bind() -> SocketAddr {
    DEFAULT_BIND
        .parse()
        .unwrap_or_else(|_| SocketAddr::from(([0, 0, 0, 0], 8787)))
}

/// The serde default for [`EdgeConfig::https_bind`]: every interface, port 8443.
fn default_https_bind() -> SocketAddr {
    SocketAddr::from(([0, 0, 0, 0], 8443))
}

/// The serde default for [`EdgeConfig::store_path`].
fn default_store_path() -> PathBuf {
    PathBuf::from("store.sqlite")
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{DEFAULT_BIND, EdgeConfig, default_bind};

    #[test]
    fn the_default_bind_literal_parses() {
        assert_eq!(default_bind().to_string(), DEFAULT_BIND);
    }

    /// A store id, so the fixtures below parse.
    const STORE_ID: &str = "store_id = \"01J0000000000000000000000A\"";

    #[test]
    fn a_hosted_store_may_name_its_public_origin() {
        let config = EdgeConfig::from_toml_str(&format!(
            "{STORE_ID}\npublic_origin = \"https://till.example\""
        ))
        .expect("an https origin parses");
        config.validate().expect("an https origin is accepted");
        assert_eq!(
            config
                .public_origin
                .as_ref()
                .map(url::Url::as_str)
                .unwrap_or_default(),
            "https://till.example/",
        );
    }

    #[test]
    fn a_plain_http_public_origin_is_refused_at_start_up() {
        // A pairing URL carries a code redeemed for a bearer token (ADR-0111). Refusing here rather
        // than at mint time is the difference between a box that will not start and a box that runs
        // happily and gives the token away the first time anyone scans the URL it printed.
        let config = EdgeConfig::from_toml_str(&format!(
            "{STORE_ID}\npublic_origin = \"http://till.example\""
        ))
        .expect("the field parses; it is validate that objects");
        let refusal = config.validate().expect_err("plain http is refused");
        let message = refusal.to_string();
        assert!(
            message.contains("public_origin must be https"),
            "the refusal must name the field and the rule; got {message}",
        );
    }

    #[test]
    fn a_store_with_no_public_origin_is_unchanged() {
        // Every in-store store. The field is absent, validation says nothing about it, and the
        // raw-IP pairing URL ADR-0030 argues for is what gets minted.
        let config = EdgeConfig::from_toml_str(STORE_ID).expect("parses");
        assert!(config.public_origin.is_none());
        config.validate().expect("an absent origin is not a fault");
    }

    #[test]
    fn the_deprecated_idle_timeout_is_read_only_when_the_file_sets_it() {
        // Absent: nothing here to fall back on but the thirty minutes the register defaults to
        // (ADR-0160 decision 6).
        let config = EdgeConfig::from_toml_str(STORE_ID).expect("parses");
        assert_eq!(config.sign_in_idle_timeout_minutes, None);
        assert_eq!(
            config.sign_in_idle_timeout(),
            crate::auth::DEFAULT_SIGN_IN_IDLE_TIMEOUT
        );
        config.validate().expect("an absent window is not a fault");

        let config =
            EdgeConfig::from_toml_str(&format!("{STORE_ID}\nsign_in_idle_timeout_minutes = 45"))
                .expect("the deprecated key still parses");
        assert_eq!(config.sign_in_idle_timeout_minutes, Some(45));
        assert_eq!(
            config.sign_in_idle_timeout(),
            std::time::Duration::from_secs(45 * 60)
        );

        let config =
            EdgeConfig::from_toml_str(&format!("{STORE_ID}\nsign_in_idle_timeout_minutes = 0"))
                .expect("the field parses; it is validate that objects");
        assert!(config.validate().is_err(), "a zero window is refused");
    }

    #[test]
    fn a_store_id_is_required() {
        // No store_id: the edge does not know which log it owns, so this must fail rather than
        // silently pick one.
        let err = EdgeConfig::from_toml_str("bind = \"0.0.0.0:9000\"");
        assert!(err.is_err(), "missing store_id must be rejected");
    }

    #[test]
    fn bind_defaults_when_omitted() {
        let config =
            EdgeConfig::from_toml_str("store_id = \"01JQ0000000000000000000001\"").expect("parses");
        assert_eq!(config.bind, default_bind());
    }

    #[test]
    fn an_unknown_key_is_rejected() {
        // deny_unknown_fields: a typo in a config key is a mistake to surface at load, not to ignore.
        let text = "store_id = \"01JQ0000000000000000000001\"\nlisten = \"0.0.0.0:80\"";
        assert!(EdgeConfig::from_toml_str(text).is_err());
    }

    #[test]
    fn the_clock_is_measured_against_the_default_server_unless_told_otherwise() {
        let config =
            EdgeConfig::from_toml_str("store_id = \"01JQ0000000000000000000001\"").expect("parses");
        assert_eq!(config.sntp_server, crate::sntp::DEFAULT_SNTP_SERVER);
        let text = "store_id = \"01JQ0000000000000000000001\"\nsntp_server = \"192.168.1.1\"";
        let config = EdgeConfig::from_toml_str(text).expect("parses");
        assert_eq!(config.sntp_server, "192.168.1.1");
    }

    #[test]
    fn cloud_url_defaults_to_none() {
        // A config that names no cloud is LAN-only — the edge spawns no cloud loops (ADR-0085), which
        // keeps the on-fakes example and a not-yet-provisioned box booting exactly as before.
        let config =
            EdgeConfig::from_toml_str("store_id = \"01JQ0000000000000000000001\"").expect("parses");
        assert!(config.cloud_url.is_none());
    }

    #[test]
    fn a_cloud_url_parses_when_present() {
        let text =
            "store_id = \"01JQ0000000000000000000001\"\ncloud_url = \"https://acme.pos.example\"";
        let config = EdgeConfig::from_toml_str(text).expect("parses");
        assert_eq!(
            config.cloud_url.as_ref().map(url::Url::as_str),
            Some("https://acme.pos.example/"),
        );
    }

    #[test]
    fn a_cloud_ca_file_parses_when_present() {
        let text = "store_id = \"01JQ0000000000000000000001\"\ncloud_ca_file = \"/etc/pos-edge/cloud-ca.pem\"";
        let config = EdgeConfig::from_toml_str(text).expect("parses");
        assert_eq!(
            config.cloud_ca_file.as_deref(),
            Some(Path::new("/etc/pos-edge/cloud-ca.pem")),
        );
    }

    /// The file the appliance writes, which the console's build holds to be the wizard's own word for
    /// word: a new store names no bus (ADR-0363), so it sends its events over HTTPS.
    #[test]
    fn the_file_a_new_store_is_given_names_no_bus() {
        let script = include_str!("../../../deploy/appliance/provision.sh");
        let (_, template) = script
            .split_once("cat <<'POS_EDGE_CONFIG'\n")
            .expect("the template");
        let (template, _) = template.split_once("\nPOS_EDGE_CONFIG\n").expect("its end");
        let text = template
            .replace("@STORE_ID@", "01JQ0000000000000000000001")
            .replace("@CLOUD_URL@", "https://cloud.example.com");
        let config = EdgeConfig::from_toml_str(&text).expect("the store reads it");
        assert!(config.nats.is_none());
        assert!(config.cloud_url.is_some());
    }

    #[test]
    fn nats_defaults_to_none() {
        // No stream configured is a store that trades and keeps its events locally (ADR-0087); the
        // outbox grows rather than the box refusing to boot.
        let config =
            EdgeConfig::from_toml_str("store_id = \"01JQ0000000000000000000001\"").expect("parses");
        assert!(config.nats.is_none());
    }

    #[test]
    fn a_nats_section_parses_stream_and_subject() {
        // The fleet shape the console generates, and the one `cloud.toml` is armed with: one stream,
        // one subject, identical on every store (ADR-0087 Amendment 1).
        let text = "store_id = \"01JQ0000000000000000000001\"\n\
                    [nats]\n\
                    stream = \"POS_FLEET\"\n\
                    subject = \"pos.fleet.events\"";
        let config = EdgeConfig::from_toml_str(text).expect("parses");
        let nats = config.nats.expect("the section is present");
        assert_eq!(nats.stream, "POS_FLEET");
        assert_eq!(nats.subject, "pos.fleet.events");
    }

    #[test]
    fn a_top_level_key_below_the_nats_table_is_refused_rather_than_misread() {
        // Why the console's generator puts `[nats]` last and says so in a comment (E3): TOML reads
        // every key after a table header as part of that table, so an operator who uncommented
        // `store_path` below the header would be setting `nats.store_path`. `deny_unknown_fields`
        // makes that a load-time refusal, which is the whole reason the warning can be trusted — the
        // alternative would be a store quietly ignoring its own configuration.
        let above = "store_id = \"01JQ0000000000000000000001\"\n\
                     store_path = \"store.sqlite\"\n\
                     [nats]\n\
                     stream = \"POS_FLEET\"\n\
                     subject = \"pos.fleet.events\"";
        let below = "store_id = \"01JQ0000000000000000000001\"\n\
                     [nats]\n\
                     stream = \"POS_FLEET\"\n\
                     subject = \"pos.fleet.events\"\n\
                     store_path = \"store.sqlite\"";
        // The same three lines in the order the generator emits them.
        assert_eq!(
            EdgeConfig::from_toml_str(above)
                .expect("parses with the table last")
                .store_path,
            std::path::PathBuf::from("store.sqlite")
        );
        // And the same three lines with only the position changed.
        assert!(EdgeConfig::from_toml_str(below).is_err());
    }

    #[test]
    fn a_nats_url_in_config_is_rejected() {
        // The server URL is the one field that would carry a credential, so it comes from the
        // environment and `deny_unknown_fields` makes putting it here a load-time error rather than a
        // secret quietly committed to `config.toml` (ADR-0086, ADR-0087).
        let text = "store_id = \"01JQ0000000000000000000001\"\n\
                    [nats]\n\
                    stream = \"S\"\n\
                    subject = \"s\"\n\
                    url = \"nats://user:secret@cloud.example:4222\"";
        assert!(EdgeConfig::from_toml_str(text).is_err());
    }
}
