// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `GET /api/wording`: HQ's corrections to the till's words
//! ([ADR-0273](../../../../docs/adr/0273-a-language-may-ship-ai-drafted-and-hq-corrects-its-wording.md)
//! decision 2).
//!
//! The `wording` node's till texts by language and message key, and the languages HQ marked
//! reviewed, read from the live session. Behind the paired gate and not the signed-in one: the
//! sign-in and pairing screens are worded too, and the texts are the store's published
//! configuration, never anybody's data. The console's texts stay in the cloud.
//!
//! Empty until HQ writes a text: the till then shows its shipped catalogue, as before.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use pos_ports::event_store::EventStore;

use crate::app::Edge;

/// The till's wording overrides, as the till reads them.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub(crate) struct WordingResponse {
    /// HQ's texts for the till, by language (`ja`) and then by message key (`pay.total`). A text
    /// replaces the till's shipped message for that key; a key the till does not ship, or whose
    /// arguments differ from its English message, the till ignores.
    till: BTreeMap<String, BTreeMap<String, String>>,
    /// The AI-drafted languages HQ marked reviewed: the language button stops labelling them as an
    /// AI translation.
    reviewed_languages: Vec<String>,
}

#[cfg_attr(feature = "openapi", utoipa::path(
    get,
    path = "/api/wording",
    security(("till_session" = [])),
    extensions(("x-any-signed-in-person" = json!("the published wording overrides"))),
    params(
        ("If-None-Match" = Option<String>, Header, description = "The ETag of the copy the till holds"),
    ),
    responses(
        (status = 200, body = WordingResponse, description = "HQ's corrections to the till's words, by \
                                      language and message key, and the languages HQ marked \
                                      reviewed. Empty until HQ writes a text. The ETag tags this body"),
        (status = 304, description = "If-None-Match names the current ETag: nothing changed, and no body is sent"),
        (status = 401, description = "This device is not paired: no token, or one the edge does not accept"),
    ),
    tag = "published configuration",
))]
/// `GET /api/wording` — the store's published wording overrides for the till.
pub(crate) async fn till_wording<S>(State(edge): State<Arc<Edge<S>>>) -> Response
where
    S: EventStore + Send + Sync + 'static,
{
    let session = edge.session();
    (
        StatusCode::OK,
        Json(WordingResponse {
            till: session.wording.till.clone(),
            reviewed_languages: session.wording.reviewed_languages.clone(),
        }),
    )
        .into_response()
}
