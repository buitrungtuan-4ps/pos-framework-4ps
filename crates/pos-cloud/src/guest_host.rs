// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The guest page on a host of its own
//! ([ADR-0283](../../../docs/adr/0283-the-guest-page-gets-its-own-host-a-kiosk-is-locked-to-its-address-and-vendor-webhooks-are-limited-after-the-signature.md)
//! decision 1, security finding G1).
//!
//! The guest page `/qr/` is a page any stranger can open. On the console's host, a script-injection
//! bug in it would run on the console's origin. With `guest_host` set in `cloud.toml`, this layer
//! splits the two by the request's `Host`:
//!
//! - **On the guest host** only `/qr` and `/qr/*` (the page and its assets), `/v1/qr/*` (its API)
//!   and `/health` are served. Everything else is `404`, so the console and its API do not exist
//!   there.
//! - **On any other host** `GET /qr/…` answers `308` to the same path on the guest host. A browser
//!   carries the URL fragment, where the table token lives, across the redirect, so table codes
//!   already printed with the console's address keep working. `/v1/qr/*` is `404` there.
//! - **A console write from the guest origin is refused.** The console's cookie is host-only
//!   (`__Host-`), so the guest host never receives it. But the two hosts are usually one *site*, so
//!   `SameSite=Strict` would still let a script on the guest host send a body-less `POST` to the
//!   console with the cookie. A `/admin` request other than `GET`, `HEAD` or `OPTIONS` whose
//!   `Origin` is the guest origin is refused `403`.
//!
//! Without `guest_host` the layer is not installed and nothing changes.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::header::{HOST, LOCATION, ORIGIN};
use axum::http::{HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use pos_cloud_api::response::api_error;
use pos_proto::ErrorStatus;

/// The guest page's own host, as `cloud.toml`'s `guest_host` names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestHost {
    /// The host in lower case, with its port if one was named.
    host: String,
    /// `https://<host>`, the guest page's origin.
    origin: String,
}

impl GuestHost {
    /// Reads a `guest_host` value: a DNS name, optionally with `:port`, with no scheme, path or
    /// whitespace.
    ///
    /// # Errors
    ///
    /// A message naming what is wrong with the value.
    pub fn parse(value: &str) -> Result<Self, String> {
        let host = value.trim().to_ascii_lowercase();
        let (name, port) = match host.rsplit_once(':') {
            Some((name, port)) => (name, Some(port)),
            None => (host.as_str(), None),
        };
        let name_ok = !name.is_empty()
            && name.len() <= 253
            && name.contains('.')
            && name.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            });
        let port_ok = port.is_none_or(|port| port.parse::<u16>().is_ok_and(|port| port > 0));
        if !name_ok || !port_ok {
            return Err(format!(
                "guest_host `{value}` is not a host name: write the guest page's own DNS name, \
                 such as `order.example.com`, with no scheme or path"
            ));
        }
        Ok(Self {
            origin: format!("https://{host}"),
            host,
        })
    }

    /// The guest page's origin, `https://<host>`, which the console prints table codes with.
    #[must_use]
    pub fn origin(&self) -> &str {
        &self.origin
    }

    /// Whether a request's `Host` is this host. A `Host` with a port matches a `guest_host` named
    /// without one, because the proxy in front may pass its listening port along.
    fn is(&self, request_host: &str) -> bool {
        let request_host = request_host.trim().to_ascii_lowercase();
        if request_host == self.host {
            return true;
        }
        !self.host.contains(':')
            && request_host
                .rsplit_once(':')
                .is_some_and(|(name, _port)| name == self.host)
    }
}

/// Puts [`split_by_host`] over `service` when the deployment names a guest host; returns it as it
/// is otherwise.
///
/// The binary applies it outside the front door and the throttle, so a request on the guest host
/// never reaches a console route, a cell redirect or a console budget, and inside the security
/// headers, so its own `404`, `403` and `308` carry them too.
pub fn layer(service: axum::Router, guest: Option<GuestHost>) -> axum::Router {
    match guest {
        Some(guest) => {
            tracing::info!(
                origin = guest.origin(),
                "the guest page is served on its own host"
            );
            service.layer(axum::middleware::from_fn_with_state(
                Arc::new(guest),
                split_by_host,
            ))
        }
        None => service,
    }
}

/// Whether `path` is the guest page or one of its assets.
fn is_page(path: &str) -> bool {
    path == "/qr" || path.starts_with("/qr/")
}

/// Whether `path` is the guest page's API.
fn is_guest_api(path: &str) -> bool {
    path.starts_with("/v1/qr/")
}

/// Splits the guest page from the console by host (see the module docs).
pub async fn split_by_host(
    State(guest): State<Arc<GuestHost>>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    let on_guest_host = request
        .headers()
        .get(HOST)
        .and_then(|value| value.to_str().ok())
        .or_else(|| {
            request
                .uri()
                .authority()
                .map(axum::http::uri::Authority::as_str)
        })
        .is_some_and(|host| guest.is(host));
    if on_guest_host {
        if is_page(path) || is_guest_api(path) || path == "/health" {
            return next.run(request).await;
        }
        return api_error(ErrorStatus::NotFound, "not found");
    }
    if is_page(path) {
        let reads = matches!(*request.method(), Method::GET | Method::HEAD);
        let target = request
            .uri()
            .path_and_query()
            .map_or(path, |path_and_query| path_and_query.as_str());
        return match HeaderValue::from_str(&format!("{}{target}", guest.origin)) {
            Ok(location) if reads => {
                (StatusCode::PERMANENT_REDIRECT, [(LOCATION, location)]).into_response()
            }
            _ => api_error(ErrorStatus::NotFound, "not found"),
        };
    }
    if is_guest_api(path) {
        return api_error(ErrorStatus::NotFound, "not found");
    }
    let writes = !matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    );
    let from_guest = request
        .headers()
        .get(ORIGIN)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|origin| origin.eq_ignore_ascii_case(&guest.origin));
    if writes && from_guest && path.starts_with("/admin") {
        tracing::warn!("a console write from the guest page's origin was refused");
        return api_error(
            ErrorStatus::PermissionDenied,
            "the console does not take writes from the guest page's origin",
        );
    }
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::Router;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use axum::routing::{get, post};
    use tower::ServiceExt as _;

    use super::{GuestHost, split_by_host};

    fn app() -> Router {
        let guest = Arc::new(GuestHost::parse("order.example.com").expect("a host"));
        Router::new()
            .route("/qr/", get(|| async { "page" }))
            .route("/qr/app.js", get(|| async { "script" }))
            .route("/v1/qr/menu", get(|| async { "menu" }))
            .route("/health", get(|| async { "ok" }))
            .route("/admin/stores", get(|| async { "stores" }))
            .route("/admin/sessions/revoke", post(|| async { "revoked" }))
            .route("/", get(|| async { "console" }))
            .layer(axum::middleware::from_fn_with_state(guest, split_by_host))
    }

    async fn send(
        method: &str,
        host: &str,
        uri: &str,
        origin: Option<&str>,
    ) -> (StatusCode, Option<String>) {
        let mut request = Request::builder()
            .method(method)
            .uri(uri)
            .header("host", host);
        if let Some(origin) = origin {
            request = request.header("origin", origin);
        }
        let response = app()
            .oneshot(request.body(Body::empty()).expect("a request"))
            .await
            .expect("routed");
        let location = response
            .headers()
            .get("location")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        (response.status(), location)
    }

    #[test]
    fn a_guest_host_is_a_bare_host_name() {
        assert!(GuestHost::parse("order.example.com").is_ok());
        assert!(GuestHost::parse("Order.Example.com:8443").is_ok());
        assert_eq!(
            GuestHost::parse("ORDER.example.com")
                .expect("a host")
                .origin(),
            "https://order.example.com"
        );
        for bad in [
            "",
            "https://order.example.com",
            "order.example.com/qr",
            "order",
            "order .example.com",
            "-order.example.com",
            "order.example.com:0",
            "order.example.com:http",
        ] {
            assert!(GuestHost::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[tokio::test]
    async fn the_guest_host_serves_only_the_guest_page() {
        for uri in ["/qr/", "/qr/app.js", "/v1/qr/menu", "/health"] {
            assert_eq!(
                send("GET", "order.example.com", uri, None).await.0,
                StatusCode::OK,
                "{uri}"
            );
        }
        for uri in ["/", "/admin/stores"] {
            assert_eq!(
                send("GET", "order.example.com", uri, None).await.0,
                StatusCode::NOT_FOUND,
                "{uri} does not exist on the guest host"
            );
        }
        assert_eq!(
            send("GET", "order.example.com:443", "/qr/", None).await.0,
            StatusCode::OK,
            "the proxy's port does not hide the guest host"
        );
    }

    #[tokio::test]
    async fn the_console_host_sends_the_guest_page_to_its_own_host() {
        let (status, location) = send("GET", "cloud.example.com", "/qr/?lang=vi", None).await;
        assert_eq!(status, StatusCode::PERMANENT_REDIRECT);
        assert_eq!(
            location.as_deref(),
            Some("https://order.example.com/qr/?lang=vi"),
            "same path and query; the browser keeps the fragment"
        );
        assert_eq!(
            send("GET", "cloud.example.com", "/v1/qr/menu", None)
                .await
                .0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            send("GET", "cloud.example.com", "/admin/stores", None)
                .await
                .0,
            StatusCode::OK
        );
    }

    #[tokio::test]
    async fn a_console_write_from_the_guest_origin_is_refused() {
        let guest = Some("https://order.example.com");
        assert_eq!(
            send("POST", "cloud.example.com", "/admin/sessions/revoke", guest)
                .await
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            send(
                "POST",
                "cloud.example.com",
                "/admin/sessions/revoke",
                Some("https://cloud.example.com")
            )
            .await
            .0,
            StatusCode::OK,
            "the console's own origin writes as before"
        );
        assert_eq!(
            send("GET", "cloud.example.com", "/admin/stores", guest)
                .await
                .0,
            StatusCode::OK,
            "a read is not refused; the browser keeps its answer from the guest origin"
        );
    }
}
