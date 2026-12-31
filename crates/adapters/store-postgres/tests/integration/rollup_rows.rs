// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The rollup kept in rows (ADR-0305).

use pos_ports::event_store::LogPosition;
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::ulid::Ulid;
use store_postgres::{
    ArchiveMonth, ArchiveRunRow, RollupDayColumn, RollupDayText, RollupKeptText, RollupRowsWrite,
    RollupWriteError,
};

use super::{block_on, prepared};

fn tenant() -> TenantId {
    TenantId::new(Ulid::from_u128(0x7E))
}

fn store() -> StoreId {
    StoreId::new(Ulid::from_u128(0x57))
}

fn day(date: &str, revenue: Option<&str>) -> RollupDayText {
    RollupDayText {
        business_date: date.to_owned(),
        activity: Some(format!(r#"{{"business_date":"{date}"}}"#)),
        revenue: revenue.map(str::to_owned),
        cash: None,
        vendors: None,
    }
}

fn bill(id: &str, date: &str, total: i64) -> RollupKeptText {
    RollupKeptText {
        kind: "BILL".to_owned(),
        kept_id: id.to_owned(),
        business_date: date.to_owned(),
        value: format!(r#"{{"total":{total}}}"#),
    }
}

/// Where the event `id` stands.
fn at(id: &str) -> LogPosition {
    LogPosition {
        position: 3,
        event_id: format!("{id:0<26}").parse().expect("a ULID"),
    }
}

/// A pass from nothing that changes no row.
fn nothing() -> RollupRowsWrite {
    RollupRowsWrite {
        loaded_cursor: None,
        cursor: at("01A"),
        head: "{}".to_owned(),
        days_inserted: Vec::new(),
        days_updated: Vec::new(),
        kept_inserted: Vec::new(),
        kept_updated: Vec::new(),
        kept_deleted: Vec::new(),
        folded_ids: Vec::new(),
        packed_day: None,
    }
}

fn first_pass() -> RollupRowsWrite {
    RollupRowsWrite {
        loaded_cursor: None,
        cursor: at("01A"),
        head: "{}".to_owned(),
        days_inserted: vec![
            day("2026-12-01", Some(r#"{"net":1}"#)),
            day("2026-12-02", None),
        ],
        kept_inserted: vec![bill("B1", "2026-12-01", 10), bill("B2", "2026-12-02", 20)],
        ..nothing()
    }
}

/// A first pass inserts the head, days and kept rows; a second, from the cursor it wrote, changes
/// and deletes them; another tenant sees none of it.
#[test]
fn a_pass_writes_its_rows_and_cursor_together() {
    block_on(async {
        let (pg, _admin) = prepared().await.expect("prepare the database");
        let rollups = pg.rollups();
        assert_eq!(
            rollups
                .head_cursor(tenant(), store())
                .await
                .expect("cursor"),
            None
        );
        rollups
            .write_rows(tenant(), store(), &first_pass())
            .await
            .expect("first pass");
        assert_eq!(
            rollups
                .head_cursor(tenant(), store())
                .await
                .expect("cursor"),
            Some(at("01A"))
        );

        let second = RollupRowsWrite {
            loaded_cursor: Some(at("01A")),
            cursor: at("01B"),
            head: r#"{"x":1}"#.to_owned(),
            days_updated: vec![day("2026-12-02", Some(r#"{"net":2}"#))],
            kept_updated: vec![bill("B2", "2026-12-02", 21)],
            kept_deleted: vec![("BILL".to_owned(), "B1".to_owned())],
            ..nothing()
        };
        rollups
            .write_rows(tenant(), store(), &second)
            .await
            .expect("second pass");
        let head = rollups
            .load_head(tenant(), store())
            .await
            .expect("head")
            .expect("a row");
        assert_eq!(head, r#"{"x": 1}"#);
        let cursor = rollups.head_cursor(tenant(), store()).await;
        assert_eq!(cursor.expect("cursor"), Some(at("01B")));
        let keys = [
            ("BILL".to_owned(), "B1".to_owned()),
            ("BILL".to_owned(), "B2".to_owned()),
        ];
        let kept = rollups
            .load_kept(tenant(), store(), Some(&keys))
            .await
            .expect("kept");
        let mut expected = bill("B2", "2026-12-02", 21);
        expected.value = r#"{"total": 21}"#.to_owned();
        assert_eq!(kept, vec![expected]);
        let dates = ["2026-12-02".to_owned(), "2026-12-09".to_owned()];
        let days = rollups
            .load_days(tenant(), store(), Some(&dates))
            .await
            .expect("days");
        let revenue: Vec<_> = days.iter().map(|day| day.revenue.as_deref()).collect();
        assert_eq!(revenue, [Some(r#"{"net": 2}"#)]);

        let other = TenantId::new(Ulid::from_u128(0x7F));
        assert_eq!(
            rollups.head_cursor(other, store()).await.expect("cursor"),
            None
        );
        assert!(
            rollups
                .load_days(other, store(), None)
                .await
                .expect("days")
                .is_empty()
        );
    });
}

/// A write from a stale cursor, or one that creates a row already there, writes nothing at all.
#[test]
fn a_stale_or_partial_pass_writes_nothing() {
    block_on(async {
        let (pg, _admin) = prepared().await.expect("prepare the database");
        let rollups = pg.rollups();
        rollups
            .write_rows(tenant(), store(), &first_pass())
            .await
            .expect("first pass");
        let stale = RollupRowsWrite {
            loaded_cursor: Some(at("01Z")),
            cursor: at("01B"),
            head: "{}".to_owned(),
            ..nothing()
        };
        let refused = rollups.write_rows(tenant(), store(), &stale).await;
        assert!(
            matches!(refused, Err(RollupWriteError::Conflict(_))),
            "{refused:?}"
        );
        let partial = RollupRowsWrite {
            loaded_cursor: Some(at("01A")),
            cursor: at("01B"),
            head: r#"{"x":1}"#.to_owned(),
            kept_inserted: vec![bill("B3", "2026-12-02", 30), bill("B1", "2026-12-01", 99)],
            ..nothing()
        };
        let refused = rollups.write_rows(tenant(), store(), &partial).await;
        assert!(
            matches!(refused, Err(RollupWriteError::Conflict(_))),
            "{refused:?}"
        );
        let kept = rollups
            .load_kept(tenant(), store(), None)
            .await
            .expect("kept");
        assert_eq!(kept.len(), 2, "the refused pass inserted nothing");
        assert_eq!(
            rollups
                .head_cursor(tenant(), store())
                .await
                .expect("cursor"),
            Some(at("01A"))
        );
    });
}

/// A read selects one column's days in range, newest `limit`, oldest first; the newest day is per
/// column; and retention deletes kept rows more than the kept days older than the newest day.
#[test]
fn reads_select_a_column_by_range_and_retention_counts_back_from_the_newest_day() {
    block_on(async {
        let (pg, admin) = prepared().await.expect("prepare the database");
        let rollups = pg.rollups();
        let write = RollupRowsWrite {
            loaded_cursor: None,
            cursor: at("01A"),
            head: "{}".to_owned(),
            days_inserted: vec![
                day("2026-12-01", Some("1")),
                day("2026-12-03", Some("3")),
                day("2026-12-05", None),
                day("2026-12-10", Some("10")),
            ],
            kept_inserted: vec![
                bill("B1", "2026-12-01", 1),
                bill("B3", "2026-12-03", 3),
                bill("B10", "2026-12-10", 10),
            ],
            ..nothing()
        };
        rollups
            .write_rows(tenant(), store(), &write)
            .await
            .expect("write");

        let read = |from, to, limit| {
            let rollups = rollups.clone();
            async move {
                rollups
                    .read_days(
                        tenant(),
                        store(),
                        RollupDayColumn::Revenue,
                        (from, to),
                        limit,
                    )
                    .await
                    .expect("read")
                    .into_iter()
                    .map(|(date, json)| format!("{date}={json}"))
                    .collect::<Vec<_>>()
            }
        };
        assert_eq!(read(None, None, 2).await, ["2026-12-03=3", "2026-12-10=10"]);
        assert_eq!(
            read(Some("2026-12-02"), Some("2026-12-09"), 90).await,
            ["2026-12-03=3"]
        );
        assert_eq!(
            rollups
                .newest_day(tenant(), store(), RollupDayColumn::Activity)
                .await
                .expect("newest"),
            Some("2026-12-10".to_owned())
        );
        assert_eq!(
            rollups
                .newest_day(tenant(), store(), RollupDayColumn::Cash)
                .await
                .expect("newest"),
            None
        );

        // An old bill counted today is kept: a box that sends old bills sends their voids after them.
        let pruned = rollups.prune_kept(tenant(), store(), 7).await;
        assert_eq!(pruned.expect("prune"), 0);
        admin
            .batch_execute("UPDATE rollup_kept SET update_time = now() - interval '8 days'")
            .await
            .expect("a week goes by");
        // Seven days back from 2026-12-10 is 2026-12-03: the bill of the 1st goes, the 3rd stays.
        assert_eq!(
            rollups
                .prune_kept(tenant(), store(), 7)
                .await
                .expect("prune"),
            1
        );
        let kept: Vec<String> = rollups
            .load_kept(tenant(), store(), None)
            .await
            .expect("kept")
            .into_iter()
            .map(|row| row.kept_id)
            .collect();
        assert_eq!(kept.len(), 2);
        assert!(!kept.contains(&"B1".to_owned()));
    });
}

/// A reset empties the store's rows and no other's, and a pass that was at work writes nothing (ADR-0357
/// decision 1).
#[test]
fn a_reset_empties_the_store_and_a_pass_at_work_conflicts() {
    block_on(async {
        let (pg, _admin) = prepared().await.expect("prepare the database");
        let rollups = pg.rollups();
        let other = StoreId::new(Ulid::from_u128(0x58));
        for at in [store(), other] {
            rollups
                .write_rows(tenant(), at, &first_pass())
                .await
                .expect("first pass");
        }
        assert!(rollups.reset(tenant(), store()).await.expect("reset"));

        for (at, days) in [(store(), 0), (other, 2)] {
            let read = rollups.load_days(tenant(), at, None).await.expect("days");
            assert_eq!(read.len(), days);
            let kept = rollups.load_kept(tenant(), at, None).await.expect("kept");
            assert_eq!(kept.len(), days);
            let cursor = rollups.head_cursor(tenant(), at).await.expect("cursor");
            assert_eq!(cursor.is_some(), days > 0);
        }
        let at_work = RollupRowsWrite {
            loaded_cursor: Some(at("01A")),
            cursor: at("01B"),
            head: "{}".to_owned(),
            ..nothing()
        };
        let written = rollups.write_rows(tenant(), store(), &at_work).await;
        assert!(
            matches!(written, Err(RollupWriteError::Conflict(_))),
            "{written:?}"
        );
        rollups
            .write_rows(tenant(), store(), &first_pass())
            .await
            .expect("the next pass starts from nothing");
    });
}

/// A store with a month out of the log is not reset until the month is restored and held (ADR-0357
/// decisions 2 and 3).
#[test]
fn a_store_with_a_month_out_of_the_log_is_not_reset() {
    block_on(async {
        let (pg, admin) = prepared().await.expect("prepare the database");
        let rollups = pg.rollups();
        let month = ArchiveMonth::new(2026, 1).expect("a month");
        rollups
            .write_rows(tenant(), store(), &first_pass())
            .await
            .expect("first pass");
        pg.record_archive_run(&ArchiveRunRow {
            run_id: "RUN1".to_owned(),
            tenant_id: tenant().to_string(),
            store_id: store().to_string(),
            month,
            events: 1,
            parts: 1,
            manifest_key: "m".to_owned(),
            max_receipt_number: None,
            archived_time_ms: 1,
        })
        .await
        .expect("record");
        let reset = async || rollups.reset(tenant(), store()).await.expect("answers");

        assert!(!reset().await, "archived");
        pg.hold_month(month, "2999-01-01").await.expect("hold");
        assert!(!reset().await, "being restored");
        pg.stamp_restored(month, 5).await.expect("stamp");
        pg.hold_month(month, "2020-01-01").await.expect("hold");
        pg.stamp_restored(month, 5).await.expect("stamp");
        assert!(!reset().await, "held until a day that has passed");
        pg.hold_month(month, "2999-01-01").await.expect("hold");
        pg.stamp_restored(month, 5).await.expect("stamp");
        admin
            .batch_execute("CREATE TABLE events_p_2025_12 (LIKE events)")
            .await
            .expect("a month taken out and not recorded yet");
        assert!(!reset().await, "a month is detached");
        admin
            .batch_execute("DROP TABLE events_p_2025_12")
            .await
            .expect("drop");
        let days = rollups
            .load_days(tenant(), store(), None)
            .await
            .expect("days");
        assert_eq!(days.len(), 2, "a refused reset changes nothing");
        assert!(reset().await, "restored and held");
        pg.mark_archive_run_deleted("RUN1", 9)
            .await
            .expect("delete");
        assert!(!reset().await, "its archive is gone for good");
    });
}
