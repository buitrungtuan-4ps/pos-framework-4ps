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

use bench::{Bench, Event, day};
use pos_cloud_reports::dashboard::projection::RollupError;
use pos_proto::BusinessDate;
use store_postgres::ArchiveMonth;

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
