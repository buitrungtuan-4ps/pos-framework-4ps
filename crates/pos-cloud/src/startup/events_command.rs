// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `pos-cloud events restore <YYYY-MM> <hold-until YYYY-MM-DD>`: an operator brings an archived
//! month back into the log and keeps it hot until the date given
//! ([ADR-0308](../../../../docs/adr/0308-events-stay-hot-for-a-configured-time-then-a-month-is-archived.md)
//! decision 6). Run on the cloud's host with the same `POS_CLOUD_CONFIG` as the server.

use pos_cloud::clock::SystemClock;
use pos_cloud::event_archive::restore::restore_month;
use pos_proto::determinism::ClockSource;
use store_postgres::{ArchiveMonth, PostgresStore};

/// Runs the command when `args` names it, or answers `None` for a boot.
pub(crate) async fn command(args: &[String]) -> Option<Result<(), Box<dyn std::error::Error>>> {
    let (Some("events"), Some("restore")) = (
        args.get(1).map(String::as_str),
        args.get(2).map(String::as_str),
    ) else {
        return None;
    };
    Some(restore(args.get(3), args.get(4)).await)
}

/// `YYYY-MM` as a month.
fn parse_month(text: &str) -> Result<ArchiveMonth, Box<dyn std::error::Error>> {
    let (year, month) = text
        .split_once('-')
        .ok_or("the month is written YYYY-MM, for example 2031-01")?;
    Ok(ArchiveMonth::new(year.parse()?, month.parse()?)?)
}

async fn restore(
    month: Option<&String>,
    hold_until: Option<&String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let (Some(month), Some(hold_until)) = (month, hold_until) else {
        return Err("usage: pos-cloud events restore <YYYY-MM> <hold-until YYYY-MM-DD>".into());
    };
    let month = parse_month(month)?;
    if hold_until.parse::<pos_proto::BusinessDate>().is_err() {
        return Err("the hold date is written YYYY-MM-DD".into());
    }
    let config = super::load_config()?;
    let blobs = super::artifact_store(&config)
        .ok_or("no [artifacts] object store is configured, so there is no archive to restore")?;
    let store = PostgresStore::connect(&config.database_url).map_err(|error| error.to_string())?;
    super::bring_schema_up(&store).await?;
    let now = SystemClock.now().as_milliseconds_since_epoch();
    let lock = config.event_archive.lock_timeout_ms;
    let restored = restore_month(&store, &blobs, month, hold_until, now, lock).await?;
    tracing::info!(
        month = %month.first_day(),
        hold_until = %hold_until,
        runs = restored.runs,
        events_read = restored.events_read,
        events_appended = restored.events_appended,
        "restored the month into the log"
    );
    Ok(())
}
