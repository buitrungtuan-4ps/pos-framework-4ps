// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a store does with the cloud's answers over real TLS: it takes them compressed, up to a limit
//! ([ADR-0386](../../../docs/adr/0386-a-store-keeps-one-connection-to-the-cloud.md) decision 6), and
//! asks for the whole configuration when it is sent a delta
//! ([ADR-0387](../../../docs/adr/0387-a-changed-configuration-travels-whole-and-compressed.md) decision 2).

mod stand_in;

use std::io::Write as _;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::{HeaderMap, Uri, header};
use axum::response::IntoResponse;
use axum::routing::get;
use pos_edge::cloud_http::{CloudHttpClient, ConfigHttpTransport};
use pos_edge::config_client::ConfigTransport as _;
use pos_proto::ids::StoreId;
use pos_proto::ulid::Ulid;
use serde_json::{Value, json};

/// What each request asked for, in order: its path and query, and the encodings it takes.
type Asked = Arc<Mutex<Vec<(String, Option<String>)>>>;

fn compressed(answer: &Value) -> impl IntoResponse + use<> {
    let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    packed
        .write_all(&serde_json::to_vec(answer).expect("JSON"))
        .expect("packs");
    (
        [(header::CONTENT_ENCODING, "gzip")],
        packed.finish().expect("packs"),
    )
}

fn whole(note: &str) -> Value {
    json!({ "status": "update", "update": { "update_kind": "snapshot",
        "config_version_id": "01TO", "store_id": "01STORE", "document": { "note": note } } })
}

/// A store's configuration transport to a cloud whose `answer` is picked by whether the store said what
/// it holds, and what the cloud was asked.
async fn store_of(answer: fn(bool) -> Value) -> (ConfigHttpTransport, Asked) {
    let asked = Asked::default();
    let seen = Arc::clone(&asked);
    let router = Router::new().fallback(get(async move |uri: Uri, headers: HeaderMap| {
        let takes = headers
            .get(header::ACCEPT_ENCODING)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let answer = answer(uri.query().is_some());
        let target = uri.path_and_query().expect("a path").to_string();
        seen.lock().expect("asked").push((target, takes.clone()));
        if takes.as_deref() == Some("gzip") {
            compressed(&answer).into_response()
        } else {
            axum::Json(answer).into_response()
        }
    }));
    let mut cloud = stand_in::cloud(router).await;
    // The `/sync` routes live at the origin, whatever path the configured URL carries.
    cloud.url.set_path("/ignored/base/path");
    let client =
        CloudHttpClient::trusting(&cloud.url, "posdev_fake", &[cloud.root]).expect("a client");
    let store = StoreId::new(Ulid::from_u128(1));
    (ConfigHttpTransport::new(client, store), asked)
}

#[tokio::test]
async fn a_store_sent_a_delta_asks_for_the_whole_and_is_given_it_compressed() {
    let (transport, asked) = store_of(|held| {
        if held {
            json!({ "status": "update", "update": { "update_kind": "delta",
                "from_config_version_id": "01FROM", "to_config_version_id": "01TO",
                "store_id": "01STORE", "patch": { "note": "a patch" } } })
        } else {
            whole("the whole")
        }
    })
    .await;

    let given = transport.fetch(Some("01FROM")).await.expect("answered");
    let given = given.expect("a document");
    assert_eq!(given.config_version_id, "01TO");
    assert_eq!(given.document, json!({ "note": "the whole" }));
    let gzip = Some("gzip".to_owned());
    let config = format!("/sync/stores/{}/config", Ulid::from_u128(1));
    assert_eq!(
        *asked.lock().expect("asked"),
        [
            (format!("{config}?held_version=01FROM"), gzip.clone()),
            (config, gzip)
        ]
    );
}

#[tokio::test]
async fn an_answer_that_unpacks_past_its_limit_has_failed() {
    let (transport, _asked) = store_of(|_held| whole(&"a".repeat(33 * 1024 * 1024))).await;
    let refused = transport.fetch(None).await.expect_err("past 32 MiB");
    assert!(refused.to_string().contains("unpacks to more"), "{refused}");
}
