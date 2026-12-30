// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The floor and kitchen stores, exercised directly (ADR-0072).

use pos_cloud::floorplan::{
    AreaStore, AreaUpdate, AreaWriteOutcome, NewArea, NewRoutingRule, NewStation, NewTable,
    RoutingRuleId, RoutingRuleStore, StationStore, StationUpdate, TableStore, TableUpdate,
};
use pos_cloud::registry::EntityStatus;
use pos_cloud::version::UpdateOutcome;
use pos_proto::display::GridPosition;
use pos_proto::ids::{AreaId, CourseId, MenuItemId, StationId, StoreId, TableId, TenantId};
use pos_proto::ulid::Ulid;

use crate::{FakeFloor, tenant};

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one end-to-end exercise of both floor seams (area + table CRUD, placement, and \
              tenant/store isolation) reads better as a single narrative than split fixtures"
)]
async fn floor_store_creates_lists_updates_scoped_by_tenant_and_store() {
    let store = FakeFloor::default();
    let mine = tenant();
    let other = TenantId::new(Ulid::from_u128(0xB0B));
    let front = StoreId::new(Ulid::from_u128(0x5701));
    let back = StoreId::new(Ulid::from_u128(0x5702));
    let terrace = AreaId::new(Ulid::from_u128(1));
    let hall = AreaId::new(Ulid::from_u128(2));

    AreaStore::create(
        &store,
        &NewArea {
            area_id: terrace,
            tenant_id: mine,
            store_id: front,
            name: "Terrace".to_owned(),
            parent_area_id: None,
        },
    )
    .await
    .expect("create terrace");
    // A same-id area in another tenant/store must not leak into `mine`'s front-store list.
    AreaStore::create(
        &store,
        &NewArea {
            area_id: hall,
            tenant_id: other,
            store_id: back,
            name: "Hall".to_owned(),
            parent_area_id: None,
        },
    )
    .await
    .expect("create hall");

    let areas = AreaStore::list(&store, mine, front)
        .await
        .expect("list areas");
    assert_eq!(areas.len(), 1);
    assert_eq!(areas[0].record.name, "Terrace");

    // Rename + archive the area, at the version the listing handed out (ADR-0094).
    assert!(matches!(
        AreaStore::update(
            &store,
            &AreaUpdate {
                area_id: terrace,
                tenant_id: mine,
                name: "Front terrace".to_owned(),
                status: EntityStatus::Archived,
                parent_area_id: None,
            },
            &areas[0].etag,
        )
        .await
        .expect("update area"),
        AreaWriteOutcome::Written(_)
    ));
    let terrace_view = AreaStore::get(&store, mine, terrace)
        .await
        .expect("get")
        .expect("present");
    assert_eq!(terrace_view.record.name, "Front terrace");
    assert_eq!(terrace_view.record.status, EntityStatus::Archived);

    // A table carries an optional grid position; create one placed, then move + reseat it.
    let table_one = TableId::new(Ulid::from_u128(10));
    TableStore::create(
        &store,
        &NewTable {
            table_id: table_one,
            tenant_id: mine,
            store_id: front,
            area_id: terrace,
            label: "T1".to_owned(),
            seats: 4,
            position: Some(GridPosition { column: 0, row: 0 }),
        },
    )
    .await
    .expect("create table");

    let tables = TableStore::list(&store, mine, front)
        .await
        .expect("list tables");
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].record.seats, 4);
    assert_eq!(
        tables[0].record.position,
        Some(GridPosition { column: 0, row: 0 })
    );

    assert!(matches!(
        TableStore::update(
            &store,
            &TableUpdate {
                table_id: table_one,
                tenant_id: mine,
                area_id: terrace,
                label: "T1".to_owned(),
                seats: 6,
                position: None,
                status: EntityStatus::Active,
            },
            &tables[0].etag,
        )
        .await
        .expect("update table"),
        UpdateOutcome::Updated(_)
    ));
    let table_view = TableStore::get(&store, mine, table_one)
        .await
        .expect("get")
        .expect("present");
    assert_eq!(table_view.record.seats, 6);
    assert_eq!(table_view.record.position, None, "the table was unplaced");

    // Cross-tenant/store isolation: mine's back store and the other tenant see none of mine's front.
    assert!(
        AreaStore::list(&store, mine, back)
            .await
            .expect("list")
            .is_empty()
    );
    assert!(
        AreaStore::get(&store, other, terrace)
            .await
            .expect("get")
            .is_none()
    );
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one store's stations and routing rules through create, update, list and remove, \
              against the same fake"
)]
async fn kitchen_store_creates_lists_stations_and_removes_routing_rules() {
    let store = FakeFloor::default();
    let mine = tenant();
    let front = StoreId::new(Ulid::from_u128(0x5701));
    let oven = StationId::new(Ulid::from_u128(1));
    let bar = StationId::new(Ulid::from_u128(2));

    StationStore::create(
        &store,
        &NewStation {
            station_id: oven,
            tenant_id: mine,
            store_id: front,
            name: "Oven".to_owned(),
            backup_station_id: Some(bar),
            is_default: true,
            late_after_seconds: Some(240),
            ticket_language: None,
        },
    )
    .await
    .expect("create oven");
    let stations = StationStore::list(&store, mine, front).await.expect("list");
    assert_eq!(stations.len(), 1);

    // Update: drop the backup, keep default off now — at the version the listing handed out.
    assert!(matches!(
        StationStore::update(
            &store,
            &StationUpdate {
                station_id: oven,
                tenant_id: mine,
                name: "Pizza oven".to_owned(),
                backup_station_id: None,
                is_default: false,
                late_after_seconds: None,
                ticket_language: None,
                status: EntityStatus::Active,
            },
            &stations[0].etag,
        )
        .await
        .expect("update"),
        UpdateOutcome::Updated(_)
    ));
    let oven_view = StationStore::get(&store, mine, oven)
        .await
        .expect("get")
        .expect("present");
    assert_eq!(oven_view.record.name, "Pizza oven");
    assert_eq!(oven_view.record.backup_station_id, None);
    assert!(!oven_view.record.is_default);
    assert_eq!(oven_view.record.late_after_seconds, None);

    // Two routing rules — one by item, one by course — then remove one (returns false the 2nd time).
    let item_rule = RoutingRuleId::new(Ulid::from_u128(50));
    let course_rule = RoutingRuleId::new(Ulid::from_u128(51));
    RoutingRuleStore::create(
        &store,
        &NewRoutingRule {
            rule_id: item_rule,
            tenant_id: mine,
            store_id: front,
            station_id: oven,
            menu_item_id: Some(MenuItemId::new(Ulid::from_u128(100))),
            course_id: None,
            sort: 0,
        },
    )
    .await
    .expect("create item rule");
    RoutingRuleStore::create(
        &store,
        &NewRoutingRule {
            rule_id: course_rule,
            tenant_id: mine,
            store_id: front,
            station_id: bar,
            menu_item_id: None,
            course_id: Some(CourseId::new(Ulid::from_u128(200))),
            sort: 1,
        },
    )
    .await
    .expect("create course rule");
    assert_eq!(
        RoutingRuleStore::list(&store, mine, front)
            .await
            .expect("list rules")
            .len(),
        2
    );
    assert!(
        RoutingRuleStore::remove(&store, mine, item_rule)
            .await
            .expect("remove")
    );
    assert!(
        !RoutingRuleStore::remove(&store, mine, item_rule)
            .await
            .expect("remove again"),
        "a rule already removed reports no change"
    );
    assert_eq!(
        RoutingRuleStore::list(&store, mine, front)
            .await
            .expect("list rules")
            .len(),
        1,
        "the course rule remains"
    );
}
