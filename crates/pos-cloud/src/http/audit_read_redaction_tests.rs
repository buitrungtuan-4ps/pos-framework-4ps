// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a role without `console.people.read` reads of the audit trail (ADR-0158 decision 9): an
//! entry about an employee without the person's staff code, and everything else as written.

use super::admin::audit::{audit_views, without_audited_staff_identity};
use crate::audit::AuditEntry;
use crate::auth::admin::AdminRole;
use pos_cloud_api::audit::{AuditActor, AuditId};
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;
use serde_json::json;

/// An entry as a console write records it, about one entity of `entity_type`.
fn entry(
    entity_type: &str,
    before: Option<serde_json::Value>,
    after: Option<serde_json::Value>,
) -> AuditEntry {
    AuditEntry {
        id: AuditId::new(Ulid::from_u128(1)),
        tenant_id: None,
        actor: AuditActor {
            admin_id: "01ADMIN".to_owned(),
            email: "owner@example.test".to_owned(),
            role: AdminRole::Owner,
        },
        action: format!("{entity_type}.update"),
        entity_type: entity_type.to_owned(),
        entity_id: "01J".to_owned(),
        before,
        after,
        request_id: None,
        at: Timestamp::from_milliseconds_since_epoch(0).expect("the epoch is an instant"),
    }
}

#[test]
fn an_employee_entry_loses_the_staff_code_and_keeps_the_rest() {
    let read = without_audited_staff_identity(entry(
        "employee",
        Some(json!({ "id": "01J", "code": "C01", "status": "active" })),
        // No route writes a name (ADR-0070); if one ever did, it goes the same way.
        Some(json!({ "id": "01J", "code": "C01", "status": "archived", "name": "Alice" })),
    ));
    for (side, recorded) in [("before", &read.before), ("after", &read.after)] {
        let fields = recorded
            .as_ref()
            .and_then(serde_json::Value::as_object)
            .expect("both sides are still there");
        assert!(
            !fields.contains_key("code") && !fields.contains_key("name"),
            "{side}: {fields:?}"
        );
        assert_eq!(fields["id"], "01J", "{side}: which employee stays");
    }
    assert_eq!(read.entity_id, "01J");
    assert_eq!(read.before.expect("before")["status"], "active");
    assert_eq!(read.after.expect("after")["status"], "archived");

    // A role's name is the role's and a store's is the shop's: only an employee is a person.
    for (entity_type, recorded) in [
        (
            "role",
            json!({ "id": "01R", "name": "Cashier", "permissions": [] }),
        ),
        ("store", json!({ "name": "Bến Thành" })),
        (
            "assignment",
            json!({ "id": "01A", "employee_id": "01J", "store_id": "01S" }),
        ),
    ] {
        let kept = without_audited_staff_identity(entry(entity_type, None, Some(recorded.clone())));
        assert_eq!(kept.after, Some(recorded), "{entity_type}");
    }
}

#[test]
fn only_a_role_holding_read_people_reads_the_staff_code() {
    for (role, names_staff) in [
        (AdminRole::Owner, true),
        (AdminRole::Admin, true),
        (AdminRole::Ops, false),
        (AdminRole::Viewer, false),
    ] {
        let written = entry(
            "employee",
            None,
            Some(json!({ "id": "01J", "code": "C01", "status": "active" })),
        );
        let views = audit_views(vec![written], role);
        let after = views
            .first()
            .and_then(|view| view.after.as_ref())
            .expect("the entry and its after are read");
        assert_eq!(
            after.get("code").is_some(),
            names_staff,
            "{role:?}: {after}"
        );
        assert_eq!(after["status"], "active", "{role:?}: the rest stays");
    }
}
