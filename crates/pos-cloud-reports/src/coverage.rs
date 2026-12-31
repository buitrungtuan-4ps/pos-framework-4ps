// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! How complete a report is
//! ([ADR-0385](../../../docs/adr/0385-a-report-is-live-says-up-to-when-it-is-complete-and-is-checked-against-the-log.md)
//! decisions 4 to 6): up to when every store in it has reported, and which stores are not whole and why.

use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use pos_cloud_api::auth::admin::AdminStore;
use pos_cloud_api::auth::console_rbac::ConsolePermission;
use pos_cloud_api::console::require_permission;
use pos_cloud_api::response::parse_ulid_fields;
use pos_proto::BusinessDate;
use pos_proto::determinism::ClockSource;
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::time::Timestamp;
use serde::{Deserialize, Serialize};
use store_postgres::StoreReportedRow;
use utoipa::ToSchema;

use crate::dashboard::RollupStore;
use crate::dashboard::rollup::RollupWindow;
use crate::refusal::{rollup_error_response, window_refusal};
use crate::state::ReportsState;

/// How far behind now a store may be and still count as up to date: it speaks once a minute, and its times
/// are 15 seconds on the safe side.
const FRESH_MS: i64 = 3 * 60 * 1_000;

/// How long without contact makes a store offline, as the alert for it has it.
const OFFLINE_MS: i64 = 5 * 60 * 1_000;

/// The most stores named: a person looks at the first, and the count says how many there are.
const NAMED_MAX: usize = 100;

/// Why a store's figures may not be whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NotWhole {
    /// It is in contact and has not said it sent everything for a while.
    Behind,
    /// It has not been in contact for five minutes.
    Offline,
    /// The cloud has its events and is still counting them.
    Counting,
    /// The cloud lost events of a day in the window, and the store cannot send them again (ADR-0381).
    EventsMissing,
    /// The figures of a day in the window are not what the log gives.
    FiguresDiffer,
}

/// A store whose figures may not be whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct StoreNotWhole {
    /// The store.
    pub store_id: String,
    /// Its name.
    pub name: String,
    /// Why.
    pub reason: NotWhole,
    /// Up to when it has reported, in Unix milliseconds, or `null` if it has not said.
    #[schema(required = true)]
    pub reported_until_ms: Option<i64>,
    /// When it was last in contact, in Unix milliseconds.
    #[schema(required = true)]
    pub last_seen_at_ms: Option<i64>,
}

/// How complete a report is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct Coverage {
    /// Whether every store in the report has reported for the whole of its window.
    pub complete: bool,
    /// The time up to which every store has reported, in Unix milliseconds, or `null` where one of them
    /// has not said.
    #[schema(required = true)]
    pub reported_until_ms: Option<i64>,
    /// How many stores the report covers.
    pub stores: u32,
    /// How many more there are that have never been in contact, and so have sold nothing to report.
    pub not_started: u32,
    /// How many stores are not whole.
    pub not_whole_total: u32,
    /// The first 100 of them, by name.
    pub not_whole: Vec<StoreNotWhole>,
}

/// The start of the day two after `date`, in UTC: by then `date` has ended in every time zone, at whatever
/// hour a store's day ends.
fn over_everywhere_ms(date: &str) -> Option<i64> {
    let date: BusinessDate = date.parse().ok()?;
    let start: Timestamp = format!("{date}T00:00:00Z").parse().ok()?;
    Some(start.as_milliseconds_since_epoch() + 2 * 24 * 60 * 60 * 1_000)
}

/// Up to when a store must have reported for a report that ends on `to`, or now where it is open or its last
/// day may still be running.
fn needed_ms(to: Option<&str>, now_ms: i64) -> i64 {
    let fresh = now_ms - FRESH_MS;
    to.and_then(over_everywhere_ms)
        .map_or(fresh, |over| over.min(fresh))
}

/// Why `row` is not whole for a report that needs it up to `needed_ms`, if it is not.
fn not_whole(row: &StoreReportedRow, needed_ms: i64, now_ms: i64) -> Option<NotWhole> {
    let reported = row.sent_until_ms.is_some_and(|until| until >= needed_ms);
    if !reported
        && row
            .last_seen_at_ms
            .is_none_or(|at| at < now_ms - OFFLINE_MS)
    {
        Some(NotWhole::Offline)
    } else if !row.counted {
        Some(NotWhole::Counting)
    } else if !reported {
        Some(NotWhole::Behind)
    } else if !row.days_missing_events.is_empty() {
        Some(NotWhole::EventsMissing)
    } else if !row.days_that_differ.is_empty() {
        Some(NotWhole::FiguresDiffer)
    } else {
        None
    }
}

/// How complete a report over `rows` is that ends on `to`.
#[must_use]
pub fn coverage(rows: &[StoreReportedRow], to: Option<&str>, now_ms: i64) -> Coverage {
    let needed = needed_ms(to, now_ms);
    let count = |of: usize| u32::try_from(of).unwrap_or(u32::MAX);
    let started: Vec<_> = rows
        .iter()
        .filter(|row| row.last_seen_at_ms.is_some() || row.sent_until_ms.is_some())
        .collect();
    let mut stores: Vec<StoreNotWhole> = started
        .iter()
        .filter_map(|row| {
            Some(StoreNotWhole {
                store_id: row.store_id.clone(),
                name: row.name.clone(),
                reason: not_whole(row, needed, now_ms)?,
                reported_until_ms: row.sent_until_ms,
                last_seen_at_ms: row.last_seen_at_ms,
            })
        })
        .collect();
    let not_whole_total = count(stores.len());
    stores.truncate(NAMED_MAX);
    // One store that has not said leaves no time that holds for all of them. `None` is the least of all.
    let reported_until_ms = started.iter().map(|row| row.sent_until_ms).min().flatten();
    Coverage {
        complete: not_whole_total == 0,
        reported_until_ms,
        stores: count(started.len()),
        not_started: count(rows.len() - started.len()),
        not_whole_total,
        not_whole: stores,
    }
}

/// `file` with two more columns, `reported_until` and `complete`: up to when the store has reported, and
/// whether it has for the whole of the row's day. Every export's first column is the business date.
///
/// # Errors
///
/// A `csv::Error` if the file cannot be read or written.
pub fn with_coverage(
    file: &[u8],
    store: Option<&StoreReportedRow>,
    now_ms: i64,
) -> Result<Vec<u8>, csv::Error> {
    let until = store
        .and_then(|row| row.sent_until_ms)
        .and_then(|ms| Timestamp::from_milliseconds_since_epoch(ms).ok())
        .map(|at| at.to_string())
        .unwrap_or_default();
    let whole = |date: &str| {
        store.is_some_and(|row| {
            let of_day = StoreReportedRow {
                days_missing_events: only(&row.days_missing_events, date),
                days_that_differ: only(&row.days_that_differ, date),
                ..row.clone()
            };
            not_whole(&of_day, needed_ms(Some(date), now_ms), now_ms).is_none()
        })
    };
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .from_reader(file);
    let mut writer = csv::Writer::from_writer(Vec::new());
    for (index, record) in reader.records().enumerate() {
        let mut record = record?;
        if index == 0 {
            record.extend(["reported_until", "complete"]);
        } else {
            let complete = whole(record.get(0).unwrap_or_default());
            record.extend([until.as_str(), if complete { "true" } else { "false" }]);
        }
        writer.write_record(&record)?;
    }
    pos_cloud_api::csv_file::finish(writer)
}

fn only(days: &[String], date: &str) -> Vec<String> {
    days.iter().filter(|day| *day == date).cloned().collect()
}

/// What `GET /admin/reports/coverage` is asked.
#[derive(Debug, Clone, Deserialize)]
pub struct CoverageQuery {
    tenant_id: String,
    #[serde(default)]
    store_id: Option<String>,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Option<String>,
}

#[utoipa::path(
    get,
    path = "/admin/reports/coverage",
    extensions(("x-permission" = json!("console.data.read"))),
    security(("session_cookie" = [])),
    params(
        ("tenant_id" = String, Query, description = "The tenant whose report it is (a 26-character ULID)"),
        ("store_id" = Option<String>, Query, description = "The one store the report is about; every active store when absent"),
        ("from" = Option<String>, Query, description = "The first trading day, `YYYY-MM-DD`, inclusive"),
        ("to" = Option<String>, Query, description = "The last trading day, `YYYY-MM-DD`, inclusive"),
    ),
    responses(
        (status = 200, body = Coverage, description = "Up to when every store in the report has reported, \
                                      and the stores that are not whole, each with its reason \
                                      (ADR-0385). No figure"),
        (status = 400, description = "tenant_id is absent or not a ULID, store_id is not one, a date is not \
                                      `YYYY-MM-DD`, or `from` is after `to`", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 401, description = "No session", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 403, description = "The role lacks console.data.read", body = pos_cloud_api::error_schema::ErrorResponse),
        (status = 503, description = "The rollup store is unreachable", body = pos_cloud_api::error_schema::ErrorResponse),
    ),
    tag = "reports",
)]
/// How complete a report is, for the line beside its figures. Read on its own, so that a report whose
/// coverage cannot be read says so and still shows its figures.
pub async fn admin_report_coverage<R, K, C, A, T>(
    State(app): State<ReportsState<R, K, C, A, T>>,
    headers: HeaderMap,
    Query(query): Query<CoverageQuery>,
) -> Response
where
    R: RollupStore + Clone + Send + Sync + 'static,
    K: Clone + Send + Sync + 'static,
    C: ClockSource + Clone + Send + Sync + 'static,
    A: AdminStore + Clone + Send + Sync + 'static,
    T: Clone + Send + Sync + 'static,
{
    if let Err(denied) =
        require_permission(&app.admin, &app.clock, &headers, ConsolePermission::Read).await
    {
        return denied;
    }
    let tenant_id = match parse_ulid_fields([("tenant_id", &query.tenant_id)]) {
        Ok([tenant_id]) => TenantId::new(tenant_id),
        Err(refusal) => return refusal,
    };
    let store_id = match query.store_id.as_deref().filter(|id| !id.is_empty()) {
        None => None,
        Some(id) => match parse_ulid_fields([("store_id", id)]) {
            Ok([store_id]) => Some(StoreId::new(store_id)),
            Err(refusal) => return refusal,
        },
    };
    let window = match RollupWindow::new(query.from, query.to, None) {
        Ok(window) => window,
        Err(error) => return window_refusal(error),
    };
    let now_ms = app.clock.now().as_milliseconds_since_epoch();
    match app.rollups.reported(tenant_id, store_id, &window).await {
        Ok(rows) => {
            let (_, to, _) = window.bounds();
            (StatusCode::OK, Json(coverage(&rows, to, now_ms))).into_response()
        }
        Err(error) => rollup_error_response(&error),
    }
}

#[cfg(test)]
mod tests {
    use store_postgres::StoreReportedRow;

    use super::{NotWhole, coverage, over_everywhere_ms, with_coverage};

    const MINUTE: i64 = 60_000;
    /// 2026-11-10T12:00:00Z.
    const NOW: i64 = 1_794_312_000_000;

    fn store(name: &str, sent_ago: Option<i64>, seen_ago: i64) -> StoreReportedRow {
        StoreReportedRow {
            store_id: name.to_lowercase(),
            name: name.to_owned(),
            last_seen_at_ms: Some(NOW - seen_ago),
            sent_until_ms: sent_ago.map(|ago| NOW - ago),
            counted: true,
            ..StoreReportedRow::default()
        }
    }

    fn reasons(rows: &[StoreReportedRow], to: Option<&str>) -> Vec<NotWhole> {
        let read = coverage(rows, to, NOW);
        read.not_whole.iter().map(|store| store.reason).collect()
    }

    #[test]
    fn a_report_is_complete_up_to_the_store_furthest_behind() {
        let rows = [store("A", Some(MINUTE), 0), store("B", Some(2 * MINUTE), 0)];
        let read = coverage(&rows, None, NOW);
        assert!(read.complete);
        assert_eq!(read.reported_until_ms, Some(NOW - 2 * MINUTE));
        assert_eq!((read.stores, read.not_whole_total), (2, 0));
    }

    #[test]
    fn a_report_that_misses_a_store_is_not_complete_and_says_why() {
        let whole = store("A", Some(MINUTE), 0);
        let mut counting = store("D", Some(MINUTE), 0);
        counting.counted = false;
        let mut lost = store("E", Some(MINUTE), 0);
        lost.days_missing_events = vec!["2026-11-09".to_owned()];
        let mut differs = store("F", Some(MINUTE), 0);
        differs.days_that_differ = vec!["2026-11-09".to_owned()];
        let rows = [
            whole,
            store("B", Some(10 * MINUTE), 0),
            store("C", Some(10 * MINUTE), 10 * MINUTE),
            counting,
            lost,
            differs,
        ];
        let read = coverage(&rows, None, NOW);
        assert!(!read.complete);
        assert_eq!(read.not_whole_total, 5);
        assert_eq!(
            reasons(&rows, None),
            [
                NotWhole::Behind,
                NotWhole::Offline,
                NotWhole::Counting,
                NotWhole::EventsMissing,
                NotWhole::FiguresDiffer,
            ]
        );
    }

    /// A store of a release that does not say leaves no time for the whole report, and one that was never in
    /// contact is no gap: it has sold nothing.
    #[test]
    fn a_store_that_does_not_say_is_behind_and_one_not_started_is_only_counted() {
        let silent = store("A", None, 0);
        let new = StoreReportedRow {
            name: "New".to_owned(),
            counted: true,
            ..StoreReportedRow::default()
        };
        let read = coverage(&[silent, store("B", Some(0), 0), new.clone()], None, NOW);
        assert_eq!((read.stores, read.not_started), (2, 1));
        assert_eq!(read.reported_until_ms, None);
        assert_eq!(read.not_whole[0].reason, NotWhole::Behind);
        assert!(coverage(&[new], None, NOW).complete);
    }

    /// A store that went offline after a day had ended everywhere is whole for that day and not for the next.
    #[test]
    fn a_past_window_needs_a_store_only_until_its_last_day_was_over() {
        let over = over_everywhere_ms("2026-11-07").expect("a date");
        let mut gone = store("A", None, 30 * 60 * MINUTE);
        gone.sent_until_ms = Some(over);
        assert!(reasons(&[gone.clone()], Some("2026-11-07")).is_empty());
        assert_eq!(
            reasons(&[gone.clone()], Some("2026-11-08")),
            [NotWhole::Offline]
        );
        assert_eq!(reasons(&[gone.clone()], None), [NotWhole::Offline]);

        gone.days_missing_events = vec!["2026-11-06".to_owned()];
        let file =
            b"business_date,name,net\n2026-11-06,\"a, b\",1\n2026-11-07,c,2\n2026-11-08,d,3\n";
        let file = with_coverage(file, Some(&gone), NOW).expect("a file");
        let text = String::from_utf8(file).expect("text");
        let rows: Vec<&str> = text.lines().collect();
        assert_eq!(rows[0], "business_date,name,net,reported_until,complete");
        assert!(
            rows[1].starts_with("2026-11-06,\"a, b\",1,2026-11-09T00:00:00"),
            "{text}"
        );
        let complete: Vec<bool> = rows[1..].iter().map(|row| row.ends_with("true")).collect();
        assert_eq!(complete, [false, true, false]);
    }

    #[test]
    fn an_export_of_a_store_nothing_is_known_of_is_not_complete() {
        let file = with_coverage(b"business_date,net\n2026-11-06,1\n", None, NOW);
        let text = String::from_utf8(file.expect("a file")).expect("text");
        assert_eq!(
            text,
            "business_date,net,reported_until,complete\n2026-11-06,1,,false\n"
        );
    }
}
