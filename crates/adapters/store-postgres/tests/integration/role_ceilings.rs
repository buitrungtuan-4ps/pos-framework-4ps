// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A role's ceilings by currency, `role_templates.discount_ceilings` (migration 0123,
//! [ADR-0303](../../../../../docs/adr/0303-a-roles-discount-ceiling-is-set-per-currency.md)).

use super::{block_on, prepared};
use store_postgres::{RoleTemplateWrite, RowUpdate};

const ROLE: &str = "01ROLE00000000000000000CE1";

/// The list round-trips as its JSON text, an older write keeps it, a newer one replaces it, and the
/// column refuses anything that is not a list.
#[test]
fn ceilings_by_currency_round_trip_and_an_older_write_keeps_them() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let people = store.people();
        let list = r#"[{"currency_code":"INR","amount_minor":2500}]"#;
        let write = RoleTemplateWrite {
            name: "Cashier",
            permissions_json: r#"["billing.discount.apply"]"#,
            permissions_with_approval_json: "[]",
            discount_ceiling_minor: Some(100_000),
            discount_ceilings_json: Some(list),
        };
        let version = people
            .insert_role(ROLE, "tenant-a", &write)
            .await
            .expect("insert");
        let read = |people: store_postgres::PostgresPeople| async move {
            people
                .fetch_role_template("tenant-a", ROLE)
                .await
                .expect("read")
                .expect("the role")
        };
        let row = read(people.clone()).await;
        let json = |text: &str| serde_json::from_str::<serde_json::Value>(text).expect("JSON");
        assert_eq!(json(&row.discount_ceilings_json), json(list));
        assert_eq!(row.discount_ceiling_minor, Some(100_000));

        // The older write, which knows no list, keeps it.
        let RowUpdate::Updated(version) = people
            .set_role_template(
                "tenant-a", ROLE, "Till", "[]", "[]", "active", None, &version,
            )
            .await
            .expect("an older update")
        else {
            panic!("the older update applies");
        };
        let row = read(people.clone()).await;
        assert_eq!(row.name, "Till");
        assert!(row.discount_ceilings_json.contains("INR"), "kept");
        assert_eq!(row.discount_ceiling_minor, None);

        // A newer write with a list replaces it.
        let replaced = RoleTemplateWrite {
            discount_ceilings_json: Some("[]"),
            ..write
        };
        let updated = people
            .update_role("tenant-a", ROLE, &replaced, "active", &version)
            .await
            .expect("a newer update");
        assert!(matches!(updated, RowUpdate::Updated(_)));
        assert_eq!(read(people.clone()).await.discount_ceilings_json, "[]");

        // Not a list: refused by the column.
        let object = RoleTemplateWrite {
            name: "Object",
            discount_ceilings_json: Some(r#"{"INR":2500}"#),
            ..write
        };
        assert!(
            people
                .insert_role("01ROLE00000000000000000CE2", "tenant-a", &object)
                .await
                .is_err()
        );
    });
}
