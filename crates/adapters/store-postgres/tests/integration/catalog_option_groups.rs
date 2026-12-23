// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A modifier group's options and assignments round-trip with the group, are replaced as a whole on
//! an update, and stay inside their tenant (ADR-0291, migration 0116).

use store_postgres::{
    CatalogGroupAssignmentRow, CatalogGroupOptionRow, CatalogModifierGroupRow,
    CatalogModifierGroupWrite, RowUpdate,
};

use super::{TENANT_A, TENANT_B, block_on, prepared};

const GROUP: &str = "group-size";

fn group(tenant: &str) -> CatalogModifierGroupRow {
    CatalogModifierGroupRow {
        modifier_group_id: GROUP.to_owned(),
        tenant_id: tenant.to_owned(),
        name: "Size".to_owned(),
        min_select: 1,
        max_select: 1,
        member_item_ids_json: "[\"item-30\",\"item-40\"]".to_owned(),
        attached_item_ids_json: "[\"item-pizza\"]".to_owned(),
        status: "active".to_owned(),
        version: String::new(),
        pricing_mode: "GROUP_PRICING_MODE_MAX".to_owned(),
        split: true,
        kitchen_only: false,
        name_translations_json: "{\"vi\":\"Cỡ\"}".to_owned(),
    }
}

fn option(item: &str, mode: &str, amount: Option<i64>, sort: i32) -> CatalogGroupOptionRow {
    CatalogGroupOptionRow {
        modifier_group_id: GROUP.to_owned(),
        menu_item_id: item.to_owned(),
        price_mode: mode.to_owned(),
        price_amount: amount,
        price_bps: None,
        preselected: sort == 0,
        max_quantity: 1,
        sort,
        allocation_price: None,
    }
}

fn assignment(item: &str, min_select: Option<i32>) -> CatalogGroupAssignmentRow {
    CatalogGroupAssignmentRow {
        modifier_group_id: GROUP.to_owned(),
        menu_item_id: item.to_owned(),
        min_select,
        max_select: None,
        sort: 2,
        option_overrides_json: "[]".to_owned(),
    }
}

#[test]
fn options_and_assignments_round_trip_and_are_replaced_whole() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("database");
        let catalog = store.catalog();
        let row = group(TENANT_A);
        let options = [
            option("item-30", "OPTION_PRICE_MODE_INHERIT", None, 0),
            option(
                "item-40",
                "OPTION_PRICE_MODE_ITEM_PLUS_AMOUNT",
                Some(50_000),
                1,
            ),
        ];
        let assignments = [assignment("item-pizza", Some(0))];
        let version = catalog
            .insert_modifier_group(CatalogModifierGroupWrite {
                group: &row,
                options: &options,
                assignments: &assignments,
            })
            .await
            .expect("insert");

        let listed = catalog.fetch_modifier_groups(TENANT_A).await.expect("list");
        let [only] = listed.as_slice() else {
            panic!("one group, got {}", listed.len());
        };
        assert_eq!(only.pricing_mode, "GROUP_PRICING_MODE_MAX");
        assert!(only.split);
        let (read_options, read_assignments) = catalog
            .fetch_modifier_group_links(TENANT_A)
            .await
            .expect("links");
        assert_eq!(read_options, options.to_vec());
        assert_eq!(read_assignments, assignments.to_vec());

        // An update replaces both lists as a whole: one option left, no assignment.
        let fewer = [option(
            "item-40",
            "OPTION_PRICE_MODE_FIXED",
            Some(70_000),
            0,
        )];
        let outcome = catalog
            .set_modifier_group(
                CatalogModifierGroupWrite {
                    group: &row,
                    options: &fewer,
                    assignments: &[],
                },
                &version,
            )
            .await
            .expect("update");
        assert!(matches!(outcome, RowUpdate::Updated(_)));
        let (read_options, read_assignments) = catalog
            .fetch_modifier_group_links(TENANT_A)
            .await
            .expect("links");
        assert_eq!(read_options, fewer.to_vec());
        assert!(read_assignments.is_empty());

        // A stale version changes nothing, links included.
        let stale = catalog
            .set_modifier_group(
                CatalogModifierGroupWrite {
                    group: &row,
                    options: &options,
                    assignments: &assignments,
                },
                &version,
            )
            .await
            .expect("stale update");
        assert!(matches!(stale, RowUpdate::VersionMismatch));
        let (read_options, _) = catalog
            .fetch_modifier_group_links(TENANT_A)
            .await
            .expect("links");
        assert_eq!(read_options, fewer.to_vec());

        // Another tenant sees none of it.
        let (other_options, other_assignments) = catalog
            .fetch_modifier_group_links(TENANT_B)
            .await
            .expect("links");
        assert!(other_options.is_empty() && other_assignments.is_empty());
    });
}
