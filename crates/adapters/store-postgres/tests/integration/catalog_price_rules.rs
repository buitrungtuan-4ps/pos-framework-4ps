// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A menu's channel price rules: upsert by (menu, channel, price list), list, delete, tenant
//! isolation (ADR-0292, migration 0117; ADR-0300, migration 0121).

use store_postgres::CatalogPriceRuleRow;

use super::{TENANT_A, TENANT_B, block_on, prepared};

fn rule(tenant: &str, bps: i32) -> CatalogPriceRuleRow {
    CatalogPriceRuleRow {
        tenant_id: tenant.to_owned(),
        menu_id: "menu-1".to_owned(),
        sales_channel: "SALES_CHANNEL_DELIVERY".to_owned(),
        price_list_code: String::new(),
        base_sales_channel: "SALES_CHANNEL_DINE_IN".to_owned(),
        adjust_mode: "PRICE_ADJUST_MODE_PLUS_PERCENT".to_owned(),
        amount: None,
        bps: Some(bps),
        rounding_step: 1_000,
    }
}

#[test]
fn a_rule_is_replaced_by_its_menu_and_channel_listed_and_removed() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("database");
        let catalog = store.catalog();
        catalog
            .upsert_price_rule(&rule(TENANT_A, 1_500))
            .await
            .expect("insert");
        catalog
            .upsert_price_rule(&rule(TENANT_A, 1_800))
            .await
            .expect("replace");
        let listed = catalog.fetch_price_rules(TENANT_A).await.expect("list");
        assert_eq!(listed, vec![rule(TENANT_A, 1_800)]);
        assert!(
            catalog
                .fetch_price_rules(TENANT_B)
                .await
                .expect("list")
                .is_empty()
        );
        assert!(
            !catalog
                .remove_price_rule(TENANT_B, "menu-1", "SALES_CHANNEL_DELIVERY", "")
                .await
                .expect("delete"),
            "another tenant removes nothing"
        );
        assert!(
            catalog
                .remove_price_rule(TENANT_A, "menu-1", "SALES_CHANNEL_DELIVERY", "")
                .await
                .expect("delete")
        );
        assert!(
            catalog
                .fetch_price_rules(TENANT_A)
                .await
                .expect("list")
                .is_empty()
        );
    });
}

#[test]
fn a_price_list_s_rule_sits_beside_the_channel_s_and_is_removed_on_its_own() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("database");
        let catalog = store.catalog();
        let channel = rule(TENANT_A, 1_800);
        let listed = CatalogPriceRuleRow {
            price_list_code: "APP_A".to_owned(),
            bps: Some(2_000),
            ..rule(TENANT_A, 0)
        };
        catalog.upsert_price_rule(&channel).await.expect("channel");
        catalog.upsert_price_rule(&listed).await.expect("list");
        assert_eq!(
            catalog.fetch_price_rules(TENANT_A).await.expect("list"),
            vec![channel.clone(), listed]
        );
        assert!(
            catalog
                .remove_price_rule(TENANT_A, "menu-1", "SALES_CHANNEL_DELIVERY", "APP_A")
                .await
                .expect("delete")
        );
        assert_eq!(
            catalog.fetch_price_rules(TENANT_A).await.expect("list"),
            vec![channel]
        );
    });
}
