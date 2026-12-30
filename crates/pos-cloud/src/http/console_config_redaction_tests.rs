// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a console read of a store's configuration must never carry.
//!
//! Three independent redactions run on the same document and the tests keep them independent:
//! the staff credential goes unconditionally (**S7**), the staff names and codes go by role
//! (ADR-0158), and the priced nodes go by role (**S8**). A change that merged any two would be a
//! change in behaviour for one of them. `staff_redacted_for` applies the two staff rules
//! together, as the config reads and the publish previews must, and still as two rules.

use super::config_publish::redaction::{
    PRICED_CONFIG_NODES, staff_redacted_for, without_prices, without_staff_credentials,
    without_staff_identities,
};
use crate::auth::admin::AdminRole;
use crate::config_tree::merge::diff;
use serde_json::json;

/// A document shaped like a real effective config: a priced node, a free one, and the staff node.
fn document() -> serde_json::Value {
    json!({
        "menu": { "channels": { "dine_in": { "items": [{ "price_amount_minor": 95_000 }] } } },
        "campaigns": { "rules": [{ "amount": { "currency": "VND", "minor": 20_000 } }] },
        "fees": { "fees": [{ "code": "SERVICE", "rate": { "numerator": 5, "denominator": 100 } }] },
        "layout": { "buttons": ["margherita"] },
        "capabilities": { "tips_enabled": true },
        "permissions": {
            "store_id": "01S",
            "staff": [{
                "id": "01J",
                "code": "C01",
                "name": "Alice",
                "permissions": ["billing.discount.apply"],
                "pin_phc": "$argon2id$v=19$...",
            }],
        },
    })
}

#[test]
fn a_role_without_read_revenue_gets_no_priced_node() {
    let redacted = without_prices(&document());
    for node in PRICED_CONFIG_NODES {
        assert!(
            redacted.get(*node).is_none(),
            "`{node}` carries money and must not reach a caller without ReadRevenue (S8)"
        );
    }
}

#[test]
fn the_rest_of_the_document_survives_the_price_redaction() {
    // The whole reason S8 redacts rather than gating the route: Ops keeps the config screen.
    let redacted = without_prices(&document());
    assert!(
        redacted.get("layout").is_some(),
        "buttons carry no money, so Ops still sees the till's layout"
    );
    assert!(
        redacted.get("capabilities").is_some(),
        "capabilities are what the config screen is *for*"
    );
    assert!(
        redacted.get("permissions").is_some(),
        "the staff node stays; its credential is removed separately (S7)"
    );
}

#[test]
fn the_two_redactions_are_independent() {
    // A priced read still loses the PIN hash, and a redacted read still loses the prices —
    // neither is a side effect of the other.
    let priced = without_staff_credentials(&document());
    assert!(
        priced.get("menu").is_some(),
        "a caller with ReadRevenue keeps the price book"
    );
    let staff = priced["permissions"]["staff"][0]
        .as_object()
        .expect("a staff member");
    assert!(
        !staff.contains_key("pin_phc"),
        "the credential goes unconditionally (S7), whatever the role"
    );

    let both = without_prices(&priced);
    assert!(both.get("menu").is_none(), "and the prices go by role (S8)");
}

#[test]
fn a_role_without_read_people_gets_no_staff_name_or_code() {
    let redacted = without_staff_identities(&document());
    let member = redacted["permissions"]["staff"][0]
        .as_object()
        .expect("the staff member is still listed");
    assert!(
        !member.contains_key("name") && !member.contains_key("code"),
        "a name and a staff code are T1 and need ReadPeople (ADR-0158): {member:?}"
    );
    // Only those two go: the config screen still shows what each person at the store may do.
    assert_eq!(member["id"], "01J");
    assert_eq!(member["permissions"], json!(["billing.discount.apply"]));
    assert_eq!(redacted["permissions"]["store_id"], "01S");
    assert_eq!(redacted["capabilities"], document()["capabilities"]);
}

#[test]
fn the_staff_redactions_are_independent() {
    // A caller with ReadPeople still loses the PIN hash, and losing the PIN hash does not take
    // the name with it — the credential goes for everyone, the person only for some roles.
    let credential_gone = without_staff_credentials(&document());
    let member = &credential_gone["permissions"]["staff"][0];
    assert_eq!(
        member["name"], "Alice",
        "S7 removes the credential, not the person"
    );
    assert_eq!(member["code"], "C01");

    let identity_gone = without_staff_identities(&document());
    assert!(
        identity_gone["permissions"]["staff"][0]
            .get("pin_phc")
            .is_some(),
        "the credential is S7's to remove, and both config reads apply S7 on every read"
    );
    assert!(
        identity_gone.get("menu").is_some(),
        "and the prices are S8's: two permissions, however the four roles line up today"
    );
}

#[test]
fn redacting_a_document_that_has_no_priced_node_changes_nothing() {
    // A store that has published capabilities and nothing else is the common case on day one.
    let plain = json!({ "capabilities": { "tips_enabled": false } });
    assert_eq!(without_prices(&plain), plain);
}

#[test]
fn every_role_reads_the_staff_its_permissions_allow_and_none_reads_a_pin_hash() {
    for (role, names_staff) in [
        (AdminRole::Owner, true),
        (AdminRole::Admin, true),
        (AdminRole::Ops, false),
        (AdminRole::Viewer, false),
    ] {
        let redacted = staff_redacted_for(&document(), role);
        let member = redacted["permissions"]["staff"][0]
            .as_object()
            .expect("the member is still listed");
        assert!(
            !member.contains_key("pin_phc"),
            "{role:?}: never the credential (S7)"
        );
        assert_eq!(
            member.contains_key("name"),
            names_staff,
            "{role:?}: a name only with ReadPeople (ADR-0158): {member:?}"
        );
        assert_eq!(
            member.contains_key("code"),
            names_staff,
            "{role:?}: a staff code only with ReadPeople (ADR-0158): {member:?}"
        );
        assert_eq!(member["id"], "01J", "{role:?}: the member stays");
        assert!(
            redacted.get("menu").is_some(),
            "{role:?}: the prices are S8's to remove, not this function's"
        );
    }
}

#[test]
fn a_preview_patch_is_redacted_at_the_documents_own_path() {
    // A preview answers with the merge patch from the store's document to the candidate.
    // RFC 7386 carries a changed array whole, so renaming one member and resetting their PIN
    // puts the whole staff array in the patch: complete members, where the document keeps them.
    let before = document();
    let mut after = document();
    after["permissions"]["staff"][0]["name"] = json!("Alicia");
    after["permissions"]["staff"][0]["pin_phc"] = json!("$argon2id$v=19$new...");
    let patch = diff(&before, &after);
    assert!(
        patch["permissions"]["staff"][0]["pin_phc"].is_string(),
        "unredacted, the patch carries the new hash; that is what the redaction is for: {patch}"
    );

    let ops = staff_redacted_for(&patch, AdminRole::Ops);
    let member = ops["permissions"]["staff"][0]
        .as_object()
        .expect("the member is still in the patch");
    for field in ["pin_phc", "name", "code"] {
        assert!(
            !member.contains_key(field),
            "Ops reads the patch without `{field}`: {member:?}"
        );
    }
    assert_eq!(member["id"], "01J", "and still sees which member changed");

    let owner = staff_redacted_for(&patch, AdminRole::Owner);
    let member = &owner["permissions"]["staff"][0];
    assert_eq!(member["name"], "Alicia", "an Owner reads the rename");
    assert!(member.get("pin_phc").is_none(), "and nobody reads the hash");

    // A patch that does not reach the staff comes back as it went in. `{}` is the preview of a
    // publish that would change nothing, and must stay `{}`.
    for untouched in [
        json!({}),
        json!({ "permissions": null }),
        json!({ "permissions": { "store_id": "01S" } }),
        json!({ "capabilities": { "tips_enabled": true } }),
    ] {
        assert_eq!(staff_redacted_for(&untouched, AdminRole::Viewer), untouched);
    }
}
