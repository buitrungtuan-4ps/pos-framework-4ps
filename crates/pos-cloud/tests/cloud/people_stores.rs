// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The people stores, exercised directly: employees, role templates and assignments (ADR-0070).

use pos_cloud::paging::PageRequest;
use pos_cloud::people::{
    EmployeeId, EmployeeListFilter, EmployeeStore, EmployeeUpdate, NewEmployee, NewRoleTemplate,
    RoleTemplateId, RoleTemplateStore, RoleTemplateUpdate,
};
use pos_cloud::registry::EntityStatus;
use pos_cloud::version::UpdateOutcome;
use pos_proto::ids::TenantId;
use pos_proto::ulid::Ulid;

use crate::{
    FakeAssignments, FakeEmployees, FakeRoleTemplates, FakeStoreGroups, assignment_contract,
    employee_contract, tenant,
};

#[tokio::test]
async fn employee_store_creates_lists_updates_and_sets_pin_scoped_by_tenant() {
    let store = FakeEmployees::default();
    let mine = tenant();
    let other = TenantId::new(Ulid::from_u128(0xB0B));
    let alice = EmployeeId::new(Ulid::from_u128(1));
    let bob = EmployeeId::new(Ulid::from_u128(2));

    store
        .create(&NewEmployee {
            employee_id: alice,
            tenant_id: mine,
            code: "A01".to_owned(),
            name: "Alice".to_owned(),
        })
        .await
        .expect("create alice");
    store
        .create(&NewEmployee {
            employee_id: bob,
            tenant_id: other,
            code: "A01".to_owned(),
            name: "Bob".to_owned(),
        })
        .await
        .expect("a duplicate code is fine under a different tenant");

    // A duplicate code within the same tenant is refused.
    assert!(
        store
            .create(&NewEmployee {
                employee_id: EmployeeId::new(Ulid::from_u128(3)),
                tenant_id: mine,
                code: "A01".to_owned(),
                name: "Clone".to_owned(),
            })
            .await
            .is_err(),
        "staff codes are unique within a tenant"
    );

    // Listing is tenant-scoped and a fresh employee has no PIN.
    let listed = store.list(mine).await.expect("list");
    assert_eq!(listed.len(), 1, "only this tenant's employees");
    assert_eq!(listed[0].record.name, "Alice");
    assert!(!listed[0].record.has_pin, "a new employee has no PIN set");

    // Rename, at the version the listing handed out (ADR-0094). An archived person takes no PIN.
    assert!(
        matches!(
            store
                .update(
                    &EmployeeUpdate {
                        employee_id: alice,
                        tenant_id: mine,
                        name: "Alice Nguyen".to_owned(),
                        status: EntityStatus::Active,
                    },
                    &listed[0].etag,
                )
                .await
                .expect("update"),
            UpdateOutcome::Updated(_)
        ),
        "the row was found at the version the reader held, and changed"
    );
    let alice_view = store.get(mine, alice).await.expect("get").expect("present");
    assert_eq!(alice_view.record.name, "Alice Nguyen");
    assert_eq!(alice_view.record.status, EntityStatus::Active);

    // Setting a PIN flips has_pin and round-trips the (opaque) hash — which the read never exposes.
    assert!(
        store
            .set_pin(mine, alice, "argon2id$fake$hash")
            .await
            .expect("set pin"),
        "the row was found"
    );
    assert!(
        store
            .get(mine, alice)
            .await
            .expect("get")
            .expect("present")
            .record
            .has_pin
    );
    assert_eq!(
        store.pin_phc(mine, alice).await.expect("pin"),
        Some("argon2id$fake$hash".to_owned()),
        "the trusted publish path reads the stored hash back"
    );

    // Cross-tenant isolation: mine cannot see or address the other tenant's employee.
    assert!(store.get(mine, bob).await.expect("get").is_none());
    assert!(
        !store
            .set_pin(mine, bob, "x")
            .await
            .expect("set pin across tenant"),
        "a PIN set is scoped to the tenant — no row matched"
    );
}

#[tokio::test]
async fn the_employee_page_partitions_the_roster_and_every_page_reports_the_whole_headcount() {
    let store = FakeEmployees::default();
    let mine = tenant();
    let other = TenantId::new(Ulid::from_u128(0xB0B));
    for index in 1..=5_u128 {
        store
            .create(&NewEmployee {
                employee_id: EmployeeId::new(Ulid::from_u128(index)),
                tenant_id: mine,
                code: format!("A{index:02}"),
                name: format!("Person {index}"),
            })
            .await
            .expect("create in my tenant");
    }
    // One in another tenant, so a headcount that ignored the scope would read 6 instead of 5.
    store
        .create(&NewEmployee {
            employee_id: EmployeeId::new(Ulid::from_u128(0xFF)),
            tenant_id: other,
            code: "A01".to_owned(),
            name: "Elsewhere".to_owned(),
        })
        .await
        .expect("create in the other tenant");

    let roster = store.list(mine).await.expect("the unpaged roster");
    assert_eq!(roster.len(), 5, "the unpaged read is unchanged by paging");

    // Three pages of two stitch back into the roster, in order and without a repeat or a gap — the
    // property the total order exists for (ADR-0098 decision 9).
    let mut stitched = Vec::new();
    for offset in [0, 2, 4] {
        let page = store
            .list_page(
                mine,
                PageRequest::new(2, offset).expect("bounds"),
                &EmployeeListFilter::default(),
            )
            .await
            .expect("a page");
        assert_eq!(
            page.total, 5,
            "every page reports the tenant's headcount, not the window's size"
        );
        stitched.extend(page.items);
    }
    assert_eq!(
        stitched
            .iter()
            .map(|row| row.record.employee_id)
            .collect::<Vec<_>>(),
        roster
            .iter()
            .map(|row| row.record.employee_id)
            .collect::<Vec<_>>(),
        "the pages partition the roster the unpaged read returns"
    );

    // A page past the end is empty and still counts the roster — not an error, and not a zero total.
    let beyond = store
        .list_page(
            mine,
            PageRequest::new(10, 50).expect("bounds"),
            &EmployeeListFilter::default(),
        )
        .await
        .expect("a page past the end");
    assert!(beyond.items.is_empty());
    assert_eq!(beyond.total, 5);

    // No page carries a PIN hash, the same as the unpaged read: paging changes how much of the
    // roster crosses the wire, never which fields do (ADR-0070).
    let page = store
        .list_page(
            mine,
            PageRequest::new(5, 0).expect("bounds"),
            &EmployeeListFilter::default(),
        )
        .await
        .expect("the whole roster as one page");
    assert!(
        page.items.iter().all(|row| !row.record.has_pin),
        "the view carries whether a PIN exists, never the hash"
    );
}

#[tokio::test]
async fn role_template_store_creates_lists_updates_scoped_by_tenant() {
    let store = FakeRoleTemplates::default();
    let mine = tenant();
    let other = TenantId::new(Ulid::from_u128(0xB0B));
    let cashier = RoleTemplateId::new(Ulid::from_u128(10));

    store
        .create(&NewRoleTemplate {
            role_template_id: cashier,
            tenant_id: mine,
            name: "Cashier".to_owned(),
            permissions: vec![
                "billing.discount.apply".to_owned(),
                "sales.item.open".to_owned(),
            ],
            permissions_with_approval: Vec::new(),
            discount_ceiling_minor: None,
            discount_ceilings: Vec::new(),
        })
        .await
        .expect("create cashier");
    // The same name is fine under another tenant — templates are per-tenant.
    store
        .create(&NewRoleTemplate {
            role_template_id: RoleTemplateId::new(Ulid::from_u128(11)),
            tenant_id: other,
            name: "Cashier".to_owned(),
            permissions: vec![],
            permissions_with_approval: Vec::new(),
            discount_ceiling_minor: None,
            discount_ceilings: Vec::new(),
        })
        .await
        .expect("another tenant's Cashier");
    assert!(
        store
            .create(&NewRoleTemplate {
                role_template_id: RoleTemplateId::new(Ulid::from_u128(12)),
                tenant_id: mine,
                name: "Cashier".to_owned(),
                permissions: vec![],
                permissions_with_approval: Vec::new(),
                discount_ceiling_minor: None,
                discount_ceilings: Vec::new(),
            })
            .await
            .is_err(),
        "role names are unique within a tenant"
    );

    let listed = store.list(mine).await.expect("list");
    assert_eq!(listed.len(), 1, "only this tenant's roles");
    assert_eq!(listed[0].record.permissions.len(), 2);

    // Edit the permission set and archive, at the version the listing handed out (ADR-0094).
    assert!(matches!(
        store
            .update(
                &RoleTemplateUpdate {
                    role_template_id: cashier,
                    tenant_id: mine,
                    name: "Cashier".to_owned(),
                    permissions: vec!["sales.item.open".to_owned()],
                    permissions_with_approval: Vec::new(),
                    discount_ceiling_minor: None,
                    discount_ceilings: None,
                    status: EntityStatus::Archived,
                },
                &listed[0].etag,
            )
            .await
            .expect("update"),
        UpdateOutcome::Updated(_)
    ));
    let view = store
        .get(mine, cashier)
        .await
        .expect("get")
        .expect("present");
    assert_eq!(view.record.permissions, vec!["sales.item.open".to_owned()]);
    assert_eq!(view.record.status, EntityStatus::Archived);
}

/// The in-memory assignment store holds the seam's contract, the one `PostgresPeople` is held to in
/// `tests/assignment_store_postgres.rs`: every scope, reach through a group's membership as it
/// changes, one assignment per person and place, and nothing across a tenant.
#[tokio::test]
async fn the_in_memory_assignment_store_holds_the_contract() {
    let groups = FakeStoreGroups::default();
    let assignments = FakeAssignments {
        groups: groups.clone(),
        ..FakeAssignments::default()
    };
    assignment_contract::holds(&assignments, &groups, 0).await;
    assignment_contract::grants_hold(&assignments, &groups, 0).await;
}

/// The in-memory employee store holds the seam's rule for staff codes, the one `PostgresPeople` is
/// held to in `tests/employee_store_postgres.rs`: unique within a tenant, free across tenants, and a
/// second one refused as a duplicate that writes nothing.
#[tokio::test]
async fn the_in_memory_employee_store_holds_the_contract() {
    employee_contract::holds(&FakeEmployees::default(), 0).await;
}
