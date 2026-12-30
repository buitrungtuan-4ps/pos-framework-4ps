// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The staff roster and the permission switch a published document carries.

use super::super::session_from_config;
use crate::app::EdgeSession;

/// A fixed 16-byte salt, so a hashed fixture is deterministic. Tests only.
const SALT: &[u8] = b"a-fixed-test-slt";

/// A real Argon2id PHC of `pin`, with a fixed salt so the test needs no RNG (as `auth.rs` does).
fn hash_of(pin: &str) -> String {
    use argon2::Argon2;
    use argon2::password_hash::PasswordHasher as _;
    Argon2::default()
        .hash_password_with_salt(pin.as_bytes(), SALT)
        .expect("hash")
        .to_string()
}

/// A `permissions` node with one staff member (code `C01`, one known permission, a PIN hash) plus
/// a permission id the catalogue does not know (dropped) and a member with no PIN.
fn document_with_permissions() -> serde_json::Value {
    serde_json::json!({
        "permissions": {
            "store_id": "01STORE000000000000000000",
            "staff": [
                {
                    "id": "01EMP0000000000000000000A1",
                    "code": "C01",
                    "name": "Alice",
                    "permissions": ["billing.discount.apply", "not.a.real.permission"],
                    "pin_phc": hash_of("2468"),
                },
                {
                    "id": "01EMP0000000000000000000A2",
                    "code": "C02",
                    "name": "Bao",
                    "permissions": [],
                    "pin_phc": null,
                }
            ]
        }
    })
}

#[test]
fn a_permissions_node_becomes_the_staff_roster_and_authorises_sign_in() {
    use pos_core::permission::Permission;

    let base = EdgeSession::bootstrap();
    assert!(base.staff.is_empty(), "the bootstrap roster is empty");

    let rebuilt = session_from_config(&base, &document_with_permissions());
    assert_eq!(rebuilt.staff.len(), 2, "both staff are applied");

    // The known permission id maps in; the unknown one is dropped, not fatal.
    let alice = rebuilt.staff.get("C01").expect("C01 is in the roster");
    assert!(alice.permissions.contains(Permission::ApplyDiscount));
    assert!(!alice.permissions.contains(Permission::VoidFiredLine));

    // The published employee id is read, so a sign-in acts as the real person (S0b/ADR-0084).
    assert_eq!(
        alice.employee_id,
        Some(
            "01EMP0000000000000000000A1"
                .parse::<pos_proto::ids::EmployeeId>()
                .expect("a valid employee ULID")
        ),
    );

    // A correct PIN authorises and yields the granted set; a wrong PIN does not.
    let granted = rebuilt
        .authorise_staff("C01", "2468")
        .expect("correct PIN authorises");
    assert!(granted.contains(Permission::ApplyDiscount));
    assert!(
        rebuilt.authorise_staff("C01", "0000").is_none(),
        "a wrong PIN yields nothing"
    );
    assert!(
        rebuilt.authorise_staff("NOPE", "2468").is_none(),
        "an unknown code yields nothing"
    );
    assert!(
        rebuilt.authorise_staff("C02", "2468").is_none(),
        "a member with no PIN set cannot sign in"
    );
}

/// The rollout switch and the with-approval lists ride the node (ADR-0158 decisions 1 and 4).
/// A permission listed both ways is held directly, so the with-approval set never overlaps it.
#[test]
fn a_permissions_node_carries_the_switch_and_what_each_person_holds_with_approval() {
    use pos_core::permission::Permission;

    let base = EdgeSession::bootstrap();
    assert!(
        !base.permissions_enforced,
        "the bootstrap keeps the store-wide set"
    );
    let document = serde_json::json!({
        "permissions": {
            "enforced": true,
            "staff": [{
                "id": "01EMP0000000000000000000A1",
                "code": "C01",
                "permissions": ["sales.line.add", "billing.bill.void"],
                "permissions_with_approval": [
                    "sales.line.void_fired",
                    "billing.bill.void",
                    "not.a.permission"
                ],
                "pin_phc": null
            }]
        }
    });
    let rebuilt = session_from_config(&base, &document);
    assert!(rebuilt.permissions_enforced);
    let member = rebuilt.staff.get("C01").expect("C01 is in the roster");
    assert!(member.permissions.contains(Permission::AddLine));
    assert!(
        member
            .permissions_with_approval
            .contains(Permission::VoidFiredLine)
    );
    assert!(
        !member
            .permissions_with_approval
            .contains(Permission::VoidBill),
        "held directly wins"
    );
    assert_eq!(member.permissions_with_approval.len(), 1);

    // A node without the switch turns it back off: the switch is the node's to say.
    let without = serde_json::json!({ "permissions": { "staff": [] } });
    assert!(!session_from_config(&rebuilt, &without).permissions_enforced);
}

/// A `permissions` node with no `staff` key is the Tenant layer's switch with no people node
/// merged beside it (ADR-0160): it sets the switch and keeps the roster, rather than replacing a
/// real roster with nobody.
#[test]
fn a_permissions_node_without_a_staff_list_sets_the_switch_and_keeps_the_roster() {
    let staffed = session_from_config(&EdgeSession::bootstrap(), &document_with_permissions());
    assert_eq!(staffed.staff.len(), 2);
    assert!(!staffed.permissions_enforced);

    let switched = session_from_config(
        &staffed,
        &serde_json::json!({ "permissions": { "enforced": true } }),
    );
    assert!(switched.permissions_enforced, "the switch applies");
    assert_eq!(switched.staff.len(), 2, "and the roster is kept");
    assert!(switched.authorise_staff("C01", "2468").is_some());

    // A node that carries neither still says the switch is off, and still keeps the roster.
    let cleared = session_from_config(&switched, &serde_json::json!({ "permissions": {} }));
    assert!(!cleared.permissions_enforced);
    assert_eq!(cleared.staff.len(), 2);
}

/// A `staff` list that is present and empty is a people publish that assigned nobody to the
/// store, so it empties the roster, as it always has.
#[test]
fn a_permissions_node_with_an_empty_staff_list_still_empties_the_roster() {
    let staffed = session_from_config(&EdgeSession::bootstrap(), &document_with_permissions());
    let emptied = session_from_config(
        &staffed,
        &serde_json::json!({ "permissions": { "enforced": true, "staff": [] } }),
    );
    assert!(emptied.permissions_enforced);
    assert!(emptied.staff.is_empty(), "nobody is assigned here any more");
    assert!(emptied.authorise_staff("C01", "2468").is_none());
}

#[test]
fn an_absent_or_malformed_permissions_node_leaves_the_roster_unchanged() {
    use crate::app::{StaffAuth, StaffRoster};
    use pos_core::permission::{Permission, PermissionSet};

    let mut roster = StaffRoster::new();
    roster.insert(
        "C09",
        StaffAuth {
            employee_id: None,
            permissions: [Permission::AddOpenItem].into_iter().collect(),
            permissions_with_approval: PermissionSet::EMPTY,
            discount_ceiling: None,
            pin_phc: Some(hash_of("1234")),
        },
    );
    let base = EdgeSession::bootstrap().with_staff(roster);

    // No `permissions` node: the existing roster survives.
    let no_node = session_from_config(&base, &serde_json::json!({ "other": true }));
    assert_eq!(no_node.staff.len(), 1);
    assert!(no_node.authorise_staff("C09", "1234").is_some());

    // A malformed node is ignored, not fatal, and does not blank the roster.
    let malformed = session_from_config(&base, &serde_json::json!({ "permissions": "nope" }));
    assert_eq!(
        malformed.staff.len(),
        1,
        "a malformed node leaves the roster unchanged"
    );
}
