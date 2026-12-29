// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Serving the operator UI.
//!
//! By default the `ui/dist` build is compiled into the binary with `rust-embed`, so the store is one
//! static file ([ADR-0018](../../../../docs/adr/0018-http-websocket-stack.md),
//! [ADR-0002](../../../../docs/adr/0002-one-binary-per-tier.md)). Under the `dev-ui` feature the same
//! paths are read from disk instead, so a UI change is a browser refresh rather than a Rust rebuild.

use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};

#[cfg(not(feature = "dev-ui"))]
use super::revalidate::hex_etag;
use super::revalidate::none_match;
#[cfg(not(feature = "dev-ui"))]
use rust_embed::RustEmbed;

/// The embedded UI. `debug-embed` (see `Cargo.toml`) makes this embed in every profile, so the tests
/// exercise the shipped serving path. Under `dev-ui` the assets are read from disk instead, so this
/// is not compiled.
#[cfg(not(feature = "dev-ui"))]
#[derive(RustEmbed)]
#[folder = "../../ui/dist"]
struct Assets;

/// Serves a UI asset, falling back to `index.html`.
///
/// An unknown path is not a 404: it is a client-routed path the single-page app will resolve, so it
/// receives `index.html`. A `404` is reserved for the genuinely empty case — no UI is embedded at
/// all, which only happens if the build is misconfigured.
pub(crate) async fn serve(uri: Uri, headers: HeaderMap) -> Response {
    let mut requested = uri.path().trim_start_matches('/');
    // A path escaping the UI root can only be a probe; treat it as a client route.
    if requested.is_empty() || requested.contains("..") {
        requested = "index.html";
    }
    if let Some(asset) = asset_at(requested) {
        return respond(requested, asset, &headers);
    }
    if let Some(asset) = asset_at("index.html") {
        return respond("index.html", asset, &headers);
    }
    (StatusCode::NOT_FOUND, "no UI is embedded in this build").into_response()
}

/// How long a hashed asset may be held. One year, the maximum the specification gives meaning to.
const IMMUTABLE: &str = "public, max-age=31536000, immutable";

/// Held, but revalidated on every use. Not `no-store`: the point is that the answer to the
/// revalidation is a `304` carrying no body at all.
const REVALIDATE: &str = "no-cache";

/// A UI asset and, where the build computed one, the hash that identifies its contents.
struct Asset {
    bytes: Vec<u8>,
    /// `rust-embed` hashes every file at build time, so this costs nothing at run time. `None`
    /// under `dev-ui`, where the assets come off disk and the whole point is not to cache them.
    etag: Option<String>,
}

/// Whether a path may be cached forever.
///
/// Vite writes content-hashed filenames under `assets/` — `index-BM0Q6qvm.js` — precisely so they
/// can be. A new build is a new name, so `immutable` can never serve a stale one. Everything else,
/// `index.html` above all, must revalidate: it is the file that names the hashed ones, and pinning
/// it for a year would pin the release with it.
fn cache_control(path: &str) -> &'static str {
    if path.starts_with("assets/") {
        IMMUTABLE
    } else {
        REVALIDATE
    }
}

/// Builds a response with the right content type and security headers. The MIME comes from the extension
/// via [`mime_for`], which returns a `&'static str`, so the header value is infallible.
fn respond(path: &str, asset: Asset, request: &HeaderMap) -> Response {
    let caching = cache_control(path);
    // A revalidation the client already holds the answer to. Answering it with the body again is
    // the whole cost this exists to remove: over shop Wi-Fi to a tablet, the bundle is the largest
    // thing a reload asks for, and a till reloads often.
    if let Some(etag) = asset.etag.as_deref()
        && none_match(request, etag)
    {
        return (
            StatusCode::NOT_MODIFIED,
            [
                (header::ETAG, HeaderValue::from_str(etag).unwrap_or(EMPTY)),
                (header::CACHE_CONTROL, HeaderValue::from_static(caching)),
                // What the 200 would have said (RFC 9110 §15.4.5). The compression layer adds it
                // only to a body it compressed, and a 304 has none.
                (header::VARY, HeaderValue::from_static(VARY)),
                (header::CONTENT_SECURITY_POLICY, page_policy(request)),
            ],
        )
            .into_response();
    }
    let etag = asset
        .etag
        .as_deref()
        .and_then(|etag| HeaderValue::from_str(etag).ok())
        .unwrap_or(EMPTY);
    (
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static(mime_for(path)),
            ),
            (
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
            (header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY")),
            // Security: Prevent sensitive referrer information (e.g. internal routes or parameters)
            // from leaking to external origins when external resources or links are loaded from the UI.
            (
                header::REFERRER_POLICY,
                HeaderValue::from_static("no-referrer"),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static(caching)),
            (header::CONTENT_SECURITY_POLICY, page_policy(request)),
            (header::ETAG, etag),
            // Set here as well as by the compression layer, which leaves it off a body under its
            // size floor: a cache must not answer a gzip client from a plain copy, or the reverse.
            (header::VARY, HeaderValue::from_static(VARY)),
        ],
        asset.bytes,
    )
        .into_response()
}

/// What a till page may load, run, frame and connect to: its own edge and nothing else.
///
/// - **Load and run.** Scripts, styles, fonts and images come from this edge's `/assets`; nothing inline
///   runs. `'wasm-unsafe-eval'` lets the rules module be compiled and allows no `eval`. The page has
///   no plug-in, no `<base>`, and is framed by nobody; a form may be sent only here.
/// - **Connect** ([ADR-0198](../../../../docs/adr/0198-a-store-reaches-the-internet-only-through-the-cloud.md)
///   decision 1): an external call goes through the edge to the cloud, never from the browser.
///   `'self'` is the edge: every `fetch` is root-relative and `/ws` derives from the same origin. The
///   same host is also named for `ws:` and `wss:`, because older Safari, which tablets run, does not
///   let `'self'` cover a websocket. The host is the request's `Host`, used only when it is a plain
///   `host[:port]`; anything else leaves `'self'` alone.
///
/// `connect-src` stays last: `store_lan::http_side` adds the store's HTTPS origin to its end.
fn page_policy(request: &HeaderMap) -> HeaderValue {
    let host = request
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .filter(|host| {
            !host.is_empty()
                && host.len() <= 255
                && host
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b".-:[]".contains(&byte))
        });
    host.and_then(|host| {
        HeaderValue::from_str(&format!("{PAGE_POLICY} ws://{host} wss://{host}")).ok()
    })
    .unwrap_or(HeaderValue::from_static(PAGE_POLICY))
}

/// The policy when the request names no usable host.
const PAGE_POLICY: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; \
     object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'; \
     connect-src 'self'";

/// The one request header an asset's bytes vary on: the compression layer answers the same path
/// gzip or plain, by what the client accepts.
const VARY: &str = "accept-encoding";

/// A placeholder for an asset with no hash (`dev-ui`). An empty `ETag` is never sent as a validator
/// by a client, so it cannot match anything, and `none_match` is never reached without one.
const EMPTY: HeaderValue = HeaderValue::from_static("");

/// The bytes of a UI asset, from the binary or (under `dev-ui`) from disk. `None` if absent.
#[cfg(not(feature = "dev-ui"))]
fn asset_at(path: &str) -> Option<Asset> {
    Assets::get(path).map(|file| Asset {
        etag: Some(hex_etag(file.metadata.sha256_hash())),
        bytes: file.data.into_owned(),
    })
}

/// The bytes of a UI asset read from `ui/dist` on disk, for `dev-ui`. `None` if absent.
#[cfg(feature = "dev-ui")]
fn asset_at(path: &str) -> Option<Asset> {
    // `..` is already stripped by `serve`, so joining `path` stays under the UI root.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/dist");
    std::fs::read(root.join(path)).ok().map(|bytes| Asset {
        bytes,
        // No hash off disk, and none wanted: `dev-ui` exists so a UI change is a browser refresh.
        etag: None,
    })
}

/// The content type for a UI asset, by extension. A closed set: these are the only kinds a built
/// SolidJS app emits, and an unknown extension gets the safe binary default.
fn mime_for(path: &str) -> &'static str {
    match path.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json" | "map") => "application/json",
        Some("wasm") => "application/wasm",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Asset, IMMUTABLE, PAGE_POLICY, REVALIDATE, cache_control, mime_for, none_match, respond,
    };
    use axum::http::{HeaderMap, HeaderValue, StatusCode, header};

    #[cfg(not(feature = "dev-ui"))]
    #[test]
    fn the_tag_is_weak_because_one_path_has_two_encodings() {
        assert!(super::hex_etag([7; 32]).starts_with("W/\""));
    }

    #[test]
    fn every_answer_says_it_varies_on_accept_encoding() {
        let asset = || Asset {
            etag: Some("W/\"abc123\"".to_owned()),
            bytes: b"<html></html>".to_vec(),
        };
        let full = respond("index.html", asset(), &HeaderMap::new());
        assert_eq!(full.status(), StatusCode::OK);
        assert_eq!(full.headers()[header::VARY], "accept-encoding");

        // The 304 too, which the compression layer never marks: it has no body to compress.
        let revalidated = respond("index.html", asset(), &with_if_none_match("W/\"abc123\""));
        assert_eq!(revalidated.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(revalidated.headers()[header::VARY], "accept-encoding");
        assert_eq!(revalidated.headers()[header::ETAG], "W/\"abc123\"");
    }

    /// ADR-0198 decision 1: the till may connect to its edge alone, on the full answer and the 304.
    #[test]
    fn the_till_may_connect_to_its_edge_and_nowhere_else() {
        let asset = || Asset {
            etag: Some("W/\"abc123\"".to_owned()),
            bytes: b"<html></html>".to_vec(),
        };
        let mut request = HeaderMap::new();
        request.insert(header::HOST, HeaderValue::from_static("192.168.1.20:8080"));
        let full = respond("index.html", asset(), &request);
        assert_eq!(
            full.headers()[header::CONTENT_SECURITY_POLICY],
            format!("{PAGE_POLICY} ws://192.168.1.20:8080 wss://192.168.1.20:8080").as_str()
        );
        request.insert(
            header::IF_NONE_MATCH,
            HeaderValue::from_static("W/\"abc123\""),
        );
        let revalidated = respond("index.html", asset(), &request);
        assert_eq!(revalidated.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(
            revalidated.headers()[header::CONTENT_SECURITY_POLICY],
            full.headers()[header::CONTENT_SECURITY_POLICY]
        );

        // A host that is not a plain host[:port] names nothing beyond 'self'.
        for hostile in ["evil.example 'unsafe-inline'", "a;b", ""] {
            let mut odd = HeaderMap::new();
            odd.insert(
                header::HOST,
                HeaderValue::from_str(hostile).expect("a header value"),
            );
            assert_eq!(
                respond("index.html", asset(), &odd).headers()[header::CONTENT_SECURITY_POLICY],
                PAGE_POLICY,
                "{hostile:?}"
            );
        }
        assert_eq!(
            respond("index.html", asset(), &HeaderMap::new()).headers()
                [header::CONTENT_SECURITY_POLICY],
            PAGE_POLICY
        );
    }

    /// Every kind of content the console's page is held on, the till's is too, and nothing inline or
    /// from elsewhere runs.
    #[test]
    fn the_till_page_runs_only_what_its_edge_serves() {
        let answer = respond(
            "index.html",
            Asset {
                etag: None,
                bytes: Vec::new(),
            },
            &HeaderMap::new(),
        );
        let policy = answer.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .expect("text")
            .to_owned();
        let directives: Vec<&str> = policy.split(';').map(str::trim).collect();
        for held in [
            "default-src 'self'",
            "script-src 'self' 'wasm-unsafe-eval'",
            "style-src 'self'",
            "object-src 'none'",
            "base-uri 'none'",
            "form-action 'self'",
            "frame-ancestors 'none'",
        ] {
            assert!(directives.contains(&held), "{held} in {policy}");
        }
        assert!(!policy.contains("unsafe-inline") && !policy.contains("'unsafe-eval'"));
    }

    #[test]
    fn a_content_hashed_asset_may_be_held_forever_and_index_may_not() {
        // Vite writes the hash into the name, so a new build is a new path and `immutable` can
        // never serve a stale one.
        assert_eq!(cache_control("assets/index-BM0Q6qvm.js"), IMMUTABLE);
        assert_eq!(cache_control("assets/index-By4X-Wi7.css"), IMMUTABLE);
        // `index.html` names those hashed files. Pinning it for a year pins the release with it,
        // and the till never learns an update shipped.
        assert_eq!(cache_control("index.html"), REVALIDATE);
        // Anything the build drops at the root is unhashed too, so it revalidates.
        assert_eq!(cache_control("favicon.ico"), REVALIDATE);
    }

    fn with_if_none_match(value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::IF_NONE_MATCH,
            HeaderValue::from_str(value).expect("a valid header value"),
        );
        headers
    }

    #[test]
    fn a_client_that_already_holds_the_asset_is_recognised() {
        let etag = "\"abc123\"";
        assert!(none_match(&with_if_none_match(etag), etag));
        // A client may offer several, and the match may be any of them.
        assert!(none_match(
            &with_if_none_match("\"other\", \"abc123\""),
            etag
        ));
        // `*` means "anything you have".
        assert!(none_match(&with_if_none_match("*"), etag));
    }

    #[test]
    fn validators_compare_weakly() {
        let ours = "W/\"abc123\"";
        assert!(none_match(&with_if_none_match(ours), ours));
        // The strong tag an older edge sent still revalidates, so an upgrade does not make every
        // tablet download the bundle again.
        assert!(none_match(&with_if_none_match("\"abc123\""), ours));
        assert!(!none_match(&with_if_none_match("W/\"stale\""), ours));
    }

    #[test]
    fn a_stale_or_absent_validator_is_not_a_match() {
        let etag = "\"abc123\"";
        assert!(!none_match(&with_if_none_match("\"stale\""), etag));
        assert!(!none_match(&HeaderMap::new(), etag));
        // A prefix is not a match: the comparison is on the whole opaque value.
        assert!(!none_match(&with_if_none_match("\"abc\""), etag));
    }

    #[test]
    fn known_extensions_map_to_web_mime_types() {
        assert_eq!(mime_for("index.html"), "text/html; charset=utf-8");
        assert_eq!(mime_for("app.js"), "text/javascript; charset=utf-8");
        assert_eq!(mime_for("style.css"), "text/css; charset=utf-8");
        assert_eq!(mime_for("logo.svg"), "image/svg+xml");
    }

    #[test]
    fn an_unknown_extension_is_a_safe_binary_default() {
        assert_eq!(mime_for("mystery.xyz"), "application/octet-stream");
        assert_eq!(mime_for("noextension"), "application/octet-stream");
    }
}
