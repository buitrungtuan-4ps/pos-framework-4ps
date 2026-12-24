// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

use serde_json::{Value, json};

use super::{DOCUMENT_TEMPLATES_MAX, DocumentTemplateRefusal, check_document_templates};
use crate::receipt::{PrintDocumentKind, PublishedReceipt};

fn kitchen(template_id: &str) -> Value {
    json!({
        "template_id": template_id,
        "document_kind": "PRINT_DOCUMENT_KIND_KITCHEN_TICKET",
        "header_keys": ["ticket.header.allergens"],
        "footer_keys": ["ticket.footer.call_pass"]
    })
}

fn refusal(value: &Value) -> Option<DocumentTemplateRefusal> {
    check_document_templates(value).err()
}

fn with(mut named: Value, field: &str, value: Value) -> Value {
    if let Some(object) = named.as_object_mut() {
        object.insert(field.to_owned(), value);
    }
    named
}

#[test]
fn a_node_without_named_templates_writes_nothing_new() {
    let node: PublishedReceipt = serde_json::from_str("{}").expect("an empty node parses");
    assert!(node.document_templates.is_empty());
    assert_eq!(serde_json::to_string(&node).expect("serialise"), "{}");
    assert_eq!(check_document_templates(&json!([])), Ok(Vec::new()));
}

#[test]
fn a_kitchen_ticket_template_is_taken_and_found_by_id_and_kind() {
    let value = json!([kitchen("kitchen_big"), kitchen("bar")]);
    let read = check_document_templates(&value).expect("taken");
    assert_eq!(read.len(), 2);
    let node: PublishedReceipt =
        serde_json::from_value(json!({ "document_templates": value })).expect("the node parses");
    let found = node
        .document_template("kitchen_big", PrintDocumentKind::KitchenTicket)
        .expect("found");
    assert_eq!(
        found
            .header_keys
            .first()
            .map(crate::text::TranslationKey::as_str),
        Some("ticket.header.allergens")
    );
    assert!(
        node.document_template("kitchen_big", PrintDocumentKind::OrderCheck)
            .is_none()
    );
    assert!(
        node.document_template("missing", PrintDocumentKind::KitchenTicket)
            .is_none()
    );
}

#[test]
fn a_kind_this_release_prints_no_template_on_is_refused() {
    let receipt = with(
        kitchen("receipt_big"),
        "document_kind",
        json!("PRINT_DOCUMENT_KIND_RECEIPT"),
    );
    assert_eq!(
        refusal(&json!([receipt])),
        Some(DocumentTemplateRefusal::KindNotTemplated)
    );
}

#[test]
fn a_part_a_kitchen_ticket_does_not_offer_is_refused() {
    // A section, a custom field or a person's copy is not a kitchen ticket's: no field for it.
    for (field, value) in [
        ("sections", json!({ "modifiers": false })),
        ("custom_field_ids", json!(["01J0000000000000000000CF01"])),
        ("person_copy", json!(["PERSON_COPY_RECORD_SLIP"])),
    ] {
        assert_eq!(
            refusal(&json!([with(kitchen("k"), field, value)])),
            Some(DocumentTemplateRefusal::NotATemplate),
            "{field}"
        );
    }
}

#[test]
fn a_malformed_template_is_refused() {
    let unknown_kind = with(
        kitchen("k"),
        "document_kind",
        json!("PRINT_DOCUMENT_KIND_MENU"),
    );
    let unspecified = with(
        kitchen("k"),
        "document_kind",
        json!("PRINT_DOCUMENT_KIND_UNSPECIFIED"),
    );
    for value in [
        json!({}),
        json!([kitchen("k"), kitchen("k")]),
        json!([kitchen("Kitchen Big")]),
        json!([kitchen("")]),
        json!([with(kitchen("k"), "free_text", json!("Hello"))]),
        json!([with(kitchen("k"), "header_keys", json!([" "]))]),
        json!([unknown_kind]),
        json!([unspecified]),
    ] {
        assert_eq!(
            refusal(&value),
            Some(DocumentTemplateRefusal::NotATemplate),
            "{value}"
        );
    }
}

#[test]
fn the_limits_hold() {
    let too_many: Vec<Value> = (0..=DOCUMENT_TEMPLATES_MAX)
        .map(|index| json!({ "template_id": format!("t{index}"), "document_kind": "PRINT_DOCUMENT_KIND_KITCHEN_TICKET" }))
        .collect();
    assert_eq!(
        refusal(&Value::Array(too_many)),
        Some(DocumentTemplateRefusal::OverLimit)
    );
    let five_keys = with(
        kitchen("k"),
        "header_keys",
        json!(["a", "b", "c", "d", "e"]),
    );
    assert_eq!(
        refusal(&json!([five_keys])),
        Some(DocumentTemplateRefusal::OverLimit)
    );
    let long_id = "k".repeat(super::TEMPLATE_ID_MAX + 1);
    assert_eq!(
        refusal(&json!([kitchen(&long_id)])),
        Some(DocumentTemplateRefusal::NotATemplate)
    );
}
