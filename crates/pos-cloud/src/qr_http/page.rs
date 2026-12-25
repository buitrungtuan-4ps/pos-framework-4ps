// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The guest page at `/qr/`
//! ([ADR-0224](../../../../docs/adr/0224-self-order-is-a-guest-page-and-a-kiosk.md) decision 2).
//!
//! A small front end in the repository's `guest/`, compiled into the binary and served as it is: an
//! HTML shell, one script, one stylesheet and its English, Vietnamese and Japanese strings. It reads the menu
//! from `GET /v1/qr/menu` and sends through `POST /v1/qr/orders`, with the table's token from the
//! address's fragment, which no request carries. It asks for nothing personal.
//!
//! Every answer carries a content security policy that allows only this origin's own script,
//! style and requests, and no framing, and a referrer policy that sends nothing on, so the page
//! runs no script but its own. Its security review is phase 9's.
//!
//! Each file carries a strong `ETag` over its compiled bytes and `Cache-Control: no-cache`, so a
//! browser keeps it, asks again, and a repeat scan costs a `304` per file
//! ([ADR-0316](../../../../docs/adr/0316-the-guest-menu-knows-what-the-till-ran-out-of-and-is-revalidated-not-rebuilt.md)
//! decision 6).

use std::sync::OnceLock;

use axum::Router;
use axum::extract::Path;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

use super::cache::{entity_tag, still_fresh};

/// The page's files, compiled in.
const INDEX: &str = include_str!("../../../../guest/index.html");
const SCRIPT: &str = include_str!("../../../../guest/app.js");
const STYLE: &str = include_str!("../../../../guest/style.css");
const STRINGS_EN: &str = include_str!("../../../../guest/i18n/en.json");
const STRINGS_VI: &str = include_str!("../../../../guest/i18n/vi.json");
const STRINGS_JA: &str = include_str!("../../../../guest/i18n/ja.json");

/// What the page may load and where it may send: its own origin, and nothing else.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; \
                      img-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// The page's routes.
pub(super) fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(
            "/qr/",
            get(|headers: HeaderMap| async move { file(&headers, &PAGE[0]) }),
        )
        .route(
            "/qr/app.js",
            get(|headers: HeaderMap| async move { file(&headers, &PAGE[1]) }),
        )
        .route(
            "/qr/style.css",
            get(|headers: HeaderMap| async move { file(&headers, &PAGE[2]) }),
        )
        .route("/qr/i18n/{file}", get(strings))
}

/// One compiled file: its type, its bytes, and its tag, computed on first use.
struct PageFile {
    content_type: &'static str,
    body: &'static str,
    tag: OnceLock<String>,
}

impl PageFile {
    const fn new(content_type: &'static str, body: &'static str) -> Self {
        Self {
            content_type,
            body,
            tag: OnceLock::new(),
        }
    }

    fn tag(&self) -> &str {
        self.tag.get_or_init(|| entity_tag(self.body.as_bytes()))
    }
}

/// The shell, the script, the stylesheet, then the strings in English, Vietnamese and Japanese.
static PAGE: [PageFile; 6] = [
    PageFile::new("text/html; charset=utf-8", INDEX),
    PageFile::new("text/javascript; charset=utf-8", SCRIPT),
    PageFile::new("text/css; charset=utf-8", STYLE),
    PageFile::new("application/json", STRINGS_EN),
    PageFile::new("application/json", STRINGS_VI),
    PageFile::new("application/json", STRINGS_JA),
];

/// `GET /qr/i18n/{file}`: `en.json`, `vi.json` or `ja.json`, and nothing else.
async fn strings(headers: HeaderMap, Path(name): Path<String>) -> Response {
    match name.as_str() {
        "en.json" => file(&headers, &PAGE[3]),
        "vi.json" => file(&headers, &PAGE[4]),
        "ja.json" => file(&headers, &PAGE[5]),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

/// One of the page's files, with the headers every one of them carries: `304` with no body when
/// the browser already holds these bytes.
fn file(request: &HeaderMap, page: &PageFile) -> Response {
    let tag = page.tag();
    let body = if still_fresh(request, tag) {
        None
    } else {
        Some(page.body)
    };
    let status = if body.is_some() {
        StatusCode::OK
    } else {
        StatusCode::NOT_MODIFIED
    };
    let mut response = (
        status,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static(page.content_type),
            ),
            (
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_static(POLICY),
            ),
            (
                header::REFERRER_POLICY,
                HeaderValue::from_static("no-referrer"),
            ),
            (
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
            (header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY")),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-cache")),
        ],
        body.unwrap_or_default(),
    )
        .into_response();
    if let Ok(tag) = HeaderValue::from_str(tag) {
        response.headers_mut().insert(header::ETAG, tag);
    }
    response
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{SCRIPT, STRINGS_EN, STRINGS_JA, STRINGS_VI};

    fn catalogue(text: &str) -> BTreeMap<String, String> {
        serde_json::from_str(text).expect("a string catalogue is a flat JSON object")
    }

    #[test]
    fn every_language_has_every_string() {
        let en = catalogue(STRINGS_EN);
        for other in [STRINGS_VI, STRINGS_JA] {
            let other = catalogue(other);
            assert_eq!(
                en.keys().collect::<Vec<_>>(),
                other.keys().collect::<Vec<_>>()
            );
            assert!(other.values().all(|text| !text.trim().is_empty()));
        }
    }

    #[test]
    fn every_key_the_page_names_is_in_its_strings() {
        let en = catalogue(STRINGS_EN);
        let mut named = 0;
        for piece in SCRIPT.split("\"guest.").skip(1) {
            let key = format!(
                "guest.{}",
                piece.split('"').next().expect("a key ends at a quote")
            );
            assert!(en.contains_key(&key), "{key}");
            named += 1;
        }
        assert!(named > 10, "the page names its strings");
        for key in en.keys() {
            assert!(
                SCRIPT.contains(&format!("\"{key}\"")),
                "{key} is never shown"
            );
        }
    }

    #[test]
    fn the_page_builds_nothing_from_markup() {
        for forbidden in [
            "innerHTML",
            "outerHTML",
            "insertAdjacentHTML",
            "eval(",
            "document.write",
        ] {
            assert!(!SCRIPT.contains(forbidden), "{forbidden}");
        }
    }
}
