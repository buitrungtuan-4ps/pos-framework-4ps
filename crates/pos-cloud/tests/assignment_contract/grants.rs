// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The grants half of the [`AssignmentStore`] contract (ADR-0296, migration 0118): a store's read
//! lists the active grants that reach it, a country's by the country given, a group's by its
//! membership; one active grant per person, role and scope; a revoke hides it and allows it again;
//! a tenant that never chose resolves by union; nothing crosses a tenant.

use pos_cloud::people::{AssignmentStore, AssignmentStoreError, EmployeeId, RoleTemplateId};
use pos_cloud::registry::EntityStatus;
use pos_cloud::store_groups::{StoreGroup, StoreGroupId, StoreGroupStore};
use pos_cloud::version::UpdateOutcome;
use pos_cloud_people::grants::{GrantId, GrantResolution, NewGrant, StoreGrantScope};
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::locale::CountryCode;
use pos_proto::ulid::Ulid;

/// Runs every grant rule against `store`. Every id is `seed` plus a small number.
#[expect(
    clippy::too_many_lines,
    reason = "one contract, read top to bottom: each step builds on the rows the one before wrote"
)]
pub(crate) async fn grants_hold<A, G>(store: &A, groups: &G, seed: u128)
where
    A: AssignmentStore + Sync,
    G: StoreGroupStore + Sync,
{
    let id = |n: u128| Ulid::from_u128(seed + 0x7000 + n);
    let (mine, other) = (TenantId::new(id(1)), TenantId::new(id(2)));
    let (north, south) = (StoreId::new(id(3)), StoreId::new(id(4)));
    let airport = StoreGroupId::new(id(5));
    let (alice, bao) = (EmployeeId::new(id(6)), EmployeeId::new(id(7)));
    let lead = RoleTemplateId::new(id(8));
    let created = groups
        .create_group(&StoreGroup {
            group_id: airport,
            tenant_id: mine,
            name: "Airport".to_owned(),
            status: EntityStatus::Active,
        })
        .await
        .expect("create the group");
    match groups
        .set_members(mine, airport, &[north], &created)
        .await
        .expect("set the membership")
    {
        UpdateOutcome::Updated(_) => {}
        other => panic!("the membership write applies: {other:?}"),
    }
    let grant = |n: u128, employee_id, scope| NewGrant {
        grant_id: GrantId::new(id(0x10 + n)),
        tenant_id: mine,
        employee_id,
        role_template_id: lead,
        scope,
        created_by: "01J000000000000000000ADM1N".to_owned(),
    };
    let grants = [
        grant(1, alice, StoreGrantScope::Tenant),
        grant(2, alice, StoreGrantScope::Country(CountryCode::VN)),
        grant(3, bao, StoreGrantScope::StoreGroup(airport)),
        grant(4, bao, StoreGrantScope::Store(south)),
    ];
    for written in &grants {
        store.grant(written).await.expect("grant");
    }
    let reaching = |rows: Vec<pos_cloud_people::grants::Grant>| {
        let mut ids: Vec<GrantId> = rows.iter().map(|row| row.grant_id).collect();
        ids.sort_unstable();
        ids
    };

    let north_vn = store
        .list_grants_for_store(mine, north, Some(CountryCode::VN))
        .await
        .expect("read");
    assert_eq!(
        reaching(north_vn),
        vec![grants[0].grant_id, grants[1].grant_id, grants[2].grant_id],
        "the tenant's, the country's and the group's reach a Vietnamese member"
    );
    let south_none = store
        .list_grants_for_store(mine, south, None)
        .await
        .expect("read");
    assert_eq!(
        reaching(south_none),
        vec![grants[0].grant_id, grants[3].grant_id],
        "a store with no country is reached by no country grant"
    );

    let refused = store.grant(&grant(9, alice, StoreGrantScope::Tenant)).await;
    assert!(
        matches!(refused, Err(AssignmentStoreError::AlreadyAssigned(_))),
        "one active grant per person, role and scope"
    );

    let read = store
        .get_grant(mine, grants[1].grant_id)
        .await
        .expect("read")
        .expect("it exists");
    assert_eq!(
        read.scope(),
        Some(StoreGrantScope::Country(CountryCode::VN))
    );
    assert!(
        store
            .revoke_grant(mine, grants[1].grant_id, "admin")
            .await
            .expect("revoke")
    );
    assert!(
        !store
            .revoke_grant(mine, grants[1].grant_id, "admin")
            .await
            .expect("revoke")
    );
    assert!(
        store
            .get_grant(mine, grants[1].grant_id)
            .await
            .expect("read")
            .is_none()
    );
    assert_eq!(
        store
            .list_grants(mine, Some(alice))
            .await
            .expect("read")
            .len(),
        1
    );
    store
        .grant(&grant(5, alice, StoreGrantScope::Country(CountryCode::VN)))
        .await
        .expect("a revoked grant may be granted again");

    assert!(
        store
            .list_grants(other, None)
            .await
            .expect("read")
            .is_empty()
    );
    assert!(
        store
            .get_grant(other, grants[0].grant_id)
            .await
            .expect("read")
            .is_none()
    );

    assert_eq!(
        store.grant_resolution(mine).await.expect("read"),
        GrantResolution::Union
    );
    store
        .set_grant_resolution(mine, GrantResolution::MostSpecific, "admin")
        .await
        .expect("write");
    assert_eq!(
        store.grant_resolution(mine).await.expect("read"),
        GrantResolution::MostSpecific
    );
    assert_eq!(
        store.grant_resolution(other).await.expect("read"),
        GrantResolution::Union
    );
}
