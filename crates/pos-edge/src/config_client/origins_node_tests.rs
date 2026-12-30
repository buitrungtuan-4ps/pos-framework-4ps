// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

use super::apply::apply_origins;
use crate::origins::Origins;

/// A document that says nothing about origins leaves the applied list alone.
///
/// This is the case every store is in today, and getting it wrong is how a config publish about
/// the menu would silently close the edge to a shell that was working a minute ago.
#[test]
fn a_document_without_the_node_changes_nothing() {
    let origins = Origins::new();
    origins
        .replace(["https://till.example.com"])
        .expect("a valid list");
    apply_origins(&origins, &serde_json::json!({ "menu": { "entries": [] } }));
    assert_eq!(origins.published(), vec!["https://till.example.com"]);
}

#[test]
fn both_the_object_and_the_bare_array_shapes_apply() {
    for node in [
        serde_json::json!({ "origins": { "allowed": ["https://till.example.com"] } }),
        serde_json::json!({ "origins": ["https://till.example.com"] }),
    ] {
        let origins = Origins::new();
        apply_origins(&origins, &node);
        assert_eq!(
            origins.published(),
            vec!["https://till.example.com"],
            "shape {node} should apply"
        );
    }
}

#[test]
fn a_node_that_does_not_validate_leaves_the_previous_list_standing() {
    // Each of these is a different way to publish something unusable, and none of them may be
    // read as "allow nothing" — that would turn one bad publish into a store whose shells all
    // stop working, with no way to tell why from the box.
    for bad in [
        serde_json::json!({ "origins": { "allowed": ["https://*.example.com"] } }),
        serde_json::json!({ "origins": { "allowed": ["null"] } }),
        serde_json::json!({ "origins": { "allowed": [7] } }),
        serde_json::json!({ "origins": "https://till.example.com" }),
    ] {
        let origins = Origins::new();
        origins
            .replace(["https://kiosk.example.com"])
            .expect("a valid list");
        apply_origins(&origins, &bad);
        assert_eq!(
            origins.published(),
            vec!["https://kiosk.example.com"],
            "document {bad} should have been refused whole"
        );
    }
}

/// An empty list is a decision, not a malformed document, and it has to be possible.
#[test]
fn an_explicitly_empty_list_withdraws_every_second_origin() {
    let origins = Origins::new();
    origins
        .replace(["https://till.example.com"])
        .expect("a valid list");
    apply_origins(
        &origins,
        &serde_json::json!({ "origins": { "allowed": [] } }),
    );
    assert!(origins.published().is_empty());
}
