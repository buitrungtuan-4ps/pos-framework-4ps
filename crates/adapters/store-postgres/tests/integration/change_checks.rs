// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Checks of a chain's pending changes: one at work at a time, what they keep, and what never applies
//! them (ADR-0382).

use store_postgres::{
    ChangeCountRow, CheckProgressRow, FoundChangeRow, NewChangeCheckRow, PostgresChangeChecks,
    UncheckedStoreRow,
};

use super::{TENANT_A, TENANT_B, block_on, prepared};

const FIRST: &str = "01CHECKFIRSTAAAAAAAAAAAAAA";
const SECOND: &str = "01CHECKSECONDAAAAAAAAAAAAA";

async fn start(checks: &PostgresChangeChecks, id: &str, tenant_id: &str) -> bool {
    let stores = ["s1", "s2", "s3"].map(str::to_owned);
    checks
        .start(&NewChangeCheckRow {
            id,
            tenant_id,
            brand_id: None,
            country_code: Some("JP"),
            group_id: None,
            store_id: None,
            nodes: &["tax".to_owned(), "menu".to_owned()],
            stores: &stores,
            created_by: "admin-1",
        })
        .await
        .expect("start")
}

fn change(id: &str, node: &str) -> FoundChangeRow {
    FoundChangeRow {
        id: id.to_owned(),
        node: node.to_owned(),
        change: Some(("digest".to_owned(), 2)),
        refusal: None,
    }
}

async fn record(checks: &PostgresChangeChecks, id: &str, store: &str, found: &[FoundChangeRow]) {
    checks
        .record((TENANT_A, id, store), None, found)
        .await
        .expect("record");
}

/// A second start finds the first at work and changes nothing, another chain's is its own, and one that
/// waits at READY is replaced with everything it found.
#[test]
fn one_check_is_at_work_in_a_chain_and_a_new_one_replaces_the_one_that_waits() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        let checks = store.change_checks();
        assert!(start(&checks, FIRST, TENANT_A).await);
        assert!(!start(&checks, SECOND, TENANT_A).await, "one at a time");
        assert!(start(&checks, "01CHECKOTHERAAAAAAAAAAAAAA", TENANT_B).await);
        assert_eq!(checks.at_work().await.expect("at work").len(), 2);

        assert!(
            !checks.finish(TENANT_A, FIRST).await.expect("finish"),
            "stores are left to compare"
        );
        for (at, store) in ["s1", "s2", "s3"].iter().enumerate() {
            record(&checks, FIRST, store, &[change(&format!("a{at}"), "tax")]).await;
        }
        assert!(checks.finish(TENANT_A, FIRST).await.expect("finish"));

        assert!(start(&checks, SECOND, TENANT_A).await);
        let newest = checks.newest(TENANT_A).await.expect("read").expect("one");
        assert_eq!(
            (newest.id.as_str(), newest.status.as_str()),
            (SECOND, "CHECKING")
        );
        assert_eq!(
            (newest.country_code.as_deref(), newest.brand_id),
            (Some("JP"), None),
            "it keeps what it was asked for"
        );
        let left: i64 = admin
            .query_one(
                "SELECT (SELECT count(*) FROM scheduled_publishes WHERE release_id = $1) \
                 + (SELECT count(*) FROM release_stores WHERE release_id = $1) \
                 + (SELECT count(*) FROM releases WHERE id = $1)",
                &[&FIRST],
            )
            .await
            .expect("count")
            .get(0);
        assert_eq!(left, 0, "nothing of the replaced check is kept");
    });
}

/// Two starts at the same moment: one wins.
#[test]
fn two_starts_at_once_leave_one_check() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let checks = store.change_checks();
        let (first, second) = tokio::join!(
            start(&checks, FIRST, TENANT_A),
            start(&checks, SECOND, TENANT_A)
        );
        assert!(first != second, "{first} and {second}");
    });
}

/// What a check found is never due, and the release routes' reads do not see a check.
#[test]
fn what_a_check_found_is_never_applied() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let checks = store.change_checks();
        assert!(start(&checks, FIRST, TENANT_A).await);
        record(&checks, FIRST, "s1", &[change("a1", "tax")]).await;
        let far = 4_000_000_000_000;
        let scheduled = store.scheduled_publishes();
        assert!(scheduled.due_stores(far).await.expect("due").is_empty());
        assert!(
            scheduled
                .due(TENANT_A, "s1", far)
                .await
                .expect("due")
                .is_empty()
        );
        assert!(!scheduled.came_due(0, far).await.expect("came due"));
        let releases = store.config_releases();
        assert!(
            releases
                .list_for_tenant(TENANT_A)
                .await
                .expect("list")
                .is_empty()
        );
        assert!(
            releases
                .fetch_one(TENANT_A, FIRST)
                .await
                .expect("read")
                .is_none()
        );
        assert!(releases.in_flight().await.expect("in flight").is_empty());
    });
}

/// The counts and the pages hold what each store was recorded with, a store is recorded once, and the
/// stores left are the ones not recorded, with whether the registry still holds them active.
#[test]
fn a_check_counts_and_pages_what_it_found() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        admin
            .batch_execute(&format!(
                "INSERT INTO stores (store_id, tenant_id, name, status) VALUES \
                 ('s2', '{TENANT_A}', 'Two', 'active'), ('s3', '{TENANT_A}', 'Three', 'archived')"
            ))
            .await
            .expect("stores");
        let checks = store.change_checks();
        assert!(start(&checks, FIRST, TENANT_A).await);
        let both = [change("a1", "tax"), change("a2", "menu")];
        record(&checks, FIRST, "s1", &both).await;
        record(&checks, FIRST, "s1", &[change("a3", "tax")]).await;
        let left = checks.unchecked(TENANT_A, FIRST, 4).await.expect("left");
        let expected = [("s2", true), ("s3", false)].map(|(id, active)| UncheckedStoreRow {
            store_id: id.to_owned(),
            active,
        });
        assert_eq!(left, expected);

        let refused = FoundChangeRow {
            change: None,
            refusal: Some("no rate".to_owned()),
            ..change("a4", "tax")
        };
        record(&checks, FIRST, "s2", &[refused]).await;
        checks
            .record((TENANT_A, FIRST, "s3"), Some("STORE_ARCHIVED"), &[])
            .await
            .expect("record");

        let (progress, nodes) = checks.counts(TENANT_A, FIRST, &[]).await.expect("counts");
        let all = CheckProgressRow {
            stores: 3,
            checked: 3,
            refused: 1,
            changed: 1,
        };
        assert_eq!(progress, all);
        let count = |node: &str, changed, refused| ChangeCountRow {
            node: node.to_owned(),
            changed,
            refused,
        };
        assert_eq!(nodes, [count("menu", 1, 0), count("tax", 1, 1)]);
        let (progress, nodes) = checks
            .counts(TENANT_A, FIRST, &["tax", "menu"])
            .await
            .expect("counts");
        assert_eq!(
            (progress.changed, nodes.len()),
            (0, 0),
            "a withheld node counts nowhere"
        );

        let page = async |node, after| {
            let rows = checks.stores((TENANT_A, FIRST), node, after, 1).await;
            rows.expect("a page")
                .into_iter()
                .map(|row| (row.store_id, row.fields, row.refusal))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            page(Some("tax"), "").await,
            [("s1".to_owned(), Some(2), None)]
        );
        let second = ("s2".to_owned(), None, Some("no rate".to_owned()));
        assert_eq!(page(Some("tax"), "s1").await, [second]);
        assert!(page(Some("tax"), "s2").await.is_empty());
        let archived = ("s3".to_owned(), None, Some("STORE_ARCHIVED".to_owned()));
        assert_eq!(page(None, "").await, [archived]);
    });
}
