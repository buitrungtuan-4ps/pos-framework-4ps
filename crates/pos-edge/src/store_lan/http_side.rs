// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What the store server's HTTP port does once HTTPS is served
//! ([ADR-0281](../../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)
//! decisions 3 to 5).
//!
//! - **`OFFERED`**: everything, as before, and each page names the HTTPS origin in its
//!   `connect-src`, so the till can probe it before it moves.
//! - **`REQUIRED`**, while the HTTPS port is actually open: only the health check, the pairing and
//!   activation routes, the root download and the till's own files (which carry no secret, and
//!   which a device that does not trust the root yet needs to reach the trust step). Every other
//!   request, every other `/api/*` route and every WebSocket, is answered `308` to the same path on
//!   HTTPS, with `STORE_LAN_HTTPS_REQUIRED` for a client that does not follow redirects.
//!
//! `REQUIRED` with no HTTPS port open (no intermediate yet, or no leaf) narrows nothing: selling
//! never waits for a certificate.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use pos_proto::store_lan::StoreLanTlsMode;

use super::serve::StoreLanStatus;
use crate::http::ERROR_REASON_HEADER;

/// Whether `REQUIRED` still lets `method path` through over HTTP.
#[must_use]
pub fn allowed_over_http(method: &Method, path: &str, upgrade: bool) -> bool {
    let read = method == Method::GET || method == Method::HEAD;
    match path {
        "/healthz" | "/api/pair/ca" | "/api/activation" => read,
        "/api/pair" | "/api/activate" => method == Method::POST,
        _ => read && !upgrade && !path.starts_with("/api/") && path != "/ws",
    }
}

/// The host a request named, without its port: the part a redirect and a CSP keep.
fn host_of(headers: &HeaderMap) -> Option<String> {
    let host = headers.get(header::HOST)?.to_str().ok()?;
    let bare = if let Some(rest) = host.strip_prefix('[') {
        format!("[{}]", rest.split(']').next()?)
    } else {
        host.split(':').next()?.to_owned()
    };
    (!bare.is_empty()
        && bare.len() <= 255
        && bare
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".-:[]".contains(&byte)))
    .then_some(bare)
}

/// The HTTP port's layer: narrows it under `REQUIRED`, and names the HTTPS origin in a page's
/// `connect-src` while HTTPS is served.
pub async fn http_port_layer(
    State(status): State<Arc<StoreLanStatus>>,
    request: Request,
    next: Next,
) -> Response {
    let https_port = status.https_port();
    let host = host_of(request.headers());
    if let (Some(port), StoreLanTlsMode::Required) = (https_port, status.mode()) {
        let upgrade = request.headers().contains_key(header::UPGRADE);
        if !allowed_over_http(request.method(), request.uri().path(), upgrade) {
            let path = request
                .uri()
                .path_and_query()
                .map_or("/", |path| path.as_str());
            let location = host.as_ref().and_then(|host| {
                HeaderValue::from_str(&format!("https://{host}:{port}{path}")).ok()
            });
            let mut response = (
                StatusCode::PERMANENT_REDIRECT,
                [(
                    ERROR_REASON_HEADER,
                    HeaderValue::from_static("STORE_LAN_HTTPS_REQUIRED"),
                )],
                "this store serves its devices over HTTPS only: trust the store, then use HTTPS",
            )
                .into_response();
            if let Some(location) = location {
                response.headers_mut().insert(header::LOCATION, location);
            }
            return response;
        }
    }
    let mut response = next.run(request).await;
    if let (Some(port), Some(host)) = (https_port, host) {
        widen_connect_src(response.headers_mut(), &host, port);
    }
    response
}

/// Adds the HTTPS origin on `host:port` to the `connect-src` that ends the policy the response already
/// carries.
fn widen_connect_src(headers: &mut HeaderMap, host: &str, port: u16) {
    let Some(policy) = headers
        .get(header::CONTENT_SECURITY_POLICY)
        .and_then(|value| value.to_str().ok())
        .filter(|policy| {
            let last = policy.rsplit(';').next().unwrap_or_default();
            last.trim_start().starts_with("connect-src")
        })
    else {
        return;
    };
    if let Ok(widened) = HeaderValue::from_str(&format!(
        "{policy} https://{host}:{port} wss://{host}:{port}"
    )) {
        headers.insert(header::CONTENT_SECURITY_POLICY, widened);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn required_keeps_pairing_the_root_and_the_tills_files_on_http() {
        for (method, path, upgrade, allowed) in [
            (Method::GET, "/healthz", false, true),
            (Method::GET, "/api/pair/ca", false, true),
            (Method::POST, "/api/pair", false, true),
            (Method::GET, "/api/activation", false, true),
            (Method::POST, "/api/activate", false, true),
            (Method::GET, "/", false, true),
            (Method::GET, "/pair", false, true),
            (Method::GET, "/assets/index-abc.js", false, true),
            (Method::GET, "/ws", true, false),
            (Method::GET, "/api/floor", false, false),
            (Method::POST, "/api/auth/sign-in", false, false),
            (Method::POST, "/api/pair/codes", false, false),
            (Method::GET, "/api/pair/devices", false, false),
            (Method::POST, "/pair", false, false),
        ] {
            assert_eq!(
                allowed_over_http(&method, path, upgrade),
                allowed,
                "{method} {path}"
            );
        }
    }

    #[test]
    fn the_host_keeps_its_name_and_drops_its_port() {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, HeaderValue::from_static("192.168.1.20:8787"));
        assert_eq!(host_of(&headers).as_deref(), Some("192.168.1.20"));
        headers.insert(header::HOST, HeaderValue::from_static("[fd00::5]:8787"));
        assert_eq!(host_of(&headers).as_deref(), Some("[fd00::5]"));
        headers.insert(header::HOST, HeaderValue::from_static("till pc"));
        assert_eq!(host_of(&headers), None);
    }

    #[test]
    fn the_https_origin_joins_connect_src() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(
                "script-src 'self'; connect-src 'self' ws://h:8787 wss://h:8787",
            ),
        );
        widen_connect_src(&mut headers, "h", 8443);
        assert_eq!(
            headers
                .get(header::CONTENT_SECURITY_POLICY)
                .and_then(|value| value.to_str().ok()),
            Some(
                "script-src 'self'; \
                 connect-src 'self' ws://h:8787 wss://h:8787 https://h:8443 wss://h:8443"
            )
        );
        // An origin is added to `connect-src` alone, never to what a page may run.
        let other = HeaderValue::from_static("connect-src 'self'; script-src 'self'");
        headers.insert(header::CONTENT_SECURITY_POLICY, other.clone());
        widen_connect_src(&mut headers, "h", 8443);
        assert_eq!(headers.get(header::CONTENT_SECURITY_POLICY), Some(&other));
    }
}
