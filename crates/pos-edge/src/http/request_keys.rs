// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The `idempotency-key` header on a signed-in person's request
//! ([ADR-0354](../../../../docs/adr/0354-a-money-or-create-request-carries-a-key-and-is-carried-out-once.md)):
//! a request sent again gets the first one's answer, and nothing is done, printed or opened twice.
//!
//! A layer inside the signed-in gate, so the key is always read beside the person and device that sent
//! it, and inside [`super::finish_writes()`], so the answer is kept even when the device has gone.

use std::sync::Arc;

use axum::body::{Body, Bytes, to_bytes};
use axum::extract::{MatchedPath, Request, State};
use axum::http::{HeaderName, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse as _, Response};
use pos_core::decision::Actor;
use pos_edge_app::store::EdgeStore;
use pos_ports::request_ledger::{RequestAnswer, RequestKey};

use super::{ERROR_REASON_HEADER, bad_request, error_response, refusal};
use crate::app::{AskedFor, Edge, NewRequest, Received};

/// The key a device mints for each act a person starts.
pub const IDEMPOTENCY_KEY_HEADER: HeaderName = HeaderName::from_static("idempotency-key");
/// Says that an answer is the first one's, given again.
pub const IDEMPOTENCY_REPLAYED_HEADER: HeaderName = HeaderName::from_static("idempotency-replayed");

/// The most of a request's body that is read: axum's own limit for the extractors behind this layer.
const REQUEST_BODY_MAX: usize = 2 * 1024 * 1024;
/// The longest answer body that is kept.
const ANSWER_BODY_MAX: usize = 32 * 1024;

/// The routes whose answer can hold a personal value. Its status and reason are kept, not its body.
const ANSWERS_WITH_PERSONAL_VALUES: [&str; 4] = [
    "/api/custom-fields",
    "/api/custom-records",
    "/api/custom-records/{id}/values",
    "/api/gateway/calls",
];

/// The routes a request must send a key on: every money act's, and the ones that create a record a second
/// send would make twice (ADR-0354 decision 2).
pub(super) const KEYED_ROUTES: &[&str] = &[
    "POST /api/bills/{id}/card",
    "POST /api/bills/{id}/card/{payment_id}/resolve",
    "POST /api/bills/{id}/comp",
    "POST /api/bills/{id}/discount",
    "POST /api/bills/{id}/fees/{fee_id}/waive",
    "POST /api/bills/{id}/merge",
    "POST /api/bills/{id}/payments",
    "POST /api/bills/{id}/retax",
    "POST /api/bills/{id}/settle",
    "POST /api/bills/{id}/split",
    "POST /api/bills/{id}/void",
    "POST /api/bills/{id}/void_settled",
    "POST /api/custom-records",
    "POST /api/drawer/open",
    "POST /api/gateway/calls",
    "POST /api/lines/{id}/price",
    "POST /api/orders",
    "POST /api/orders/{id}/bill",
    "POST /api/orders/{id}/lines",
    "POST /api/orders/{id}/scan",
    "POST /api/orders/{id}/weigh",
    "POST /api/shifts",
    "POST /api/shifts/{id}/close",
    "POST /api/shifts/{id}/count",
    "POST /api/shifts/{id}/paid-in",
    "POST /api/shifts/{id}/paid-out",
    "POST /api/shifts/{id}/safe-drop",
    "POST /api/shifts:batch_close",
    "POST /api/tables/{id}/bill",
    "POST /api/tables/{id}/lines",
];

/// Whether a request must send a key.
fn needs_key(request: &Request) -> bool {
    let Some(path) = request.extensions().get::<MatchedPath>() else {
        return false;
    };
    KEYED_ROUTES
        .iter()
        .any(|route| route.split_once(' ') == Some((request.method().as_str(), path.as_str())))
}

/// Honours the key of a request that has one, and refuses a request that must have one and does not.
pub(crate) async fn honour_key<S>(
    State(edge): State<Arc<Edge<S>>>,
    request: Request,
    next: Next,
) -> Response
where
    S: EdgeStore + Send + Sync + 'static,
{
    let reads = matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    );
    let (Some(sent), false) = (request.headers().get(&IDEMPOTENCY_KEY_HEADER), reads) else {
        if needs_key(&request) {
            return refusal(
                StatusCode::BAD_REQUEST,
                "IDEMPOTENCY_KEY_REQUIRED",
                "this request needs an idempotency-key".to_owned(),
            );
        }
        return next.run(request).await;
    };
    let Some(key) = sent.to_str().ok().and_then(RequestKey::parse) else {
        return bad_request("idempotency-key is 16 to 64 letters, digits, hyphens or underscores");
    };
    let Some(actor) = request.extensions().get::<Actor>().copied() else {
        return super::auth::not_paired();
    };
    let keep_body = !request
        .extensions()
        .get::<MatchedPath>()
        .is_some_and(|path| ANSWERS_WITH_PERSONAL_VALUES.contains(&path.as_str()));
    let (parts, body) = request.into_parts();
    let Ok(body) = to_bytes(body, REQUEST_BODY_MAX).await else {
        return (StatusCode::PAYLOAD_TOO_LARGE, "the request is too long").into_response();
    };
    let asked = AskedFor {
        method: parts.method.as_str(),
        target: parts
            .uri
            .path_and_query()
            .map_or(parts.uri.path(), |target| target.as_str()),
        body: &body,
    };
    match edge.receive(key, actor, &asked).await {
        Ok(Received::New(new)) => {
            let request = Request::from_parts(parts, Body::from(body));
            let response = new.carry_out(next.run(request)).await;
            keep(&edge, &new, response, keep_body).await
        }
        Ok(Received::Answered(answer)) => again(answer),
        Ok(Received::InProgress) => refusal(
            StatusCode::CONFLICT,
            "REQUEST_IN_PROGRESS",
            "the first request with this key is still being carried out".to_owned(),
        ),
        Ok(Received::AnswerNotKept) => refusal(
            StatusCode::CONFLICT,
            "REQUEST_DONE_ANSWER_NOT_KEPT",
            "this request was carried out and its answer was lost: read what it acted on"
                .to_owned(),
        ),
        Ok(Received::KeyReused) => refusal(
            StatusCode::UNPROCESSABLE_ENTITY,
            "IDEMPOTENCY_KEY_REUSED",
            "this key was used for another request".to_owned(),
        ),
        Err(error) => error_response(&error),
    }
}

/// Keeps `response` where the request's work used its key, and hands it on. A store that cannot keep it
/// does not take the answer from the device: a second send is then told the answer was not kept.
async fn keep<S>(edge: &Edge<S>, new: &NewRequest, response: Response, keep_body: bool) -> Response
where
    S: EdgeStore + Send + Sync + 'static,
{
    match edge.was_carried_out(new).await {
        Ok(true) => {}
        Ok(false) => return response,
        Err(error) => {
            tracing::warn!(%error, "a request's answer was not kept");
            return response;
        }
    }
    let (parts, body) = response.into_parts();
    let body = match to_bytes(body, usize::MAX).await {
        Ok(body) => body,
        Err(error) => {
            tracing::error!(%error, "a request's answer could not be read");
            Bytes::new()
        }
    };
    let text = |name: &HeaderName| {
        let value = parts.headers.get(name)?;
        value.to_str().ok().map(str::to_owned)
    };
    let kept = (keep_body && body.len() <= ANSWER_BODY_MAX)
        .then(|| String::from_utf8(body.to_vec()).ok())
        .flatten();
    let answer = RequestAnswer {
        status: parts.status.as_u16(),
        reason: text(&ERROR_REASON_HEADER),
        content_type: text(&header::CONTENT_TYPE),
        body: kept,
    };
    if let Err(error) = edge.keep_answer(new, &answer).await {
        tracing::warn!(%error, "a request's answer was not kept");
    }
    Response::from_parts(parts, Body::from(body))
}

/// The first answer, given again. Where its body was not kept, the answer has none.
fn again(answer: RequestAnswer) -> Response {
    let status = StatusCode::from_u16(answer.status).unwrap_or(StatusCode::OK);
    let has_body = answer.body.is_some();
    let mut response = (status, answer.body.unwrap_or_default()).into_response();
    let headers = response.headers_mut();
    headers.remove(header::CONTENT_TYPE);
    let mut set = |name: HeaderName, value: Option<String>| {
        if let Some(value) = value.and_then(|value| HeaderValue::try_from(value).ok()) {
            headers.insert(name, value);
        }
    };
    set(IDEMPOTENCY_REPLAYED_HEADER, Some("true".to_owned()));
    set(ERROR_REASON_HEADER, answer.reason);
    set(
        header::CONTENT_TYPE,
        answer.content_type.filter(|_| has_body),
    );
    response
}
