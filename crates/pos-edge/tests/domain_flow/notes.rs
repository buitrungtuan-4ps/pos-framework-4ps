// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a line says of the guest's note, over HTTP.

use axum::http::StatusCode;
use pos_proto::ids::TableId;
use pos_proto::ulid::Ulid;
use serde_json::{Value, json};

use super::{a_line_body, app, send};

/// A line has a note when it carries one, and the text alone says so: a flag beside it is ignored,
/// so the kitchen is never told of a note nobody can read.
#[tokio::test]
async fn a_line_says_it_has_a_note_only_when_it_carries_one() {
    let (app, token) = app().await;
    let table = TableId::new(Ulid::from_u128(700));
    let seat = format!("/api/tables/{table}/seat");
    let (status, _) = send(app.clone(), &token, "POST", &seat, None).await;
    assert_eq!(status, StatusCode::OK);
    let mut flagged = a_line_body();
    flagged["note_present"] = json!(true);
    let mut noted = a_line_body();
    noted["note"] = json!("no basil");
    let lines = format!("/api/tables/{table}/lines");
    for body in [flagged, noted] {
        let (status, _) = send(app.clone(), &token, "POST", &lines, Some(body)).await;
        assert_eq!(status, StatusCode::OK);
    }
    let (_, live) = send(app, &token, "GET", "/api/orders/live", None).await;
    let present: Vec<&Value> = live[0]["lines"]
        .as_array()
        .expect("the order's lines")
        .iter()
        .map(|line| &line["note_present"])
        .collect();
    assert_eq!(present, [false, true], "{live}");
}
