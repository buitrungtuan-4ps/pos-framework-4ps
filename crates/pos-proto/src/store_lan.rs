// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! HTTPS on the store LAN
//! ([ADR-0281](../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)):
//! the published `store_lan_tls` node, and what POS Cloud hands a store server so it can serve
//! HTTPS under the deployment's own root.
//!
//! The node is how HTTPS rolls out (decision 5): `OFF` by default, `OFFERED` serves HTTPS beside
//! HTTP, `REQUIRED` narrows HTTP to pairing, the root download and a redirect. A store whose node is
//! absent, unspecified or unknown runs `OFF`, exactly as before the node existed.
//!
//! [`StoreLanGrant`] is the certificate half (decision 2): the store server sends only its public
//! key, at activation, at a claim or when its intermediate has 60 days left, and gets back an
//! intermediate it signs its own leaves with, the root devices trust, and the root's fingerprint.

use serde::{Deserialize, Serialize};

use crate::wire_enum;
use crate::wire_enum::{Open, is_absent};

wire_enum! {
    /// Whether a store server serves HTTPS on the LAN, and whether it still serves the till over
    /// HTTP (ADR-0281 decision 5).
    StoreLanTlsMode, prefix = "STORE_LAN_TLS_MODE";
    /// HTTP only, as before the setting: the default.
    Off = "OFF",
    /// HTTPS beside HTTP. A device that trusts the root moves to HTTPS; one that does not keeps
    /// working over HTTP.
    Offered = "OFFERED",
    /// HTTPS for everything. HTTP serves only the health check, pairing, the root download and a
    /// redirect to HTTPS.
    Required = "REQUIRED",
}

/// The `store_lan_tls` node.
///
/// No `deny_unknown_fields`, as for every published node: an edge on an older release applies a
/// node that carries a field it does not know, rather than refusing the whole document.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct PublishedStoreLanTls {
    /// The store's mode. Read it through [`PublishedStoreLanTls::mode`]. A value that is not a
    /// token reads as absent. Left off the wire while absent.
    #[serde(default, deserialize_with = "token", skip_serializing_if = "is_absent")]
    pub mode: Open<StoreLanTlsMode>,
}

impl PublishedStoreLanTls {
    /// The node's key in a store's configuration document.
    pub const NODE: &'static str = "store_lan_tls";

    /// The mode the store server runs: the node's [`StoreLanTlsMode::Offered`] or
    /// [`StoreLanTlsMode::Required`], and [`StoreLanTlsMode::Off`] for an absent, unspecified or
    /// unknown value, so a value this release does not know never turns HTTP off.
    #[must_use]
    pub fn mode(&self) -> StoreLanTlsMode {
        match self.mode.known() {
            StoreLanTlsMode::Offered => StoreLanTlsMode::Offered,
            StoreLanTlsMode::Required => StoreLanTlsMode::Required,
            StoreLanTlsMode::Unspecified | StoreLanTlsMode::Off => StoreLanTlsMode::Off,
        }
    }
}

/// A mode as the node carries it: a token, kept as it came where this release does not know it,
/// and nothing for a value that is not a token.
fn token<'de, D>(deserializer: D) -> Result<Open<StoreLanTlsMode>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(serde_json::Value::deserialize(deserializer)?
        .as_str()
        .map_or_else(Open::default, Open::parse))
}

/// What POS Cloud returns to a store server for the public key it sent (ADR-0281 decision 2): its
/// intermediate, the deployment's root, and the root's fingerprint. Certificates only; no private
/// key ever crosses the wire in either direction.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct StoreLanGrant {
    /// The store server's intermediate, PEM. Valid for a year, it may sign only leaves for private
    /// addresses and `.local` names.
    pub intermediate_pem: String,
    /// The deployment's root, PEM: what a device trusts once at pairing.
    pub root_pem: String,
    /// The root's fingerprint as a person compares it: the first 16 bytes of its SHA-256, eight
    /// groups of four upper-case hexadecimal digits.
    pub root_fingerprint: String,
    /// When the intermediate stops being valid, Unix milliseconds. The store server asks for a new
    /// one when 60 days remain.
    pub intermediate_expiry_time: i64,
}

/// The common name of store `store_id`'s intermediate. The cloud issues the intermediate under it
/// and the store server names the issuer of its leaves with it, so a leaf's issuer is the
/// intermediate's subject without either side parsing a certificate.
#[must_use]
pub fn intermediate_common_name(store_id: &str) -> String {
    format!("POS Store Server {store_id}")
}

/// How many days before its intermediate expires a store server asks for a new one.
pub const RENEW_DAYS_BEFORE_EXPIRY: i64 = 60;

#[cfg(test)]
mod tests {
    use super::{PublishedStoreLanTls, StoreLanTlsMode};

    #[test]
    fn https_is_off_unless_the_node_offers_or_requires_it() {
        for (text, read) in [
            ("{}", StoreLanTlsMode::Off),
            (
                r#"{ "mode": "STORE_LAN_TLS_MODE_OFF" }"#,
                StoreLanTlsMode::Off,
            ),
            (
                r#"{ "mode": "STORE_LAN_TLS_MODE_OFFERED" }"#,
                StoreLanTlsMode::Offered,
            ),
            (
                r#"{ "mode": "STORE_LAN_TLS_MODE_REQUIRED" }"#,
                StoreLanTlsMode::Required,
            ),
            (
                r#"{ "mode": "STORE_LAN_TLS_MODE_UNSPECIFIED" }"#,
                StoreLanTlsMode::Off,
            ),
            (
                r#"{ "mode": "STORE_LAN_TLS_MODE_LATER" }"#,
                StoreLanTlsMode::Off,
            ),
            (r#"{ "mode": true }"#, StoreLanTlsMode::Off),
        ] {
            let node: PublishedStoreLanTls = serde_json::from_str(text).unwrap_or_default();
            assert_eq!(node.mode(), read, "{text}");
        }
    }

    #[test]
    fn an_unknown_mode_is_kept_as_it_came() {
        let node: PublishedStoreLanTls =
            serde_json::from_str(r#"{ "mode": "STORE_LAN_TLS_MODE_LATER" }"#).unwrap_or_default();
        let back = serde_json::to_value(&node).unwrap_or_default();
        assert_eq!(
            back.get("mode").and_then(serde_json::Value::as_str),
            Some("STORE_LAN_TLS_MODE_LATER")
        );
    }
}
