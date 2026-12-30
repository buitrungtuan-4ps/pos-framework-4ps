// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The reconciliation membership query (ADR-0040): which candidate ids the
//! cloud already holds, scoped by tenant and store.

use super::{TENANT_A, TENANT_B, block_on, prepared, seed_row, seed_row_on};
use store_postgres::{ArchiveMonth, DayGapRow, HeldDayRow, StoreGapsRow, StoreResentRow};

/// The event id `seed_row` writes for `seed`.
fn evt(seed: i32) -> String {
    format!("EVT{seed:022}")
}

#[test]
fn present_event_ids_answers_membership_scoped_by_tenant_and_store() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        // Two events for (TENANT_A, store-1); one for a different store; one for a different
        // tenant — none of which must count toward store-1's membership.
        seed_row(&admin, 1, TENANT_A, "store-1")
            .await
            .expect("seed 1");
        seed_row(&admin, 2, TENANT_A, "store-1")
            .await
            .expect("seed 2");
        seed_row(&admin, 3, TENANT_A, "store-2")
            .await
            .expect("seed 3");
        seed_row(&admin, 4, "tenant-b", "store-1")
            .await
            .expect("seed 4");

        let reconcile = store.reconcile();
        // Candidates: 1 and 2 are present for store-1; 3 belongs to store-2; 9 was never written.
        let candidates = vec![evt(1), evt(2), evt(3), evt(9)];
        let present = reconcile
            .present_event_ids(TENANT_A, "store-1", &candidates)
            .await
            .expect("membership query");
        let mut present = present;
        present.sort();
        assert_eq!(
            present,
            vec![evt(1), evt(2)],
            "only ids actually in (TENANT_A, store-1) count — not store-2's, not tenant-b's, \
             and not one that was never written"
        );

        // An empty candidate set is an empty answer and touches nothing.
        let none = reconcile
            .present_event_ids(TENANT_A, "store-1", &[])
            .await
            .expect("empty query");
        assert!(none.is_empty(), "no candidates, no membership");
    });
}

#[test]
fn records_and_lists_reconciliation_runs_scoped_by_tenant_and_store() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let reconcile = store.reconcile();

        // Two runs for (TENANT_A, store-1) at different instants, one for store-2, and one for a
        // different tenant — the last two must not leak into TENANT_A's history.
        reconcile
            .record_reconcile_run("run-1", TENANT_A, "store-1", (10, 3, 0), 1_000)
            .await
            .expect("record run 1");
        reconcile
            .record_reconcile_run("run-2", TENANT_A, "store-1", (8, 0, 0), 2_000)
            .await
            .expect("record run 2");
        reconcile
            .record_reconcile_run("run-3", TENANT_A, "store-2", (5, 5, 0), 1_500)
            .await
            .expect("record run 3");
        reconcile
            .record_reconcile_run("run-4", "tenant-b", "store-1", (9, 9, 0), 3_000)
            .await
            .expect("record run 4");

        // Tenant-wide, newest first: store-1's two runs and store-2's one, ordered by `ran_at`.
        let all = reconcile
            .list_reconcile_runs(TENANT_A, None, 10)
            .await
            .expect("list tenant runs");
        let ids: Vec<&str> = all.iter().map(|row| row.run_id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["run-2", "run-3", "run-1"],
            "TENANT_A's runs only, newest first; tenant-b's run-4 is not present"
        );
        let newest = all.first().expect("a newest run");
        assert_eq!(newest.store_id, "store-1");
        assert_eq!(newest.candidates_offered, 8);
        assert_eq!(newest.missing_found, 0);
        assert_eq!(newest.ran_at, 2_000);

        // Narrowed to one store.
        let store_one = reconcile
            .list_reconcile_runs(TENANT_A, Some("store-1"), 10)
            .await
            .expect("list store-1 runs");
        let ids: Vec<&str> = store_one.iter().map(|row| row.run_id.as_str()).collect();
        assert_eq!(ids, vec!["run-2", "run-1"], "only store-1's runs");

        // The limit caps the page.
        let capped = reconcile
            .list_reconcile_runs(TENANT_A, None, 1)
            .await
            .expect("list capped");
        assert_eq!(capped.len(), 1, "the limit caps the page");
        assert_eq!(
            capped.first().expect("a capped run").run_id,
            "run-2",
            "and keeps the newest"
        );
    });
}

/// ADR-0381: a day's count is its store's alone, its last event is found by id, a day the log holds nothing of
/// counts none, and a day in a month archived for the store is left out.
#[test]
fn a_stores_days_are_counted_without_an_archived_month() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        for (seed, tenant, of, date) in [
            (1, TENANT_A, "store-1", "2026-11-30"),
            (2, TENANT_A, "store-1", "2026-12-01"),
            (3, TENANT_A, "store-1", "2026-12-01"),
            (4, TENANT_A, "store-2", "2026-12-01"),
            (5, TENANT_B, "store-1", "2026-12-01"),
        ] {
            seed_row_on(&admin, seed, tenant, of, date)
                .await
                .expect("seed");
        }
        admin
            .batch_execute(
                "INSERT INTO event_archive_runs \
                     (run_id, tenant_id, store_id, month, events, parts, manifest_key, archived_time_ms) \
                 VALUES ('R1', 'tenant-x', 'store-1', '2026-11-01', 1, 1, 'k', 1)",
            )
            .await
            .expect("archive November");
        let asked: Vec<(String, String)> = [
            ("2026-11-30", evt(1)),
            ("2026-12-01", evt(3)),
            ("2026-12-02", evt(4)),
        ]
        .map(|(date, id)| (date.to_owned(), id))
        .to_vec();
        let day = |date: &str, events, last: Option<&str>| HeldDayRow {
            business_date: date.to_owned(),
            events,
            last_event: last.map(str::to_owned),
        };
        let reconcile = store.reconcile();
        let held = reconcile.held_days(TENANT_A, "store-1", &asked).await;
        assert_eq!(
            held.expect("read"),
            [day("2026-12-01", 2, Some("{}")), day("2026-12-02", 0, None)]
        );
    });
}

/// The days still short are kept once the store has sent again what it can, refreshed, listed by store, and
/// let go of one by one as they are whole.
#[test]
fn the_days_a_store_is_short_of_are_kept_and_let_go_of() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let reconcile = store.reconcile();
        let gap = |date: &str, cloud_events| DayGapRow {
            business_date: date.to_owned(),
            store_events: 10,
            cloud_events,
        };
        let settle = async |of: &'static str, gaps: &[DayGapRow], keep| {
            let settled = reconcile.settle_day_gaps(TENANT_A, of, (gaps, &[]), keep, 5);
            settled.await.expect("settle");
            store.stores_with_day_gaps().await.expect("list")
        };
        let listed = |days, first: &str, last: &str, missing| StoreGapsRow {
            tenant_id: TENANT_A.to_owned(),
            store_id: "store-1".to_owned(),
            days,
            first_day: first.to_owned(),
            last_day: last.to_owned(),
            missing,
        };
        let both = [gap("2026-12-01", 7), gap("2026-12-03", 10)];
        assert_eq!(settle("store-1", &both, false).await, [], "not yet");
        let two = listed(2, "2026-12-01", "2026-12-03", 3);
        assert_eq!(
            settle("store-1", &both, true).await,
            std::slice::from_ref(&two)
        );
        assert_eq!(settle("store-2", &[], true).await, [two], "its own only");
        let less = [gap("2026-12-01", 9)];
        let one = listed(1, "2026-12-01", "2026-12-01", 1);
        assert_eq!(
            settle("store-1", &less, true).await,
            std::slice::from_ref(&one)
        );
        assert_eq!(settle("store-1", &less, false).await, [one], "still short");
        assert_eq!(settle("store-1", &[], false).await, []);
    });
}

/// A month detached to be archived, and not yet recorded as archived, is not compared: its events have only
/// left the log, and a store that has deleted them cannot send them again.
#[test]
fn a_day_in_a_detached_month_is_not_compared() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        let month = ArchiveMonth::new(2025, 3).expect("a month");
        store
            .ensure_month_partition(month, 1_000)
            .await
            .expect("a partition");
        for (seed, date) in [(1, "2025-03-31"), (2, "2025-04-01")] {
            seed_row_on(&admin, seed, TENANT_A, "store-1", date)
                .await
                .expect("seed");
        }
        let asked = [
            ("2025-03-31".to_owned(), evt(1)),
            ("2025-04-01".to_owned(), evt(2)),
        ];
        let reconcile = store.reconcile();
        let compared = async || {
            let held = reconcile.held_days(TENANT_A, "store-1", &asked).await;
            let held = held.expect("read").into_iter();
            held.map(|day| (day.business_date, day.events))
                .collect::<Vec<_>>()
        };
        let april = ("2025-04-01".to_owned(), 1);
        assert_eq!(
            compared().await,
            [("2025-03-31".to_owned(), 1), april.clone()]
        );
        store
            .detach_month_partition(month, 1_000)
            .await
            .expect("detach");
        assert_eq!(compared().await, [april]);
        store.drop_detached_partition(month).await.expect("drop");
    });
}

/// An acknowledged day raises the alert no more and is kept, also once it is too old to be compared. It is new
/// again when it is short of more, and goes when it is whole. A day noticed after the alert was read is not
/// acknowledged with it.
#[test]
fn an_acknowledged_day_is_kept_and_listed_no_more() {
    block_on(async {
        let (store, admin) = prepared().await.expect("prepare the database");
        let reconcile = store.reconcile();
        let gap = |date: &str, cloud_events| DayGapRow {
            business_date: date.to_owned(),
            store_events: 10,
            cloud_events,
        };
        let settle = async |gaps: &[DayGapRow], whole: &[String], at| {
            let settled = reconcile.settle_day_gaps(TENANT_A, "store-1", (gaps, whole), true, at);
            settled.await.expect("settle");
            let stores = store.stores_with_day_gaps().await.expect("list");
            stores.iter().map(|store| store.days).sum::<i64>()
        };
        let kept = async || {
            let rows = admin
                .query(
                    "SELECT business_date::text, acknowledged_reason FROM event_day_gaps ORDER BY 1",
                    &[],
                )
                .await
                .expect("read");
            rows.iter()
                .map(|row| (row.get::<_, String>(0), row.get::<_, Option<String>>(1)))
                .collect::<Vec<_>>()
        };
        let two = [gap("2026-12-01", 7), gap("2026-12-02", 7)];
        assert_eq!(settle(&two[..1], &[], 5).await, 1);
        assert_eq!(settle(&two, &[], 9).await, 2);
        let said = async |tenant, until| {
            let said = store.acknowledge_day_gaps(tenant, "store-1", until, "lost for good", 10);
            said.await.expect("acknowledge")
        };
        assert_eq!(said(TENANT_B, 9).await, 0, "its own tenant only");
        assert_eq!(said(TENANT_A, 5).await, 1, "what had been noticed by then");
        assert_eq!(settle(&two, &[], 11).await, 1, "the other day still stands");

        let first = ("2026-12-01".to_owned(), Some("lost for good".to_owned()));
        assert_eq!(
            settle(&[], &[], 12).await,
            0,
            "neither is compared any more"
        );
        assert_eq!(kept().await, [first], "the answered one is history");
        let worse = [gap("2026-12-01", 6)];
        assert_eq!(settle(&worse, &[], 13).await, 1, "short of more is new");
        assert_eq!(said(TENANT_A, 12).await, 0, "and noticed now");
        assert_eq!(settle(&[], &["2026-12-01".to_owned()], 14).await, 0);
        assert_eq!(kept().await, [], "a whole day needs no answer");
    });
}

/// A run says how many events were sent again, and only those that sent some are read for the alert.
#[test]
fn the_runs_that_sent_events_again_are_read() {
    block_on(async {
        let (store, _admin) = prepared().await.expect("prepare the database");
        let reconcile = store.reconcile();
        for (run, resent, at) in [("R1", 5, 10), ("R2", 0, 20), ("R3", 7, 30)] {
            reconcile
                .record_reconcile_run(run, TENANT_A, "store-1", (9, 0, resent), at)
                .await
                .expect("record");
        }
        let runs = reconcile.list_reconcile_runs(TENANT_A, None, 10).await;
        let resent: Vec<_> = runs
            .expect("list")
            .iter()
            .map(|run| run.events_resent)
            .collect();
        assert_eq!(resent, [7, 0, 5], "newest first");
        let last = StoreResentRow {
            tenant_id: TENANT_A.to_owned(),
            store_id: "store-1".to_owned(),
            events: 7,
            ran_at_ms: 30,
        };
        assert_eq!(store.events_resent_since(11).await.expect("read"), [last]);
    });
}
