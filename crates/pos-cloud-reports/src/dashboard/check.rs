// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A closed day's figures held against the log
//! ([ADR-0385](../../../../docs/adr/0385-a-report-is-live-says-up-to-when-it-is-complete-and-is-checked-against-the-log.md)
//! decision 7).
//!
//! The day is folded again from its events by the folds the reports use, up to the event its row was read
//! at. A day needs what was open before it, and a later day may correct it, so the replay takes the days
//! around it: one on each side, then as many as bills are kept, then the whole log. A day found equal at any
//! step is equal. The replay does not read the ids the reports counted: it leaves out a repeated one itself.

use std::collections::{BTreeMap, HashSet};

use pos_ports::event_store::LogPosition;
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::ids::EventId;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use store_postgres::{DayToCheck, DifferenceRow, PostgresRollups, ReplayOrder};

use super::projection::{RollupError, StoredRollups, fold_all};
use super::rows::{DayRow, RollupRows};
use crate::persistence::{day_row, store_error};

/// The most figures a difference names: enough to see what kind it is.
const FIGURES_MAX: usize = 20;

/// One figure that differs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Figure {
    /// Where it is, such as `revenue.net`.
    pub figure: String,
    /// What the report has.
    pub reported: Value,
    /// What the log gives.
    pub from_log: Value,
}

/// What a check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The figures are what the log gives.
    Equal,
    /// They are not, and the log holds every event of the store.
    Differs(Vec<Figure>),
    /// They are not, and the log no longer reaches back to the store's first event.
    CannotBeChecked(Vec<Figure>),
    /// The store was reset in the meantime: the day will be due again once it is counted.
    Gone,
}

/// One day's check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    /// What it found.
    pub verdict: Verdict,
    /// How many events it read.
    pub events: u64,
}

/// The figures in which `reported` and `from_log` differ, at most [`FIGURES_MAX`].
#[must_use]
pub fn differences(reported: &DayRow, from_log: &DayRow) -> Vec<Figure> {
    let leaves = |day: &DayRow| {
        let mut found = BTreeMap::new();
        let value = serde_json::to_value(day).unwrap_or_default();
        collect(&value, String::new(), &mut found);
        found
    };
    let (reported, from_log) = (leaves(reported), leaves(from_log));
    let names: std::collections::BTreeSet<&String> =
        reported.keys().chain(from_log.keys()).collect();
    names
        .into_iter()
        .filter(|name| reported.get(*name) != from_log.get(*name))
        .take(FIGURES_MAX)
        .map(|name| Figure {
            figure: name.clone(),
            reported: reported.get(name).cloned().unwrap_or_default(),
            from_log: from_log.get(name).cloned().unwrap_or_default(),
        })
        .collect()
}

/// Every single value in `value` by its path. An empty list or object holds no figure.
fn collect(value: &Value, path: String, into: &mut BTreeMap<String, Value>) {
    let at = |name: &str| {
        if path.is_empty() {
            name.to_owned()
        } else {
            format!("{path}.{name}")
        }
    };
    match value {
        Value::Object(fields) => {
            for (name, field) in fields {
                collect(field, at(name), into);
            }
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                collect(item, at(&index.to_string()), into);
            }
        }
        Value::Null => {}
        single => {
            into.insert(path, single.clone());
        }
    }
}

/// Events folded once more, each id once.
#[derive(Default)]
struct Refold {
    state: StoredRollups,
    seen: HashSet<EventId>,
}

impl Refold {
    fn push(&mut self, event: &EventEnvelope<RawPayload>) {
        if self.seen.insert(event.event_id) {
            fold_all(&mut self.state, event);
        }
    }

    fn day(self, date: &str) -> DayRow {
        let mut rows = RollupRows::from_stored(self.state);
        rows.days.remove(date).unwrap_or_default()
    }
}

/// Checks one day and keeps what it found. `kept_days` is how long the reports keep a bill for its void.
///
/// # Errors
///
/// [`RollupError`] if the log or the rows cannot be read or written; the day stays due.
pub async fn check_day(
    rollups: &PostgresRollups,
    day: &DayToCheck,
    kept_days: u32,
    now_ms: i64,
) -> Result<Checked, RollupError> {
    let key = (day.tenant, day.store);
    let date = day.business_date.as_str();
    let counted = rollups.counted_day(day.tenant, day.store, date).await;
    let Some(counted) = counted.map_err(store_error)? else {
        return Ok(Checked {
            verdict: Verdict::Gone,
            events: 0,
        });
    };
    let reported = day_row(&counted.day)?;
    let mut events = 0;
    let mut found = Vec::new();
    'steps: for around in [Some(1), Some(kept_days.max(2)), None] {
        for order in [ReplayOrder::Arrival, ReplayOrder::Id] {
            let around = around.map(|days| (date, days));
            let until = counted.counted_until;
            let from_log = refold(rollups, key, around, until, order, &mut events).await?;
            let differ = differences(&reported, &from_log.day(date));
            if differ.is_empty() {
                found = differ;
                break 'steps;
            }
            // What the reports themselves would give, at the widest step so far.
            if order == ReplayOrder::Arrival {
                found = differ;
            }
        }
    }
    let verdict = if found.is_empty() {
        Verdict::Equal
    } else if rollups.log_is_whole(day.store).await.map_err(store_error)? {
        Verdict::Differs(found)
    } else {
        Verdict::CannotBeChecked(found)
    };
    let row = match &verdict {
        Verdict::Equal | Verdict::Gone => None,
        Verdict::Differs(figures) | Verdict::CannotBeChecked(figures) => Some(DifferenceRow {
            checkable: matches!(verdict, Verdict::Differs(_)),
            figures: serde_json::to_string(figures)
                .map_err(|error| RollupError::store(error.to_string()))?,
            found_at_ms: now_ms,
        }),
    };
    let at = (date, counted.written_position);
    rollups
        .record_check(day.tenant, day.store, at, row.as_ref())
        .await
        .map_err(store_error)?;
    Ok(Checked { verdict, events })
}

/// Folds a store's events around a date, or all of them, up to `until`.
async fn refold(
    rollups: &PostgresRollups,
    key: (pos_proto::ids::TenantId, pos_proto::ids::StoreId),
    around: Option<(&str, u32)>,
    until: LogPosition,
    order: ReplayOrder,
    events: &mut u64,
) -> Result<Refold, RollupError> {
    let mut replay = rollups
        .replay(key, around, until, order)
        .await
        .map_err(store_error)?;
    let mut refold = Refold::default();
    loop {
        let page = replay.next().await.map_err(store_error)?;
        if page.is_empty() {
            break;
        }
        for envelope in &page {
            let event = serde_json::from_str(envelope)
                .map_err(|error| RollupError::store(format!("an event cannot be read: {error}")))?;
            refold.push(&event);
        }
        *events += u64::try_from(page.len()).unwrap_or(u64::MAX);
        // A page is folded in one go; the node's other work goes between two.
        tokio::task::yield_now().await;
    }
    replay.finish().await.map_err(store_error)?;
    Ok(refold)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{DayRow, Figure, differences};

    fn day(revenue: &serde_json::Value) -> DayRow {
        serde_json::from_value(json!({
            "activity": null, "cash": null, "vendors": null, "revenue": revenue,
        }))
        .expect("a day")
    }

    #[test]
    fn a_difference_names_the_figure_and_both_values() {
        let figures = |net: i64| {
            json!({ "business_date": "2026-11-02", "currency_code": "VND", "bills": 1, "net": net })
        };
        let reported = day(&figures(200));
        assert!(differences(&reported, &reported).is_empty());
        assert_eq!(
            differences(&reported, &day(&figures(100))),
            [Figure {
                figure: "revenue.net".to_owned(),
                reported: json!(200),
                from_log: json!(100),
            }]
        );
        let missing = differences(&reported, &DayRow::default());
        assert!(missing.iter().any(|figure| figure.figure == "revenue.bills"));
    }
}
