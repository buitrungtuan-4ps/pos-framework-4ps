// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `GET /api/wording` serves HQ's corrections to the till's words
//! ([ADR-0273](../../../docs/adr/0273-a-language-may-ship-ai-drafted-and-hq-corrects-its-wording.md)
//! decision 2): to a paired device before anyone signs in, never the console's texts, and nothing
//! a value may not hold. Fake wording only.

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use pos_edge::pairing::Minter;
use pos_edge::{
    Edge, EdgeSession, InMemoryQueueNumbers, InMemoryReceipts, Pairing, Sessions, StoreIdentity,
    SystemClock,
};
use pos_fakes::FakeStore;
use pos_proto::ClockSource;
use pos_proto::ids::StoreId;
use pos_proto::ulid::Ulid;
use serde_json::{Value, json};
use tower::ServiceExt;

/// The domain router over a store whose configuration carries `wording`, and a paired device's
/// token. Nobody signs in.
async fn app(wording: Option<Value>) -> (Router, String) {
    let bootstrap = EdgeSession::bootstrap();
    let mut document = json!({});
    if let Some(wording) = wording {
        document["wording"] = wording;
    }
    let session = pos_edge::config_client::session_from_config(&bootstrap, &document);
    let edge = Arc::new(
        Edge::new(
            FakeStore::default(),
            StoreIdentity::for_store(StoreId::new(Ulid::from_u128(3))),
            session,
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seed"),
    );
    let pairing = Arc::new(Pairing::new());
    let now = SystemClock.now();
    let (code, _) = pairing
        .mint(now, Minter::Boot)
        .expect("mint a pairing code");
    let token = pairing
        .redeem(&code, now)
        .await
        .expect("redeem")
        .token()
        .expect("a fresh code pairs a device")
        .as_str()
        .to_owned();
    let served = pos_edge::http::domain_router(
        edge,
        InMemoryQueueNumbers::new(),
        Arc::new(pos_edge::print_agent::InMemoryPrintAgents::new()),
        pos_edge::print_queue::InMemoryPrintQueue::new(),
        pos_edge::print_wake::SharedPrintWake::new(),
        pairing,
        Arc::new(Sessions::new()),
        &Arc::new(pos_edge::origins::Origins::new()),
    );
    (served, token)
}

async fn read(app: &Router, token: Option<&str>) -> (StatusCode, Value) {
    let mut request = Request::builder().uri("/api/wording");
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::empty()).expect("request builds"))
        .await
        .expect("router responds");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("body reads");
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn a_paired_device_reads_the_till_texts_before_anyone_signs_in() {
    let (app, token) = app(Some(json!({
        "till": { "ja": { "pay.total": "お会計合計", "pay.bad": "<b>x</b>" } },
        "console": { "ja": { "nav.catalog": "品書き" } },
        "reviewed_languages": ["ja"]
    })))
    .await;
    let (status, body) = read(&app, Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({ "till": { "ja": { "pay.total": "お会計合計" } }, "reviewed_languages": ["ja"] }),
        "the till's texts and the reviewed languages; no markup, and never the console's texts"
    );
}

#[tokio::test]
async fn a_store_with_no_wording_answers_empty_and_an_unpaired_device_is_refused() {
    let (app, token) = app(None).await;
    let (status, body) = read(&app, Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({ "till": {}, "reviewed_languages": [] }));
    let (refused, _) = read(&app, None).await;
    assert_eq!(refused, StatusCode::UNAUTHORIZED);
}
