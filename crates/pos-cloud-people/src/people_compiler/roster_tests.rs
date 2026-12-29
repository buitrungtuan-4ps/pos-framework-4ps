// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! [`compile_roster`] under both grant resolutions (ADR-0296): `UNION` is the pre-grant compile,
//! `MOST_SPECIFIC` is `pos-core`'s rule, and disjoint scopes give the same roster under both.

use std::collections::BTreeMap;

use pos_core::grant_scope::{ScopedGrant, StoreReach, effective_roles};
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::locale::CountryCode;
use pos_proto::money::{CurrencyCode, Money};
use pos_proto::ulid::Ulid;
use proptest::prelude::*;

use super::{HeldRole, StoreFacts, compile_permissions, compile_roster};
use crate::grants::{GrantResolution, StoreGrantScope};
use crate::people::{
    Assignment, AssignmentId, AssignmentScope, Employee, EmployeeId, RoleTemplate, RoleTemplateId,
};
use crate::registry::EntityStatus;
use crate::store_groups::StoreGroupId;

const TENANT: u128 = 0x7E;
const STORE_A: u128 = 0xA;
const STORE_B: u128 = 0xB;

fn tenant() -> TenantId {
    TenantId::new(Ulid::from_u128(TENANT))
}

fn store(id: u128) -> StoreId {
    StoreId::new(Ulid::from_u128(id))
}

fn group(id: u128) -> StoreGroupId {
    StoreGroupId::new(Ulid::from_u128(id))
}

fn facts(id: u128) -> StoreFacts {
    StoreFacts {
        tenant_id: tenant(),
        store_id: store(id),
        country: Some(CountryCode::VN),
        currency: Some(CurrencyCode::VND),
    }
}

/// Fake staff: three active, one archived.
fn employees() -> Vec<Employee> {
    (1..=4)
        .map(|id| Employee {
            employee_id: EmployeeId::new(Ulid::from_u128(id)),
            tenant_id: tenant(),
            code: format!("S{id:02}"),
            name: format!("Staff {id}"),
            status: if id == 4 {
                EntityStatus::Archived
            } else {
                EntityStatus::Active
            },
            has_pin: true,
            masked: false,
        })
        .collect()
}

/// Manager (10), Cashier (11), Viewer (12, with approval), and an archived role (13).
fn roles() -> Vec<RoleTemplate> {
    let role = |id: u128, permissions: &[&str], approval: &[&str], ceiling| RoleTemplate {
        role_template_id: RoleTemplateId::new(Ulid::from_u128(id)),
        tenant_id: tenant(),
        name: format!("Role {id}"),
        permissions: permissions.iter().map(|p| (*p).to_owned()).collect(),
        permissions_with_approval: approval.iter().map(|p| (*p).to_owned()).collect(),
        discount_ceiling_minor: ceiling,
        discount_ceilings: Vec::new(),
        status: if id == 13 {
            EntityStatus::Archived
        } else {
            EntityStatus::Active
        },
        standard_role: None,
    };
    vec![
        role(
            10,
            &["billing.discount.apply", "sales.order.void"],
            &[],
            Some(50_000),
        ),
        role(
            11,
            &["sales.item.open"],
            &["billing.discount.apply"],
            Some(0),
        ),
        role(12, &["reports.takings.view"], &["sales.order.void"], None),
        role(13, &["sales.item.mark_unavailable"], &[], Some(1)),
    ]
}

/// A store's roster under `UNION` with one tenant-wide holder of every role in `roles`.
fn ceiling_at(store: StoreFacts, roles: &[RoleTemplate]) -> Option<i64> {
    let held: Vec<_> = roles
        .iter()
        .map(|role| HeldRole {
            employee_id: EmployeeId::new(Ulid::from_u128(1)),
            role_template_id: role.role_template_id,
            scope: StoreGrantScope::Tenant,
        })
        .collect();
    let document = compile_roster(
        store,
        GrantResolution::Union,
        &employees(),
        roles,
        &held,
        &BTreeMap::new(),
    );
    document
        .staff
        .first()
        .and_then(|member| member.discount_ceiling_minor)
}

#[test]
fn each_store_reads_a_roles_ceiling_in_its_own_currency() {
    // ADR-0303 decision 3: the store's currency's entry, else the old figure, else none; then the
    // highest over the person's roles.
    let mut all = roles();
    all[0].discount_ceilings = vec![
        Money::new(CurrencyCode::INR, 2_500),
        Money::new(CurrencyCode::VND, 150_000),
    ];
    all[2].discount_ceilings = vec![Money::new(CurrencyCode::JPY, 900)];
    let at = |currency| StoreFacts {
        currency,
        ..facts(STORE_A)
    };
    assert_eq!(ceiling_at(at(Some(CurrencyCode::VND)), &all), Some(150_000));
    assert_eq!(ceiling_at(at(Some(CurrencyCode::INR)), &all), Some(2_500));
    assert_eq!(
        ceiling_at(at(Some(CurrencyCode::JPY)), &all),
        Some(50_000),
        "50,000 > 900"
    );
    assert_eq!(
        ceiling_at(at(Some(CurrencyCode::USD)), &all),
        Some(50_000),
        "the old figure"
    );
    assert_eq!(
        ceiling_at(at(None), &all),
        Some(50_000),
        "currency not known"
    );
    let viewer_only = &all[2..3];
    assert_eq!(
        ceiling_at(at(Some(CurrencyCode::JPY)), viewer_only),
        Some(900)
    );
    assert_eq!(ceiling_at(at(Some(CurrencyCode::USD)), viewer_only), None);
}

fn held(employee: u128, role: u128, scope: StoreGrantScope) -> HeldRole {
    HeldRole {
        employee_id: EmployeeId::new(Ulid::from_u128(employee)),
        role_template_id: RoleTemplateId::new(Ulid::from_u128(role)),
        scope,
    }
}

fn permissions_of(
    document: &pos_proto::people::PublishedPermissions,
    code: &str,
) -> Option<Vec<String>> {
    document
        .staff
        .iter()
        .find(|member| member.code == code)
        .map(|member| member.permissions.clone())
}

#[test]
fn overlapping_levels_add_up_under_union_and_narrow_under_most_specific() {
    // A tenant-wide Manager made Cashier of store A.
    let held = [
        held(1, 10, StoreGrantScope::Tenant),
        held(1, 11, StoreGrantScope::Store(store(STORE_A))),
    ];
    let union = compile_roster(
        facts(STORE_A),
        GrantResolution::Union,
        &employees(),
        &roles(),
        &held,
        &BTreeMap::new(),
    );
    let narrow = compile_roster(
        facts(STORE_A),
        GrantResolution::MostSpecific,
        &employees(),
        &roles(),
        &held,
        &BTreeMap::new(),
    );
    assert_eq!(
        permissions_of(&union, "S01"),
        Some(vec![
            "billing.discount.apply".to_owned(),
            "sales.item.open".to_owned(),
            "sales.order.void".to_owned(),
        ])
    );
    assert_eq!(
        permissions_of(&narrow, "S01"),
        Some(vec!["sales.item.open".to_owned()])
    );
    assert_eq!(narrow.staff[0].discount_ceiling_minor, Some(0));
    assert_eq!(
        narrow.staff[0].permissions_with_approval,
        vec!["billing.discount.apply".to_owned()]
    );
}

#[test]
fn manager_at_one_store_and_staff_at_another_is_the_same_under_both() {
    // The owner's example: manager of store A, cashier of store B; and an area manager of region X
    // (a group holding A) who is cashier in region Y (a group holding B). The roster of each store
    // is compiled from the grants that reach it, so each store sees one level only.
    let at_a = [
        held(1, 10, StoreGrantScope::Store(store(STORE_A))),
        held(2, 10, StoreGrantScope::StoreGroup(group(0x51))),
    ];
    let at_b = [
        held(1, 11, StoreGrantScope::Store(store(STORE_B))),
        held(2, 11, StoreGrantScope::StoreGroup(group(0x52))),
    ];
    for (id, reaching) in [(STORE_A, &at_a[..]), (STORE_B, &at_b[..])] {
        let compile = |resolution| {
            compile_roster(
                facts(id),
                resolution,
                &employees(),
                &roles(),
                reaching,
                &BTreeMap::new(),
            )
        };
        assert_eq!(
            compile(GrantResolution::Union),
            compile(GrantResolution::MostSpecific)
        );
    }
}

#[test]
fn two_groups_holding_one_store_add_up_under_both() {
    let held = [
        held(1, 10, StoreGrantScope::StoreGroup(group(0x51))),
        held(1, 12, StoreGrantScope::StoreGroup(group(0x52))),
    ];
    let compile = |resolution| {
        compile_roster(
            facts(STORE_A),
            resolution,
            &employees(),
            &roles(),
            &held,
            &BTreeMap::new(),
        )
    };
    assert_eq!(
        compile(GrantResolution::Union),
        compile(GrantResolution::MostSpecific)
    );
}

#[test]
fn an_archived_narrow_role_narrows_to_nothing_and_never_widens() {
    let held = [
        held(1, 10, StoreGrantScope::Country(CountryCode::VN)),
        held(1, 13, StoreGrantScope::Store(store(STORE_A))),
    ];
    let narrow = compile_roster(
        facts(STORE_A),
        GrantResolution::MostSpecific,
        &employees(),
        &roles(),
        &held,
        &BTreeMap::new(),
    );
    assert_eq!(permissions_of(&narrow, "S01"), Some(Vec::new()));
}

fn any_scope() -> impl Strategy<Value = StoreGrantScope> {
    prop_oneof![
        Just(StoreGrantScope::Tenant),
        Just(StoreGrantScope::Country(CountryCode::VN)),
        (0x51_u128..0x53).prop_map(|id| StoreGrantScope::StoreGroup(group(id))),
        Just(StoreGrantScope::Store(store(STORE_A))),
    ]
}

fn any_held() -> impl Strategy<Value = Vec<HeldRole>> {
    proptest::collection::vec(
        (1_u128..=4, 10_u128..=14, any_scope())
            .prop_map(|(employee, role, scope)| held(employee, role, scope)),
        0..12,
    )
}

/// What an assignment-only tenant has today: each held role as the assignment it was.
fn as_assignments(held: &[HeldRole]) -> Vec<Assignment> {
    held.iter()
        .enumerate()
        .map(|(index, role)| Assignment {
            assignment_id: AssignmentId::new(Ulid::from_u128(1000 + index as u128)),
            tenant_id: tenant(),
            employee_id: role.employee_id,
            scope: match role.scope {
                StoreGrantScope::StoreGroup(group) => AssignmentScope::StoreGroup(group),
                StoreGrantScope::Tenant | StoreGrantScope::Country(_) => AssignmentScope::Tenant,
                StoreGrantScope::Store(store) => AssignmentScope::Store(store),
            },
            role_template_id: role.role_template_id,
            employee_name: None,
            employee_code: None,
        })
        .collect()
}

proptest! {
    /// `UNION` reproduces today's roster exactly, whatever the grants (ADR-0296 decision 1).
    #[test]
    fn union_is_the_pre_grant_compile(held in any_held()) {
        let pins = BTreeMap::from([(
            EmployeeId::new(Ulid::from_u128(1)).to_string(),
            Some("$argon2id$fake".to_owned()),
        )]);
        let today = compile_permissions(store(STORE_A), &employees(), &roles(), &as_assignments(&held), &pins);
        let union = compile_roster(facts(STORE_A), GrantResolution::Union, &employees(), &roles(), &held, &pins);
        prop_assert_eq!(union, today);
    }

    /// `MOST_SPECIFIC` holds each person to `pos-core`'s rule: the roles they keep are exactly
    /// `effective_roles` over their grants.
    #[test]
    fn most_specific_is_the_core_rule(held in any_held()) {
        let narrow = compile_roster(facts(STORE_A), GrantResolution::MostSpecific, &employees(), &roles(), &held, &BTreeMap::new());
        let groups: Vec<StoreGroupId> = (0x51_u128..0x53).map(group).collect();
        let reach = StoreReach { tenant_id: tenant(), country: Some(CountryCode::VN), store_groups: &groups, store_id: store(STORE_A) };
        for member in &narrow.staff {
            let id = member.id.clone().unwrap_or_default();
            let grants: Vec<ScopedGrant<RoleTemplateId, StoreGroupId>> = held
                .iter()
                .filter(|role| role.employee_id.to_string() == id)
                .map(|role| ScopedGrant { role: role.role_template_id, scope: role.scope.in_core(tenant()) })
                .collect();
            let only: Vec<Assignment> = effective_roles(&grants, &reach)
                .into_iter()
                .map(|role| held_assignment(role, &id))
                .collect();
            let expected = compile_permissions(store(STORE_A), &employees(), &roles(), &only, &BTreeMap::new());
            prop_assert_eq!(expected.staff.first().map(|m| &m.permissions), Some(&member.permissions));
            prop_assert_eq!(expected.staff.first().map(|m| m.discount_ceiling_minor), Some(member.discount_ceiling_minor));
        }
    }
}

/// A one-store assignment of `role` to the employee `id`, to compile the core rule's roles alone.
fn held_assignment(role: RoleTemplateId, id: &str) -> Assignment {
    Assignment {
        assignment_id: AssignmentId::new(Ulid::from_u128(1)),
        tenant_id: tenant(),
        employee_id: EmployeeId::new(id.parse::<Ulid>().unwrap_or(Ulid::from_u128(0))),
        scope: AssignmentScope::Store(store(STORE_A)),
        role_template_id: role,
        employee_name: None,
        employee_code: None,
    }
}
