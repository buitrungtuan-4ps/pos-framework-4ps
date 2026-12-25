// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The rollup kept in rows (ADR-0305, migration 0124).

use pos_proto::ids::{StoreId, TenantId};
use pos_proto::ulid::Ulid;
use store_postgres::{
    RollupDayColumn, RollupDayText, RollupKeptText, RollupRowsWrite, RollupWriteError,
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

fn first_pass() -> RollupRowsWrite {
    RollupRowsWrite {
        loaded_cursor: None,
        cursor: Some("01A".to_owned()),
        head: "{}".to_owned(),
        days_inserted: vec![
            day("2026-12-01", Some(r#"{"net":1}"#)),
            day("2026-12-02", None),
        ],
        kept_inserted: vec![bill("B1", "2026-12-01", 10), bill("B2", "2026-12-02", 20)],
        ..RollupRowsWrite::default()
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
            Some(Some("01A".to_owned()))
        );

        let second = RollupRowsWrite {
            loaded_cursor: Some(Some("01A".to_owned())),
            cursor: Some("01B".to_owned()),
            head: r#"{"x":1}"#.to_owned(),
            days_updated: vec![day("2026-12-02", Some(r#"{"net":2}"#))],
            kept_updated: vec![bill("B2", "2026-12-02", 21)],
            kept_deleted: vec![("BILL".to_owned(), "B1".to_owned())],
            ..RollupRowsWrite::default()
        };
        rollups
            .write_rows(tenant(), store(), &second)
            .await
            .expect("second pass");
        let (cursor, head) = rollups
            .load_head(tenant(), store())
            .await
            .expect("head")
            .expect("a row");
        assert_eq!(
            (cursor.as_deref(), head.as_str()),
            (Some("01B"), r#"{"x": 1}"#)
        );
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
            loaded_cursor: Some(None),
            cursor: Some("01B".to_owned()),
            head: "{}".to_owned(),
            ..RollupRowsWrite::default()
        };
        let refused = rollups.write_rows(tenant(), store(), &stale).await;
        assert!(
            matches!(refused, Err(RollupWriteError::Conflict(_))),
            "{refused:?}"
        );
        let partial = RollupRowsWrite {
            loaded_cursor: Some(Some("01A".to_owned())),
            cursor: Some("01B".to_owned()),
            head: r#"{"x":1}"#.to_owned(),
            kept_inserted: vec![bill("B3", "2026-12-02", 30), bill("B1", "2026-12-01", 99)],
            ..RollupRowsWrite::default()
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
            Some(Some("01A".to_owned()))
        );
    });
}

/// A read selects one column's days in range, newest `limit`, oldest first; the newest day is per
/// column; and retention deletes kept rows more than the kept days older than the newest day.
#[test]
fn reads_select_a_column_by_range_and_retention_counts_back_from_the_newest_day() {
    block_on(async {
        let (pg, _admin) = prepared().await.expect("prepare the database");
        let rollups = pg.rollups();
        let write = RollupRowsWrite {
            loaded_cursor: None,
            cursor: Some("01A".to_owned()),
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
            ..RollupRowsWrite::default()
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
