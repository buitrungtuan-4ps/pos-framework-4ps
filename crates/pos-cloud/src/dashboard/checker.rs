// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The job that holds each closed day's figures against the log
//! ([ADR-0385](../../../../docs/adr/0385-a-report-is-live-says-up-to-when-it-is-complete-and-is-checked-against-the-log.md)
//! decision 7).
//!
//! Once an hour, so that each country's night is its own, it checks the days that have closed or were
//! written again since. Every minute it looks for days a person asked for. It runs on one node, and checks
//! two days at a time: it is never in a hurry, and its reads share the disk with ingest.

use core::future::Future;
use core::num::NonZeroUsize;
use core::time::Duration;

use pos_cloud_reports::dashboard::check::{Verdict, check_day};
use pos_proto::determinism::ClockSource;
use store_postgres::{DayToCheck, PostgresRollups};

use crate::bounded::bounded;

/// How often it looks for days a person asked for.
const ASKED_EVERY: Duration = Duration::from_secs(60);
/// After how many of those it looks for every day that is due.
const ALL_EVERY: u32 = 60;
/// How many days it checks at a time.
const CONCURRENCY: NonZeroUsize = NonZeroUsize::MIN.saturating_add(1);
/// How many days one read names.
const PAGE: i64 = 500;

/// What one pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CheckReport {
    /// Days checked.
    pub days: u64,
    /// Events read for them.
    pub events: u64,
    /// Days whose figures are not what the log gives.
    pub differ: u64,
    /// Days whose check failed; they stay due.
    pub failed: u64,
}

/// Checks the days that are due, or only those a person asked for.
///
/// # Errors
///
/// A message if the days cannot be listed.
pub async fn check_due(
    rollups: &PostgresRollups,
    kept_days: u32,
    now_ms: i64,
    asked_only: bool,
) -> Result<CheckReport, String> {
    let mut report = CheckReport::default();
    let today = crate::event_archive::policy::civil_from_days(now_ms.div_euclid(86_400_000));
    let today = format!("{:04}-{:02}-{:02}", today.0, today.1, today.2);
    loop {
        let due = rollups.days_to_check(&today, asked_only, PAGE).await;
        let due = due.map_err(|error| error.to_string())?;
        let (named, failed) = (due.len(), report.failed);
        let checks = due.into_iter().map(|day| async move {
            let checked = check_day(rollups, &day, kept_days, now_ms).await;
            (day, checked)
        });
        bounded(checks, CONCURRENCY, |(day, checked)| match checked {
            Ok(checked) => {
                report.days += 1;
                report.events += checked.events;
                report.differ += u64::from(say(&day, &checked.verdict));
            }
            Err(error) => {
                report.failed += 1;
                tracing::error!(store_id = %day.store, business_date = day.business_date, %error, "checking a day's figures failed; it stays due");
            }
        })
        .await;
        // A day that failed is named again by the next read, so a pass ends there.
        if i64::try_from(named).is_ok_and(|named| named < PAGE) || report.failed > failed {
            return Ok(report);
        }
    }
}

/// Logs a day that is not equal, by the names of its figures and not their values, and says whether it
/// differs.
fn say(day: &DayToCheck, verdict: &Verdict) -> bool {
    let names = |figures: &[pos_cloud_reports::dashboard::check::Figure]| {
        let names: Vec<_> = figures
            .iter()
            .map(|figure| figure.figure.as_str())
            .collect();
        names.join(", ")
    };
    match verdict {
        Verdict::Differs(figures) => {
            tracing::error!(store_id = %day.store, business_date = day.business_date, figures = names(figures), "a day's figures are not what the log gives");
            true
        }
        Verdict::CannotBeChecked(figures) => {
            tracing::warn!(store_id = %day.store, business_date = day.business_date, figures = names(figures), "a day's figures cannot be checked: the log no longer reaches back to the store's first event");
            false
        }
        Verdict::Equal | Verdict::Gone => false,
    }
}

/// Runs the checks until `shutdown` resolves.
pub async fn run<C, H>(
    rollups: PostgresRollups,
    kept_days: u32,
    clock: C,
    health: H,
    shutdown: impl Future<Output = ()>,
) where
    C: ClockSource,
    H: crate::health::TaskHealthStore,
{
    tokio::pin!(shutdown);
    let mut tick: u32 = 0;
    loop {
        let all = tick.is_multiple_of(ALL_EVERY);
        tick = tick.wrapping_add(1);
        let now_ms = clock.now().as_milliseconds_since_epoch();
        let pass = tokio::select! {
            biased;
            () = &mut shutdown => return,
            pass = check_due(&rollups, kept_days, now_ms, !all) => pass,
        };
        let done = match &pass {
            Ok(report) => *report,
            Err(error) => {
                tracing::error!(%error, "listing the days to check failed; the next pass tries again");
                CheckReport::default()
            }
        };
        if done.days > 0 {
            tracing::info!(
                days = done.days,
                events = done.events,
                differ = done.differ,
                failed = done.failed,
                "checked closed days against the log"
            );
        }
        let detail = crate::health::tick_detail(
            pass.is_ok() && done.failed == 0,
            ASKED_EVERY.as_secs(),
            serde_json::json!({ "days": done.days, "differ": done.differ, "failed": done.failed }),
        );
        if let Err(error) = health
            .record_tick(crate::health::REPORT_CHECK, clock.now(), &detail)
            .await
        {
            tracing::warn!(%error, "recording the report check's health failed");
        }
        tokio::select! {
            biased;
            () = &mut shutdown => return,
            () = tokio::time::sleep(ASKED_EVERY) => {}
        }
    }
}
