// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Building a request the way a store, a partner or the console sends it, and reading the answer.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt as _;
use tower::ServiceExt as _;

use crate::{ADMIN_PASSWORD, admin_totp_code};

/// A GET request for `uri`, optionally carrying a `Bearer` token.
pub(crate) fn get(uri: &str, bearer: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder().uri(uri);
    if let Some(token) = bearer {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    builder.body(Body::empty()).expect("build the request")
}

/// A GET request for `uri` carrying `cookie` as the `Cookie` header.
pub(crate) fn get_with_cookie(uri: &str, cookie: &str) -> Request<Body> {
    Request::builder()
        .uri(uri)
        .header("cookie", cookie)
        .body(Body::empty())
        .expect("build the request")
}

/// A POST request for `uri` with a JSON body.
pub(crate) fn post_json(uri: &str, body: &serde_json::Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json")
        .body(Body::from(
            serde_json::to_vec(body).expect("serialise the body"),
        ))
        .expect("build the request")
}

/// A POST request for `uri` with a JSON body and a `Bearer` token — a store client call.
pub(crate) fn post_json_bearer(uri: &str, body: &serde_json::Value, token: &str) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from(
            serde_json::to_vec(body).expect("serialise the body"),
        ))
        .expect("build the request")
}

/// A PUT request for `uri` with a JSON body and no cookie — for the guard tests.
pub(crate) fn put_json(uri: &str, body: &serde_json::Value) -> Request<Body> {
    Request::builder()
        .method("PUT")
        .uri(uri)
        .header("content-type", "application/json")
        .body(Body::from(
            serde_json::to_vec(body).expect("serialise the body"),
        ))
        .expect("build the request")
}

/// The `name=value` pair from a `Set-Cookie` header value (its first `;`-separated segment).
pub(crate) fn cookie_pair(set_cookie: &str) -> &str {
    set_cookie.split(';').next().unwrap_or(set_cookie)
}

/// A POST request for `uri` with a JSON body and a `Cookie` header.
pub(crate) fn post_with_cookie(uri: &str, body: &serde_json::Value, cookie: &str) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json")
        .header("cookie", cookie)
        .body(Body::from(
            serde_json::to_vec(body).expect("serialise the body"),
        ))
        .expect("build the request")
}

/// A POST for `uri` with a JSON body, a `Cookie` header, and an `If-Match` naming a lease
/// generation — or `*` for a store that has never been issued one.
///
/// The lease bump is conditional (ADR-0110, ADR-0094), so a test that omits the header is testing
/// the refusal rather than the route.
pub(crate) fn bump_with_if_match(
    body: &serde_json::Value,
    cookie: &str,
    if_match: &str,
) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri("/admin/config/lease/bump")
        .header("content-type", "application/json")
        .header("cookie", cookie)
        .header("if-match", if_match)
        .body(Body::from(
            serde_json::to_vec(body).expect("serialise the body"),
        ))
        .expect("build the request")
}

/// A PUT request for `uri` with a JSON body and a `Cookie` header.
pub(crate) fn put_with_cookie(uri: &str, body: &serde_json::Value, cookie: &str) -> Request<Body> {
    Request::builder()
        .method("PUT")
        .uri(uri)
        .header("content-type", "application/json")
        .header("cookie", cookie)
        .body(Body::from(
            serde_json::to_vec(body).expect("serialise the body"),
        ))
        .expect("build the request")
}

/// A POST carrying the version the caller read the tree at — the rollback's conditional write.
pub(crate) fn post_config_with_etag(
    uri: &str,
    body: &serde_json::Value,
    cookie: &str,
    etag: &str,
) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header("content-type", "application/json")
        .header("cookie", cookie)
        .header("if-match", format!("\"{etag}\""))
        .body(Body::from(
            serde_json::to_vec(body).expect("serialise the body"),
        ))
        .expect("build the request")
}

/// A JSON PUT carrying the version the caller read at — an authored config layer, a tax-rate grid,
/// a translation grid.
///
/// `If-Match: *` asserts "nothing is published here yet", which is how a store's first authored
/// publish says so (ADR-0095). Node publishes need none of this: they set one key, they commute with
/// the other keys, and they retry rather than refuse.
pub(crate) fn put_with_etag(
    uri: &str,
    body: &serde_json::Value,
    cookie: &str,
    etag: &str,
) -> Request<Body> {
    Request::builder()
        .method("PUT")
        .uri(uri)
        .header("content-type", "application/json")
        .header("cookie", cookie)
        .header(
            "if-match",
            if etag == "*" {
                "*".to_owned()
            } else {
                format!("\"{etag}\"")
            },
        )
        .body(Body::from(
            serde_json::to_vec(body).expect("serialise the body"),
        ))
        .expect("build the request")
}

/// A PATCH request for `uri` with a JSON body and a `Cookie` header.
pub(crate) fn patch_with_cookie(
    uri: &str,
    body: &serde_json::Value,
    cookie: &str,
) -> Request<Body> {
    Request::builder()
        .method("PATCH")
        .uri(uri)
        .header("content-type", "application/json")
        .header("cookie", cookie)
        .body(Body::from(
            serde_json::to_vec(body).expect("serialise the body"),
        ))
        .expect("build the request")
}

/// A PATCH request carrying both a `Cookie` and the `If-Match` a mutating `/admin` route requires
/// (ADR-0094). `etag` is the token as read back, without the quotes the header wants.
pub(crate) fn patch_with_etag(
    uri: &str,
    body: &serde_json::Value,
    cookie: &str,
    etag: &str,
) -> Request<Body> {
    Request::builder()
        .method("PATCH")
        .uri(uri)
        .header("content-type", "application/json")
        .header("cookie", cookie)
        .header("if-match", format!("\"{etag}\""))
        .body(Body::from(
            serde_json::to_vec(body).expect("serialise the body"),
        ))
        .expect("build the request")
}

/// The version a response carried in its `ETag` header, unquoted — the token a client hands back on
/// its next conditional write (ADR-0094). Panics if the response carried none, because every route
/// that answers a read-one or a write of a versioned record is required to stamp one.
pub(crate) fn etag_of(response: &axum::response::Response) -> String {
    response
        .headers()
        .get("etag")
        .and_then(|value| value.to_str().ok())
        .map(|raw| raw.trim_matches('"').to_owned())
        .expect("the response carried an ETag")
}

/// As [`patch_with_etag`], but sending `if-match` exactly as given — for the cases where the point
/// is that the header is *not* a well-formed strong entity-tag.
pub(crate) fn patch_with_raw_if_match(
    uri: &str,
    body: &serde_json::Value,
    cookie: &str,
    raw: &str,
) -> Request<Body> {
    Request::builder()
        .method("PATCH")
        .uri(uri)
        .header("content-type", "application/json")
        .header("cookie", cookie)
        .header("if-match", raw)
        .body(Body::from(
            serde_json::to_vec(body).expect("serialise the body"),
        ))
        .expect("build the request")
}

/// A DELETE request for `uri` carrying a `Cookie` header.
pub(crate) fn delete_with_cookie(uri: &str, cookie: &str) -> Request<Body> {
    Request::builder()
        .method("DELETE")
        .uri(uri)
        .header("cookie", cookie)
        .body(Body::empty())
        .expect("build the request")
}

/// Logs the provisioned admin in and returns the session cookie pair.
pub(crate) async fn admin_cookie(router: &axum::Router) -> String {
    let body = serde_json::json!({ "password": ADMIN_PASSWORD, "totp_code": admin_totp_code() });
    let login = router
        .clone()
        .oneshot(post_json("/admin/login", &body))
        .await
        .expect("route the login");
    assert_eq!(login.status(), StatusCode::NO_CONTENT, "the login succeeds");
    cookie_pair(
        login
            .headers()
            .get("set-cookie")
            .expect("a session cookie")
            .to_str()
            .expect("ascii"),
    )
    .to_owned()
}

/// Reads a response body as JSON.
pub(crate) async fn json_body(response: axum::response::Response) -> serde_json::Value {
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("read the body")
        .to_bytes();
    serde_json::from_slice(&bytes).expect("parse the body as JSON")
}

/// The response body as raw bytes — for comparing two responses that must be indistinguishable.
pub(crate) async fn body_bytes(response: axum::response::Response) -> axum::body::Bytes {
    response
        .into_body()
        .collect()
        .await
        .expect("read the body")
        .to_bytes()
}

/// The response body as a UTF-8 string — for the CSV export routes (ADR-0075).
pub(crate) async fn text_body(response: axum::response::Response) -> String {
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("read the body")
        .to_bytes();
    String::from_utf8(bytes.to_vec()).expect("body is valid UTF-8")
}
