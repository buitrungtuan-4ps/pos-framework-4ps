// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `GET /api/pair/ca`: the store's root, for a device's "Trust this store" step
//! ([ADR-0281](../../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)
//! decision 3).
//!
//! Always served, over HTTP as well as HTTPS and in every mode, and before a device is paired: it
//! is how a device learns whether to show the trust step, which root to trust, and where HTTPS is.
//! A root certificate is public by design, so nothing here is a secret. `?format=json` answers 200
//! even before the store server holds a root; the three download formats answer 404 then.

use core::fmt::Write as _;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use pos_proto::WireEnum as _;
use serde::{Deserialize, Serialize};

use super::ERROR_REASON_HEADER;
use crate::store_lan::serve::{RootView, StoreLanStatus};

/// What `?format=json` answers.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct StorePairCa {
    /// The store's `store_lan_tls` mode: `STORE_LAN_TLS_MODE_OFF`, `_OFFERED` or `_REQUIRED`.
    mode: &'static str,
    /// The HTTPS port on this same host while HTTPS is served, else `null`. A device moves to
    /// HTTPS only when it is set.
    #[cfg_attr(feature = "openapi", schema(required = true))]
    https_port: Option<u16>,
    /// The root, PEM, or `null` until the store server holds one.
    #[cfg_attr(feature = "openapi", schema(required = true))]
    root_pem: Option<String>,
    /// The root's fingerprint as a person compares it with POS Console's Devices screen: the
    /// first 16 bytes of its SHA-256, eight groups of four upper-case hex digits. `null` with
    /// `root_pem`.
    #[cfg_attr(feature = "openapi", schema(required = true))]
    fingerprint: Option<String>,
    /// The root's whole SHA-256, upper-case hex pairs joined by colons, for pinning. `null` with
    /// `root_pem`.
    #[cfg_attr(feature = "openapi", schema(required = true))]
    fingerprint_sha256: Option<String>,
}

/// Which form of the root to answer with.
#[derive(Debug, Default, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::IntoParams))]
pub(crate) struct PairCaQuery {
    /// `json`, `der` or `mobileconfig`; absent for PEM.
    #[serde(default)]
    format: Option<String>,
}

/// `GET /api/pair/ca`, over `status`.
pub fn pair_ca_router(status: Arc<StoreLanStatus>) -> Router {
    Router::new()
        .route("/api/pair/ca", get(pair_ca))
        .with_state(status)
}

#[cfg_attr(feature = "openapi", utoipa::path(
    get,
    path = "/api/pair/ca",
    security(),
    extensions(("x-public-reason" = json!("nothing: a root certificate is public, and a device reads it before it is paired (ADR-0281)"))),
    params(PairCaQuery),
    responses(
        (status = 200, body = StorePairCa, description = "With `format=json`: the store's `mode`, the `https_port` while HTTPS is \
                                      served, and the root (`root_pem`, `fingerprint`, \
                                      `fingerprint_sha256`), each `null` until the store server holds \
                                      one. Otherwise the root itself: PEM \
                                      (`application/x-pem-file`), `format=der` \
                                      (`application/x-x509-ca-cert`) or `format=mobileconfig`, an \
                                      Apple configuration profile (`application/x-apple-aspen-config`)"),
        (status = 404, description = "A download asked for before the store server holds a root \
                                      (`STORE_LAN_ROOT_ABSENT`)"),
        (status = 400, description = "A `format` that is none of these (`INVALID_ARGUMENT`)"),
    ),
    tag = "pairing",
))]
/// `GET /api/pair/ca`: the store's root and its HTTPS standing.
pub(crate) async fn pair_ca(
    State(status): State<Arc<StoreLanStatus>>,
    Query(query): Query<PairCaQuery>,
) -> Response {
    let root = status.root();
    match query.format.as_deref() {
        Some("json") => Json(StorePairCa {
            mode: status.mode().as_wire(),
            https_port: status.https_port(),
            root_pem: root.as_ref().map(|root| root.pem.clone()),
            fingerprint: root.as_ref().map(|root| root.fingerprint.clone()),
            fingerprint_sha256: root.map(|root| root.fingerprint_sha256),
        })
        .into_response(),
        None | Some("pem") => download(
            root,
            "application/x-pem-file",
            "pos-store-lan-root.pem",
            |root| root.pem.clone().into_bytes(),
        ),
        Some("der") => download(
            root,
            "application/x-x509-ca-cert",
            "pos-store-lan-root.crt",
            |root| root.der.clone(),
        ),
        Some("mobileconfig") => download(
            root,
            "application/x-apple-aspen-config",
            "pos-store-lan-root.mobileconfig",
            |root| mobileconfig(root).into_bytes(),
        ),
        Some(_) => (
            StatusCode::BAD_REQUEST,
            [(
                ERROR_REASON_HEADER,
                HeaderValue::from_static("INVALID_ARGUMENT"),
            )],
            "format is json, der or mobileconfig, or absent for PEM",
        )
            .into_response(),
    }
}

fn download(
    root: Option<RootView>,
    content_type: &'static str,
    file_name: &'static str,
    body: impl FnOnce(&RootView) -> Vec<u8>,
) -> Response {
    let Some(root) = root else {
        return (
            StatusCode::NOT_FOUND,
            [(
                ERROR_REASON_HEADER,
                HeaderValue::from_static("STORE_LAN_ROOT_ABSENT"),
            )],
            "this store server holds no root yet",
        )
            .into_response();
    };
    let disposition = format!("attachment; filename=\"{file_name}\"");
    (
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(content_type)),
            (
                header::CONTENT_DISPOSITION,
                HeaderValue::from_str(&disposition)
                    .unwrap_or(HeaderValue::from_static("attachment")),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        body(&root),
    )
        .into_response()
}

/// An unsigned Apple configuration profile holding the root as a `com.apple.security.root`
/// payload. Its identifiers and UUIDs come from the root's own hash, so installing the profile for
/// the same root twice replaces it rather than adding a second.
fn mobileconfig(root: &RootView) -> String {
    let hex: String = root
        .fingerprint_sha256
        .replace(':', "")
        .to_ascii_lowercase();
    let uuid = |salt: &str| {
        let digest = <sha2::Sha256 as sha2::Digest>::digest(format!("{salt}{hex}").as_bytes());
        let h = digest.iter().take(16).fold(String::new(), |mut out, byte| {
            let _ = write!(out, "{byte:02X}");
            out
        });
        format!(
            "{}-{}-{}-{}-{}",
            h.get(0..8).unwrap_or_default(),
            h.get(8..12).unwrap_or_default(),
            h.get(12..16).unwrap_or_default(),
            h.get(16..20).unwrap_or_default(),
            h.get(20..32).unwrap_or_default()
        )
    };
    let short = hex.get(..16).unwrap_or_default();
    let name = format!("POS Store Server root {}", root.fingerprint);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>PayloadContent</key>
  <array>
    <dict>
      <key>PayloadCertificateFileName</key>
      <string>pos-store-lan-root.cer</string>
      <key>PayloadContent</key>
      <data>{data}</data>
      <key>PayloadDisplayName</key>
      <string>{name}</string>
      <key>PayloadIdentifier</key>
      <string>pos.store-lan.root.{short}</string>
      <key>PayloadType</key>
      <string>com.apple.security.root</string>
      <key>PayloadUUID</key>
      <string>{payload_uuid}</string>
      <key>PayloadVersion</key>
      <integer>1</integer>
    </dict>
  </array>
  <key>PayloadDisplayName</key>
  <string>{name}</string>
  <key>PayloadIdentifier</key>
  <string>pos.store-lan.{short}</string>
  <key>PayloadRemovalDisallowed</key>
  <false/>
  <key>PayloadType</key>
  <string>Configuration</string>
  <key>PayloadUUID</key>
  <string>{profile_uuid}</string>
  <key>PayloadVersion</key>
  <integer>1</integer>
</dict>
</plist>
"#,
        data = crate::store_lan::base64(&root.der),
        payload_uuid = uuid("payload"),
        profile_uuid = uuid("profile"),
    )
}
