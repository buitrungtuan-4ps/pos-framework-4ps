// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A report counts every event once, against a real PostgreSQL
//! ([ADR-0384](../../../docs/adr/0384-a-report-counts-an-event-once-by-its-id.md)): whatever is lost, sent
//! again, late or rebuilt, and with several projectors at work.
//!
//! Gated behind the `integration` feature, with the database the `store-postgres` suite uses:
//!
//! ```text
//! DATABASE_URL="host=localhost port=5432 user=pos password=pos dbname=poscloud" \
//!     cargo test -p pos-cloud --features integration --test reports_exact_store_postgres
//! ```
//!
//! Every id is fresh, so a test reads only its own store.

#![cfg(feature = "integration")]

#[path = "reports_exact/bench.rs"]
mod bench;

use bench::{Bench, Event, TOTAL, day};
use pos_cloud_reports::coverage::{NotWhole, coverage};
use pos_cloud_reports::dashboard::check::Verdict;
use pos_cloud_reports::dashboard::projection::RollupError;
use pos_proto::BusinessDate;
use store_postgres::{ArchiveMonth, ArchiveRunRow};

/// Held by the test that takes a month out of the log and by the one that resets a store: a reset is refused
/// while any month is on its way out (ADR-0357).
static MONTHS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tokio::test]
async fn events_lost_and_sent_again_are_counted_once() {
    let bench = Bench::new().await;
    let sent: Vec<Event> = (0..20).map(|n| bench.settle(2, n)).collect();
    bench.send(&sent).await;
    assert_eq!(bench.pass(3).await.expect("pass"), (20, 0));
    bench.lose(&sent[5..12]).await;
    bench.send(&sent[5..12]).await;
    bench.send(&[bench.settle(3, 40)]).await;
    assert_eq!(bench.pass(3).await.expect("pass"), (1, 7));
    assert_eq!(bench.figures().await, [day(2, 20, 20), day(3, 1, 1)]);
    assert_eq!(bench.id_rows().await, 2, "the day that ended is one row");
    // The joined day still knows its ids, the highest of all among them.
    let highest = bench.settle(3, 40);
    let again = [sent[0].clone(), highest];
    bench.lose(&again).await;
    bench.send(&again).await;
    assert_eq!(bench.pass(512).await.expect("pass"), (0, 2));
    assert_eq!(bench.figures().await, [day(2, 20, 20), day(3, 1, 1)]);
}

/// A clock that ran ahead leaves every later id on one day, which never ends: its rows are joined by their
/// number, and none holds more than 4,096 ids.
#[tokio::test]
async fn a_day_that_never_ends_keeps_few_rows_and_knows_every_id() {
    let bench = Bench::new().await;
    let sent: Vec<Event> = (0..5_000).map(|n| bench.settle(2, n)).collect();
    bench.send(&sent[..4_600]).await;
    bench.pass(4_600).await.expect("pass");
    assert_eq!(bench.id_rows().await, 1);
    bench.send(&sent[4_600..]).await;
    bench.pass(1).await.expect("pass");
    assert!(bench.id_rows().await <= 260, "{}", bench.id_rows().await);
    bench.lose(&sent).await;
    bench.send(&sent).await;
    assert_eq!(bench.pass(512).await.expect("pass"), (0, 5_000));
    assert_eq!(bench.figures().await, [day(2, 5_000, 5_000)]);
}

#[tokio::test]
async fn an_id_stored_under_two_business_dates_is_counted_once() {
    for page in [1, 512] {
        let bench = Bench::new().await;
        let first = bench.settle(2, 1);
        let mut again = first.clone();
        again.business_date = BusinessDate::from_ymd(2026, 11, 3).expect("a date");
        bench.send(&[first, again]).await;
        assert_eq!(bench.pass(page).await.expect("pass"), (1, 1), "page {page}");
        assert_eq!(bench.figures().await, [day(2, 1, 1)]);
    }
}

/// Six projectors over one store: a pass that lost the race writes nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn projectors_at_work_together_count_an_event_once() {
    let bench = Bench::new().await;
    let sent: Vec<Event> = (0..200).map(|n| bench.settle(2, n)).collect();
    bench.send(&sent).await;
    let race = tokio::join!(
        bench.pass(7),
        bench.pass(7),
        bench.pass(7),
        bench.pass(7),
        bench.pass(7),
        bench.pass(7)
    );
    for lost in [race.0, race.1, race.2, race.3, race.4, race.5] {
        assert!(
            matches!(lost, Ok(_) | Err(RollupError::Conflict(_))),
            "{lost:?}"
        );
    }
    while bench.pass(7).await.expect("pass") != (0, 0) {}
    assert_eq!(bench.figures().await, [day(2, 200, 200)]);
}

/// The process stops between the figures and the end of the transaction: a constraint that refuses the last
/// write stands in for it.
#[tokio::test]
async fn a_pass_that_stops_half_way_leaves_neither_figures_nor_cursor() {
    let bench = Bench::new().await;
    bench.send(&[bench.settle(2, 1)]).await;
    let refusal = format!("stop_{}", bench.store.to_string().to_lowercase());
    bench
        .run(&format!(
            "ALTER TABLE rollup_folded ADD CONSTRAINT {refusal} CHECK (store_id <> '{}')",
            bench.store
        ))
        .await;
    bench.pass(512).await.expect_err("the write is refused");
    assert!(bench.figures().await.is_empty());
    bench
        .run(&format!(
            "ALTER TABLE rollup_folded DROP CONSTRAINT {refusal}"
        ))
        .await;
    assert_eq!(bench.pass(512).await.expect("pass"), (1, 0));
    assert_eq!(bench.figures().await, [day(2, 1, 1)]);
}

#[tokio::test]
async fn a_late_event_of_a_closed_day_is_counted_in_its_day_once() {
    let bench = Bench::new().await;
    let late = bench.settle(2, 7);
    bench.send(&[bench.settle(2, 1), bench.settle(3, 20)]).await;
    bench.pass(512).await.expect("pass");
    for _ in 0..2 {
        bench.send(core::slice::from_ref(&late)).await;
        bench.pass(512).await.expect("pass");
    }
    assert_eq!(bench.figures().await, [day(2, 2, 2), day(3, 1, 1)]);
}

/// A rebuild counts from the start while the store goes on selling, and beside another projector.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rebuild_beside_live_events_ends_at_the_same_figures() {
    let _months = MONTHS.lock().await;
    let bench = Bench::new().await;
    let sent: Vec<Event> = (0..60).map(|n| bench.settle(2, n)).collect();
    bench.send(&sent[..30]).await;
    bench.pass(4).await.expect("pass");
    let live = async {
        for event in &sent[30..] {
            bench.send(core::slice::from_ref(event)).await;
        }
    };
    let rebuild = async {
        bench.reset().await;
        for _ in 0..10 {
            let _ = bench.pass(4).await;
        }
    };
    let other = async {
        for _ in 0..10 {
            let _ = bench.pass(4).await;
        }
    };
    tokio::join!(live, rebuild, other);
    while bench.pass(512).await.expect("pass").0 > 0 {}
    assert_eq!(bench.figures().await, [day(2, 60, 60)]);
}

/// A month leaves the log only once its events are counted, and one of them that is sent again afterwards is
/// stored but not counted again.
#[tokio::test]
async fn a_month_leaves_after_it_is_counted_and_is_not_counted_again() {
    let _months = MONTHS.lock().await;
    let mut bench = Bench::new().await;
    bench.year = 2031;
    let month = ArchiveMonth::new(2031, 11).expect("a month");
    let made = bench.pg.ensure_month_partition(month, 5_000).await;
    made.expect("a partition");
    let sent = [bench.settle(2, 1), bench.settle(2, 2)];
    bench.send(&sent[..1]).await;
    bench.pass(512).await.expect("pass");
    bench.send(&sent[1..]).await;
    let detach = async || bench.pg.detach_month_partition(month, 5_000).await;
    assert!(!detach().await.expect("asks"), "an event is still to count");
    bench.pass(512).await.expect("pass");
    assert!(detach().await.expect("detaches"));
    let dropped = bench.pg.drop_detached_partition(month).await;
    dropped.expect("drop");

    bench.send(&sent).await;
    assert_eq!(bench.pass(512).await.expect("pass"), (0, 2));
    let figures = bench.figures().await;
    assert_eq!((figures[0].1, figures[0].2), (2, 2));
}

/// A replaced box sends an old bill in one batch and its void in the next, after newer days were counted.
#[tokio::test]
async fn a_void_after_an_old_bill_that_came_late_is_not_missed() {
    let bench = Bench::new().await;
    bench.send(&[bench.settle(20, 90)]).await;
    bench.pass(512).await.expect("pass");
    bench.send(&[bench.settle(2, 1), bench.settle(2, 2)]).await;
    bench.pass(512).await.expect("pass");
    bench.send(&[bench.void(2, 3, 1)]).await;
    bench.pass(512).await.expect("pass");
    assert_eq!(bench.figures().await, [day(2, 3, 1), day(20, 1, 1)]);
}

/// A store is listed while its log is past its cursor, though no registry row names it.
#[tokio::test]
async fn a_store_is_to_count_while_its_log_is_ahead() {
    let bench = Bench::new().await;
    let listed = async || {
        let stores = bench.pg.list_stores_to_count().await.expect("list");
        stores.contains(&(bench.tenant, bench.store))
    };
    assert!(!listed().await);
    bench.send(&[bench.settle(2, 1)]).await;
    assert!(listed().await);
    bench.pass(512).await.expect("pass");
    assert!(!listed().await);
}

/// A closed day is due until it was checked, and again once it is written (ADR-0385 decision 7).
#[tokio::test]
async fn a_closed_day_is_checked_once_and_again_when_it_changes() {
    let bench = Bench::new().await;
    bench.send(&[bench.settle(2, 1), bench.settle(3, 20)]).await;
    bench.pass(512).await.expect("pass");
    // The store has traded on the 3rd, so the 2nd is closed; the 3rd is over everywhere on the 5th.
    let closed = "2026-11-02".to_owned();
    assert_eq!(bench.due("2026-11-04").await, [closed.clone()]);
    assert_eq!(bench.due("2026-11-05").await.len(), 2);
    let checked = bench.check(2).await;
    assert_eq!((checked.verdict, checked.events), (Verdict::Equal, 2));
    assert!(bench.due("2026-11-04").await.is_empty());

    bench.send(&[bench.settle(2, 5)]).await;
    bench.pass(512).await.expect("pass");
    assert_eq!(bench.due("2026-11-04").await, [closed.clone()]);
    assert_eq!(bench.check(2).await.verdict, Verdict::Equal);

    let window = (Some("2026-11-02"), Some("2026-11-02"));
    let rollups = bench.pg.rollups();
    let asked = rollups.ask_check(bench.tenant, bench.store, window).await;
    assert_eq!(asked.expect("ask"), 1);
    assert_eq!(bench.due("2026-11-04").await, [closed]);
}

/// A figure that is not what the log gives is named, stands until a rebuild, and is gone after it.
#[tokio::test]
async fn a_damaged_figure_is_found_and_a_rebuild_clears_it() {
    let _months = MONTHS.lock().await;
    let bench = Bench::new().await;
    bench.send(&[bench.settle(2, 1), bench.settle(3, 20)]).await;
    bench.pass(512).await.expect("pass");
    bench
        .run(&format!(
            "UPDATE rollup_days SET revenue = jsonb_set(revenue, '{{net}}', '1') \
             WHERE store_id = '{}' AND business_date = '2026-11-02'",
            bench.store
        ))
        .await;
    let Verdict::Differs(figures) = bench.check(2).await.verdict else {
        panic!("the damage is not found");
    };
    assert_eq!(figures.len(), 1, "{figures:?}");
    assert_eq!(figures[0].figure, "revenue.net");
    assert_eq!(
        (&figures[0].reported, &figures[0].from_log),
        (&1.into(), &TOTAL.into())
    );
    let differs = async || {
        let stores = bench.pg.rollups().stores_with_differences().await;
        let store = bench.store.to_string();
        stores
            .expect("read")
            .iter()
            .any(|row| row.store_id == store)
    };
    assert!(differs().await);
    bench.reset().await;
    assert!(!differs().await);
    bench.pass(512).await.expect("pass");
    assert_eq!(bench.check(2).await.verdict, Verdict::Equal);
}

/// What a day owes to the days around it is no difference: a bill voided the day after, a void a week later, and
/// an event stored twice under two dates.
#[tokio::test]
async fn a_day_corrected_by_a_later_one_is_equal_to_the_log() {
    let bench = Bench::new().await;
    let mut twice = bench.settle(2, 9);
    bench
        .send(&[bench.settle(2, 1), bench.settle(2, 2), twice.clone()])
        .await;
    twice.business_date = BusinessDate::from_ymd(2026, 11, 3).expect("a date");
    bench
        .send(&[bench.void(3, 20, 1), twice, bench.void(7, 40, 2)])
        .await;
    bench.pass(1).await.expect("pass");
    assert_eq!(bench.figures().await[0], day(2, 3, 1));
    let near = bench.check(3).await;
    assert_eq!(near.verdict, Verdict::Equal);
    let far = bench.check(2).await;
    assert_eq!(far.verdict, Verdict::Equal);
    assert!(far.events > near.events, "it had to look further");
}

/// An event the log has lost makes the report differ; where a month of the store was archived, that cannot be
/// told apart from what left on purpose.
#[tokio::test]
async fn a_loss_differs_and_with_an_archived_month_it_cannot_be_checked() {
    let bench = Bench::new().await;
    let sent = [bench.settle(2, 1), bench.settle(2, 2)];
    bench.send(&sent).await;
    bench.pass(512).await.expect("pass");
    bench.lose(&sent[..1]).await;
    assert!(matches!(bench.check(2).await.verdict, Verdict::Differs(_)));
    let run = ArchiveRunRow {
        run_id: bench.store.to_string(),
        tenant_id: bench.tenant.to_string(),
        store_id: bench.store.to_string(),
        month: ArchiveMonth::new(2025, 1).expect("a month"),
        events: 1,
        parts: 1,
        manifest_key: "m".to_owned(),
        max_receipt_number: None,
        archived_time_ms: 1,
    };
    bench.pg.record_archive_run(&run).await.expect("record");
    let verdict = bench.check(2).await.verdict;
    assert!(
        matches!(verdict, Verdict::CannotBeChecked(_)),
        "{verdict:?}"
    );
    let stores = bench.pg.rollups().stores_with_differences().await;
    let store = bench.store.to_string();
    assert!(
        stores
            .expect("read")
            .iter()
            .all(|row| row.store_id != store)
    );
}

/// A store counts as reported up to an instant only once its events until then are counted (ADR-0385
/// decision 4), and an archived one is no part of the chain's report.
#[tokio::test]
async fn a_store_has_reported_once_what_it_sent_is_counted() {
    let bench = Bench::new().await;
    let (tenant, store) = (bench.tenant, bench.store);
    let registry = bench.pg.registry();
    registry
        .insert_store(&store.to_string(), &tenant.to_string(), None, "Bench")
        .await
        .expect("a store");
    let sent = bench.settle(2, 1);
    bench.send(core::slice::from_ref(&sent)).await;
    let trees = bench.pg.config_trees();
    trees
        .record_seen(tenant, store, None, 90_000)
        .await
        .expect("contact");
    trees
        .record_all_sent((tenant, store), 80_000, Some(sent.event_id))
        .await
        .expect("it says so");
    let read = async || {
        let rows = bench
            .pg
            .rollups()
            .stores_reported(tenant, None, (None, None));
        coverage(&rows.await.expect("read"), None, 100_000)
    };
    let before = read().await;
    assert_eq!(before.not_whole.len(), 1);
    assert_eq!(before.not_whole[0].reason, NotWhole::Counting);
    bench.pass(512).await.expect("pass");
    let after = read().await;
    assert!(after.complete, "{after:?}");
    assert_eq!(after.reported_until_ms, Some(80_000));

    bench
        .run(&format!(
            "UPDATE stores SET status = 'archived' WHERE store_id = '{store}'"
        ))
        .await;
    assert_eq!(read().await.stores, 0);
}
