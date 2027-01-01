// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The HTTP transport seam and its production TLS implementation
//! ([ADR-0054](../../../../docs/adr/0054-edge-cloud-http-client.md)).
//!
//! [`HttpTransport`] is the one thing that touches a socket; [`TlsHttpTransport`] is the concrete
//! sender the edge composes, on the rustls/hyper stack already in the tree
//! ([ADR-0038](../../../../docs/adr/0038-webhook-tls-sender.md)). Unlike the webhook sender, this dials
//! exactly one trusted host — the store's own cloud — so it resolves and connects the ordinary way;
//! there is no SSRF surface to defend.

use core::future::Future;
use core::time::Duration;

use tokio_rustls::rustls::pki_types::CertificateDer;

use crate::connection::{Again, CloudConnection, CloudRequest};

/// One HTTP request/response over some transport — the seam the socket lives behind.
///
/// Only a JSON `POST` is needed, so that is all this exposes; keeping it to one method keeps the stub
/// the contract suite runs against trivial. The implementor owns the connection; the caller sees only
/// the status and body.
pub trait HttpTransport: Send + Sync {
    /// `POST`s `body` as `application/json` to `path` (joined onto the transport's base URL) and
    /// returns the response status and body.
    ///
    /// # Errors
    ///
    /// [`TransportError`] if the request could not be completed — the host could not be resolved,
    /// dialed, TLS-handshaken, or answered within the timeout. A non-2xx *response* is not an error
    /// here; it comes back in [`HttpResponse::status`] for the caller to map.
    fn post_json(
        &self,
        path: &str,
        body: Vec<u8>,
    ) -> impl Future<Output = Result<HttpResponse, TransportError>> + Send;

    /// [`Self::post_json`] for a batch of events, which the cloud stores once however often it is sent. A
    /// transport that can send it a second time, when the first is not answered, does so here.
    ///
    /// # Errors
    ///
    /// [`TransportError`], as for [`Self::post_json`].
    fn post_events(
        &self,
        path: &str,
        body: Vec<u8>,
    ) -> impl Future<Output = Result<HttpResponse, TransportError>> + Send {
        self.post_json(path, body)
    }

    /// `POST`s `body` to `path` under `content_type`, for the one payload that is not JSON: a
    /// sealed store archive ([ADR-0124](../../../../docs/adr/0124-a-store-that-can-be-restored.md)).
    ///
    /// A separate method rather than a `content_type` parameter on [`Self::post_json`], because
    /// every other call on this transport genuinely is JSON and should not have to say so. Base64
    /// inside a JSON object was the alternative and is the same one the artifact fetch already
    /// rejected: it would inflate tens of megabytes by a third to avoid one method.
    ///
    /// # Errors
    ///
    /// [`TransportError`], on the same terms as [`Self::post_json`] — a non-2xx response is not an
    /// error here.
    fn post_bytes(
        &self,
        path: &str,
        content_type: &str,
        body: Vec<u8>,
    ) -> impl Future<Output = Result<HttpResponse, TransportError>> + Send;
}

/// A response from the cloud: the HTTP status, the body bytes, and the response headers.
///
/// Headers are carried because the artifact fetch needs one: the signature travels in
/// `X-Pos-Artifact-Signature` while the body stays the raw artifact
/// ([ADR-0092](../../../../docs/adr/0092-artifact-trust-chain.md)). Putting both in a JSON object would
/// mean base64-encoding tens of megabytes to move a few hundred bytes.
#[derive(Debug, Clone, Default)]
pub struct HttpResponse {
    /// The HTTP status code.
    pub status: u16,
    /// The response body, verbatim.
    pub body: Vec<u8>,
    /// The response headers, in the order received, as `(name, value)`. Names are lowercased on the
    /// way in; read them through [`Self::header`] rather than by index.
    pub headers: Vec<(String, String)>,
}

impl HttpResponse {
    /// The first value for `name`, matched case-insensitively.
    ///
    /// HTTP header names are case-insensitive, and a stub transport in a test is exactly where
    /// somebody writes `X-Pos-Artifact-Signature` while the wire delivers `x-pos-artifact-signature`
    /// — so the comparison, not the caller, handles it.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _value)| header.eq_ignore_ascii_case(name))
            .map(|(_header, value)| value.as_str())
    }
}

/// A transport-level failure — the cloud could not be reached — as distinct from a response the
/// caller must interpret. Always maps to [`unavailable`](pos_ports::PortError::unavailable).
#[derive(Debug, thiserror::Error)]
#[error("the cloud transport failed: {0}")]
pub struct TransportError(String);

impl TransportError {
    /// A transport failure carrying a human-readable reason.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

// The words a failure that never reached the cloud is reported in, kept in one place so
// [`unreached`] reads back exactly what [`CloudConnection`] wrote.
pub(crate) const TLS_HANDSHAKE_FAILED: &str = "the TLS handshake failed";
pub(crate) const RESOLVE_FAILED: &str = "resolving the cloud host failed";
pub(crate) const CONNECT_FAILED: &str = "connecting to the cloud failed";
pub(crate) const NO_ADDRESSES: &str = "the cloud host resolved to no addresses";
pub(crate) const TIMED_OUT: &str = "the request to the cloud timed out";

/// Why a request never reached the cloud, when it did not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unreached {
    /// The cloud answered, but its certificate was not trusted or the TLS handshake failed: a cloud
    /// on a private CA this box has not been told to trust, or something in between rewriting TLS.
    Untrusted,
    /// The cloud's name did not resolve, nothing accepted the connection, or it did not answer in
    /// time.
    Unreachable,
}

/// Reads back from a failure's message — a [`TransportError`], or the `unavailable` port error it
/// was mapped to — why the request never reached the cloud; `None` for any other failure, the
/// cloud's own answers included. The port error carries only a message, so this is how a caller
/// that holds one (the edge's `/setup`) tells a certificate it does not trust from no network.
#[must_use]
pub fn unreached(message: &str) -> Option<Unreached> {
    if message.contains(TLS_HANDSHAKE_FAILED) {
        Some(Unreached::Untrusted)
    } else if [RESOLVE_FAILED, CONNECT_FAILED, NO_ADDRESSES, TIMED_OUT]
        .iter()
        .any(|words| message.contains(words))
    {
        Some(Unreached::Unreachable)
    } else {
        None
    }
}

/// The production transport for what needs no credential: the activation and the claim. Everything else a
/// store asks goes out with its credential, over the same [`CloudConnection`] underneath
/// ([ADR-0386](../../../../docs/adr/0386-a-store-keeps-one-connection-to-the-cloud.md)).
#[derive(Debug, Clone)]
pub struct TlsHttpTransport {
    connection: CloudConnection,
    timeout: Duration,
}

/// The most a compressed answer to an activation or a claim may unpack to.
const ANSWER_LIMIT: usize = 1024 * 1024;

impl TlsHttpTransport {
    /// Builds a transport pointed at `base_url` (the store's cloud), trusting the bundled Mozilla
    /// roots and giving each request `timeout` to complete.
    ///
    /// # Errors
    ///
    /// [`TransportError`] if `base_url` is not a valid `https` URL with a host, or if the `ring`
    /// provider cannot supply the safe default TLS protocol versions (a build-time impossibility, so
    /// it is a `Result` here only to keep this constructor panic-free per the workspace lints).
    pub fn new(base_url: &str, timeout: Duration) -> Result<Self, TransportError> {
        Self::trusting(base_url, timeout, &[])
    }

    /// [`Self::new`], also trusting `extra_roots`: the roots of a private CA the store's cloud
    /// presents a certificate from, added to the bundled Mozilla set rather than replacing it.
    ///
    /// # Errors
    ///
    /// As [`Self::new`].
    pub fn trusting(
        base_url: &str,
        timeout: Duration,
        extra_roots: &[CertificateDer<'static>],
    ) -> Result<Self, TransportError> {
        let base = url::Url::parse(base_url).map_err(|error| {
            TransportError::new(format!("the cloud base URL is unparseable: {error}"))
        })?;
        Ok(Self {
            connection: CloudConnection::trusting(&base, extra_roots)?,
            timeout,
        })
    }
}

impl HttpTransport for TlsHttpTransport {
    async fn post_json(&self, path: &str, body: Vec<u8>) -> Result<HttpResponse, TransportError> {
        self.post_bytes(path, "application/json", body).await
    }

    async fn post_bytes(
        &self,
        path: &str,
        content_type: &str,
        body: Vec<u8>,
    ) -> Result<HttpResponse, TransportError> {
        // A black-hole cloud must not wedge the caller: all of it is bounded, and a timeout is an
        // ordinary transport failure the caller maps to `unavailable`.
        let request = CloudRequest {
            method: hyper::Method::POST,
            path,
            bearer: None,
            content_type,
            body,
            again: Again::Never,
            answer_limit: ANSWER_LIMIT,
        };
        self.connection.send(&request, self.timeout).await
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CONNECT_FAILED, NO_ADDRESSES, RESOLVE_FAILED, TIMED_OUT, TLS_HANDSHAKE_FAILED,
        TlsHttpTransport, TransportError, Unreached, unreached,
    };
    use core::time::Duration;

    #[test]
    fn a_plain_http_base_is_rejected() {
        let built = TlsHttpTransport::new("http://cloud.example.com", Duration::from_secs(5));
        assert!(built.is_err(), "the cloud base URL must be https");
    }

    #[test]
    fn an_unparseable_base_is_rejected() {
        let built = TlsHttpTransport::new("not a url", Duration::from_secs(5));
        assert!(built.is_err(), "a garbage base URL is a construction error");
    }

    #[test]
    fn a_failure_that_never_reached_the_cloud_says_why() {
        let untrusted = TransportError::new(format!(
            "{TLS_HANDSHAKE_FAILED}: invalid peer certificate: UnknownIssuer"
        ));
        assert_eq!(
            unreached(&untrusted.to_string()),
            Some(Unreached::Untrusted)
        );
        for words in [RESOLVE_FAILED, CONNECT_FAILED, NO_ADDRESSES, TIMED_OUT] {
            assert_eq!(unreached(words), Some(Unreached::Unreachable), "{words}");
        }
        assert_eq!(unreached("the cloud answered 503"), None);
    }

    #[test]
    fn a_valid_https_base_builds() {
        let built = TlsHttpTransport::new("https://cloud.example.com", Duration::from_secs(5));
        assert!(built.is_ok(), "a well-formed https base builds");
    }
}
