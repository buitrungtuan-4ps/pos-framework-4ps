// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The materialised rollup: maintained incrementally, read cheaply
//! ([ADR-0036](../../../../docs/adr/0036-materialised-rollups.md)).
//!
//! A dashboard cannot re-scan the whole event log on every view and still answer in the <10 ms the
//! P7 exit criterion asks for. So the rollup is **materialised**: [`project`] folds each new event
//! once, advancing a cursor, and stores the running per-day totals; [`dashboard`] then answers from
//! that stored rollup with **no event-log scan at all** — its signature does not even take an
//! `EventStore`, which is what makes "answers from rollups, not the log" a fact of the type, not a
//! promise. Because it folds with the *same* [`fold_event`] the from-log
//! computation uses, and visits each event exactly once via the cursor, the materialised rollup
//! equals what a full re-scan would produce — the property the tests assert. Resetting the stored
//! cursor and re-projecting rebuilds it from the log.
//!
//! The store keeps it in rows ([ADR-0305](../../../../docs/adr/0305-the-rollup-is-kept-in-rows-by-day-and-by-bill-and-projected-concurrently.md)):
//! a pass reads and writes only the rows its new events touch ([`super::rows`]), and the reads
//! here select day rows by date range.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use pos_ports::PortError;
use pos_ports::event_store::EventStore;
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::ids::{EventId, StoreId, TenantId};

use crate::types::{AdmittedDevice, DailyCash, DailyRevenue, DailyRollup, XzReport};

use super::channels::{KeptChannels, fold_channels};
use super::drops::fold_drops;
use super::floats::{KeptFloats, fold_closed_floats};
use super::handovers::{KeptHandovers, fold_handovers};
use super::mix::{KeptLines, fold_line_updates};
use super::sold::{KeptSold, fold_sold};
use super::tenders::fold_tenders;
use super::vendors::{KeptVendors, VendorDay, fold_vendors};
use super::voids::{KeptBills, fold_voids};

use super::rollup::{
    RollupWindow, fold_cash, fold_devices, fold_event, fold_revenue, render_devices,
    render_revenue_window, render_window,
};
use super::rows::DayRow;
use super::rows::pass::{PassSettings, project_rows};
use super::rows::store::{DayColumn, HeadCursor, Select};

/// One store's materialised rollup: the folded days, and how far into the log they reflect.
///
/// The shape the folds work on. It (de)serialises whole to and from the `state` jsonb column of the
/// one-blob table (ADR-0036), which is now read only to migrate a store; the store keeps it as
/// [`RollupRows`](super::rows::RollupRows), split by day and by bill (ADR-0305).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StoredRollups {
    /// The last event folded, or `None` if nothing has been projected yet. Advancing only forward is
    /// what keeps each event counted exactly once.
    pub cursor: Option<EventId>,
    /// The materialised per-trading-day rollups, keyed by `YYYY-MM-DD`.
    pub days: BTreeMap<String, DailyRollup>,
    /// The materialised per-trading-day **revenue** rollups, keyed by `YYYY-MM-DD` (ADR-0081, O4).
    /// `#[serde(default)]` so a blob written before O4 loads with an empty revenue map. Revenue then
    /// accrues from the cursor forward; to backfill a store's historical revenue, reset the rollup
    /// (the ADR-0036 reset-cursor-and-replay lever) so the projector re-folds the whole log.
    #[serde(default)]
    pub revenue: BTreeMap<String, DailyRevenue>,
    /// The materialised per-trading-day **cash-drawer** summaries, keyed by `YYYY-MM-DD` (ADR-0081,
    /// O4). `#[serde(default)]` for the same forward-compatible reason as `revenue`.
    #[serde(default)]
    pub cash: BTreeMap<String, DailyCash>,
    /// The store's **admitted-device roster**, keyed by the edge-minted local device id
    /// ([ADR-0118](../../../../docs/adr/0118-one-credential-per-box-and-the-cloud-learns.md) §4). The
    /// one map here that is not per-trading-day, because *which tills does this store have* is a
    /// question about the present; see [`fold_devices`].
    ///
    /// `#[serde(default)]` for the same forward-compatible reason as `revenue` and `cash`: a blob
    /// written before ADR-0118 loads with an empty roster and accrues from the cursor forward. To
    /// backfill a store's history, reset the rollup (the ADR-0036 reset-cursor-and-replay lever) so
    /// the projector re-folds the whole log — the admissions are on it, at-least-once and durable.
    ///
    /// # Why it lives in this blob rather than in a table of its own
    ///
    /// ADR-0118 §4 asks for "a `local_device_id` column". A column on the console's `devices` table
    /// cannot be it: that table's key is a **console-minted** device id and nothing joins it to an
    /// edge-minted one, which is the record's own argument (a browser till presents no identity and
    /// clearing its storage creates a new device). So the roster needs its own home, and this blob is
    /// the one the tree already keeps per `(tenant, store)` — which buys the property a separate
    /// table would have to earn: it is saved **in the same write as the cursor**, so a crash mid-pass
    /// can only re-fold, never lose a row or double-count one.
    #[serde(default)]
    pub devices: BTreeMap<String, AdmittedDevice>,
    /// Each day's settled bills, kept so a void after payment takes its figures back out of its
    /// day ([ADR-0184](../../../../docs/adr/0184-a-settled-bill-is-voided-whole-not-refunded.md),
    /// second amendment); see [`fold_voids`]. In this blob for `devices`' reason: saved in the same
    /// write as the cursor. `#[serde(default)]`, so a blob written before it loads with none, and
    /// a void of a bill settled before then changes nothing until the rollup is reset.
    #[serde(default)]
    pub voids: KeptBills,
    /// Each open order's lines, kept so a line's new quantity moves the product mix; see
    /// [`fold_line_updates`]. In this blob for `devices`' reason. `#[serde(default)]`, so a blob
    /// written before it loads with none, and an update of a line added before then changes nothing.
    #[serde(default)]
    pub lines: KeptLines,
    /// Each open shift's float, kept so its close can set it beside the close's figures; see
    /// [`fold_closed_floats`]. In this blob for `devices`' reason. `#[serde(default)]`, so a blob
    /// written before it loads with none, and a shift opened before then adds no closed float.
    #[serde(default)]
    pub floats: KeptFloats,
    /// Each drawer's last close and each open shift that took a drawer over, kept so a handover's
    /// cash counts once; see [`fold_handovers`]. In this blob for `devices`' reason.
    /// `#[serde(default)]`, so a blob written before it loads with none, and a handover opened
    /// before then reads as two shifts until the rollup is reset.
    #[serde(default)]
    pub handovers: KeptHandovers,
    /// Each delivery vendor's settled orders by day, and what waits for a settle (ADR-0248
    /// decision 3). `#[serde(default)]` for the same forward-compatible reason as `revenue`.
    #[serde(default)]
    pub vendors: KeptVendors,
    /// Each open order's channel and order type, each open bill's order, and each settled bill's
    /// line, kept so a settle and a void reach the right line (ADR-0259 decision 4); see
    /// [`fold_channels`]. `#[serde(default)]` for the same forward-compatible reason as `revenue`.
    #[serde(default)]
    pub channels: KeptChannels,
    /// Each open bill's lines and what each settled bill sold, kept so a settle and a void after
    /// payment reach the product mix's sold figures
    /// ([ADR-0261](../../../../docs/adr/0261-reports-group-by-base-kind-and-the-mix-shows-ordered-and-sold.md)
    /// decision 3); see [`fold_sold`]. `#[serde(default)]` for the same forward-compatible reason as
    /// `revenue`.
    #[serde(default)]
    pub sold: KeptSold,
}

pub use super::rows::store::RollupStore;

/// Why projecting or reading a rollup failed.
#[derive(Debug, thiserror::Error)]
pub enum RollupError {
    /// The event log could not be read.
    #[error("reading the event log failed: {0}")]
    Events(#[from] PortError),
    /// The rollup store could not be read or written.
    #[error("the rollup store failed: {0}")]
    Store(String),
    /// A pass worked from a stale cursor, or created a row that exists but was not loaded
    /// ([ADR-0305](../../../../docs/adr/0305-the-rollup-is-kept-in-rows-by-day-and-by-bill-and-projected-concurrently.md)
    /// decision 2): nothing was written, and the pass is redone.
    #[error("the rollup pass conflicted: {0}")]
    Conflict(String),
    /// Events of the store were archived out of the log, so a rebuild would lose their days
    /// ([ADR-0357](../../../../docs/adr/0357-the-rollup-reset-empties-the-stores-rows.md) decision 2).
    #[error("a month of the store's events is out of the log")]
    MonthOutOfLog,
}

impl RollupError {
    /// A rollup-store failure with a human-readable reason.
    #[must_use]
    pub fn store(message: impl Into<String>) -> Self {
        Self::Store(message.into())
    }
}

/// What one [`project`] pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProjectReport {
    /// How many new events were folded into the materialised rollup this pass.
    pub folded: u64,
}

/// Brings `store_id`'s materialised rollup up to date by folding every event after its stored cursor.
///
/// The `(tenant, store_id)` pair is the caller's own — the projector is driven per store from the
/// fleet, which knows each store's tenant — and is the key the rollup is stored under, the same key
/// [`dashboard`] reads back for that tenant.
///
/// Idempotent: a second pass with no new events folds nothing and leaves the rollup unchanged,
/// because the cursor only moves forward and the store returns only events after it. Such a pass
/// does not write the rollup back at all.
///
/// # Errors
///
/// [`RollupError`] if the event log cannot be read or the rollup store cannot be loaded or saved. A
/// failure leaves the previously-saved rollup intact; the next pass resumes from its cursor.
pub async fn project<E, R>(
    events: &E,
    rollups: &R,
    tenant: TenantId,
    store_id: StoreId,
) -> Result<ProjectReport, RollupError>
where
    E: EventStore,
    R: RollupStore,
{
    project_rows(
        events,
        rollups,
        (tenant, store_id),
        &PassSettings::default(),
    )
    .await
}

/// Folds one event into a rollup with every fold, in the order they depend on each other: the one
/// sequence both the row projector and a whole-log fold run (ADR-0036).
pub fn fold_all(state: &mut StoredRollups, event: &EventEnvelope<RawPayload>) {
    fold_event(&mut state.days, event);
    fold_revenue(&mut state.revenue, event);
    fold_tenders(&mut state.revenue, event);
    fold_line_updates(&mut state.lines, &mut state.revenue, event);
    fold_sold(&mut state.sold, &state.lines, &mut state.revenue, event);
    fold_cash(&mut state.cash, event);
    fold_closed_floats(&mut state.floats, &mut state.cash, event);
    fold_drops(&mut state.cash, event);
    fold_handovers(&mut state.handovers, &mut state.cash, event);
    fold_voids(&mut state.voids, &mut state.revenue, &mut state.cash, event);
    fold_devices(&mut state.devices, event);
    fold_vendors(&mut state.vendors, event);
    fold_channels(&mut state.channels, &mut state.revenue, event);
}

/// Answers a store's dashboard from the materialised rollup — oldest trading day first, and with no
/// event-log scan (there is no `EventStore` here to scan).
///
/// `tenant` is the caller's authenticated tenant, so the read is confined to that tenant's rollups:
/// a `store_id` outside the tenant simply has no row and reads back empty.
///
/// # Errors
///
/// [`RollupError::Store`] if the rollup store cannot be read.
pub async fn dashboard<R>(
    rollups: &R,
    tenant: TenantId,
    store_id: StoreId,
    window: &RollupWindow,
) -> Result<Vec<DailyRollup>, RollupError>
where
    R: RollupStore,
{
    if !migrated(rollups, tenant, store_id).await? {
        return Ok(render_window(
            rollups.load(tenant, store_id).await?.days,
            window,
        ));
    }
    let days = rollups
        .read_days(tenant, store_id, DayColumn::Activity, window)
        .await?;
    Ok(days
        .into_iter()
        .filter_map(|(_, day)| day.activity)
        .collect())
}

/// Answers a store's **admitted-device roster** from the materialised rollup — which devices this
/// store admitted, which it has retired, and when
/// ([ADR-0118](../../../../docs/adr/0118-one-credential-per-box-and-the-cloud-learns.md) §4).
///
/// No window: the roster is a handful of rows per store, at the rate a store commissions tills, and
/// the question it answers is about the present rather than about a date range. Unwindowed and
/// unpaged is the honest shape for it; if a fork's roster ever grows past that, it grows because
/// pairing expiry is still deferred (ADR-0091), and reclaim is the fix rather than paging.
///
/// **T3.** Device identifiers and instants. Who admitted a device is not here and never reaches the
/// cloud (ADR-0118 §5), so this read needs no revenue-grade permission — `console.data.read` is enough,
/// the same standing the fleet detail beside it takes.
///
/// `tenant` is the caller's authenticated tenant, so the read is confined to that tenant's rollups.
///
/// # Errors
///
/// [`RollupError::Store`] if the rollup store cannot be read.
pub async fn admitted_devices<R>(
    rollups: &R,
    tenant: TenantId,
    store_id: StoreId,
) -> Result<Vec<AdmittedDevice>, RollupError>
where
    R: RollupStore,
{
    if !migrated(rollups, tenant, store_id).await? {
        return Ok(render_devices(
            rollups.load(tenant, store_id).await?.devices,
        ));
    }
    Ok(render_devices(
        rollups.load_head(tenant, store_id).await?.devices,
    ))
}

/// Answers a store's **revenue** dashboard from the materialised rollup — the recognised-revenue and
/// gross-ordered-mix totals per trading day, windowed exactly as [`dashboard`], with no event-log
/// scan. Revenue is **T2**: the caller must hold `console.reports.revenue` (enforced at the route).
///
/// `tenant` is the caller's tenant, so the read is confined to that tenant's rollups.
///
/// # Errors
///
/// [`RollupError::Store`] if the rollup store cannot be read.
pub async fn revenue<R>(
    rollups: &R,
    tenant: TenantId,
    store_id: StoreId,
    window: &RollupWindow,
) -> Result<Vec<DailyRevenue>, RollupError>
where
    R: RollupStore,
{
    if !migrated(rollups, tenant, store_id).await? {
        return Ok(render_revenue_window(
            rollups.load(tenant, store_id).await?.revenue,
            window,
        ));
    }
    let days = rollups
        .read_days(tenant, store_id, DayColumn::Revenue, window)
        .await?;
    Ok(days
        .into_iter()
        .filter_map(|(_, day)| day.revenue)
        .collect())
}

/// Each delivery vendor's settled orders for each trading day in `window`, oldest day first:
/// the day, the vendor's id and its [`VendorDay`] (ADR-0248 decision 3). Gross; the caller applies
/// the commission the store's configuration gives.
///
/// # Errors
///
/// [`RollupError::Store`] if the rollup store cannot be read.
pub async fn vendor_days<R>(
    rollups: &R,
    tenant: TenantId,
    store_id: StoreId,
    window: &RollupWindow,
) -> Result<Vec<(String, BTreeMap<String, VendorDay>)>, RollupError>
where
    R: RollupStore,
{
    if !migrated(rollups, tenant, store_id).await? {
        let days = rollups.load(tenant, store_id).await?.vendors.days;
        return Ok(super::vendors::render_window(days, window));
    }
    let days = rollups
        .read_days(tenant, store_id, DayColumn::Vendors, window)
        .await?;
    Ok(days
        .into_iter()
        .filter_map(|(date, day)| Some((date, day.vendors?)))
        .collect())
}

/// Builds an **X or Z report** for one store's trading day (ADR-0081, resolving spec gap D10).
///
/// `business_date` picks the day; absent, it is the latest day present (the current, open day). The
/// report is an **X** when the chosen day is that latest day (still accruing, non-resetting), and a
/// **Z** when it is an earlier — closed — day, whose rollup no longer changes and so reads the same
/// verbatim thereafter. It bundles the day's activity, revenue, and cash summaries; T2 (the caller
/// must hold `console.reports.revenue`, enforced at the route). A day with no data reads back as an
/// empty X.
///
/// # Errors
///
/// [`RollupError::Store`] if the rollup store cannot be read.
pub async fn xz_report<R>(
    rollups: &R,
    tenant: TenantId,
    store_id: StoreId,
    business_date: Option<String>,
) -> Result<XzReport, RollupError>
where
    R: RollupStore,
{
    use super::rollup::{empty_activity, empty_cash, empty_revenue};
    let (latest, row) = if migrated(rollups, tenant, store_id).await? {
        let latest = rollups
            .newest_day(tenant, store_id, DayColumn::Activity)
            .await?;
        let day = business_date
            .clone()
            .or_else(|| latest.clone())
            .unwrap_or_default();
        let wanted = BTreeSet::from([day.clone()]);
        let mut days = rollups
            .load_days(tenant, store_id, Select::Keys(&wanted))
            .await?;
        (latest, days.remove(&day).unwrap_or_default())
    } else {
        let mut state = rollups.load(tenant, store_id).await?;
        let latest = state.days.keys().next_back().cloned();
        let day = business_date
            .clone()
            .or_else(|| latest.clone())
            .unwrap_or_default();
        let row = DayRow {
            activity: state.days.remove(&day),
            revenue: state.revenue.remove(&day),
            cash: state.cash.remove(&day),
            vendors: None,
        };
        (latest, row)
    };
    // The latest trading day with any activity is the current (open) day.
    let day = business_date.or_else(|| latest.clone()).unwrap_or_default();
    // Z for a day strictly before the latest (closed); X for the latest, a future date, or no data.
    let kind = match latest.as_deref() {
        Some(latest_day) if day.as_str() < latest_day => "Z",
        _ => "X",
    };
    Ok(XzReport {
        kind: kind.to_owned(),
        activity: row.activity.unwrap_or_else(|| empty_activity(&day)),
        revenue: row.revenue.unwrap_or_else(|| empty_revenue(&day)),
        cash: row.cash.unwrap_or_else(|| empty_cash(&day)),
        // Names are the published devices node's, which this rollup does not hold: the route reads
        // them when it serves the report.
        till_names: BTreeMap::new(),
        // So are the apps' names, from its vendors node (ADR-0259 decision 5).
        vendor_names: BTreeMap::new(),
        order_type_names: BTreeMap::new(),
        source_names: BTreeMap::new(),
        business_date: day,
    })
}

/// Whether the store's rollup is in rows: a store not projected since rows arrived (an archived
/// one) is still read from its one blob (ADR-0305 decision 6).
async fn migrated<R: RollupStore>(
    rollups: &R,
    tenant: TenantId,
    store_id: StoreId,
) -> Result<bool, RollupError> {
    Ok(rollups.head_cursor(tenant, store_id).await? != HeadCursor::NoRows)
}

#[cfg(test)]
mod tests {
    use core::num::NonZeroU32;
    use std::collections::{BTreeMap, HashMap};
    use std::sync::Mutex;

    use super::{
        KeptChannels, RollupError, RollupStore, RollupWindow, StoredRollups, dashboard,
        fold_channels, fold_revenue, project, render_revenue_window, revenue,
    };

    use pos_contract_tests::fixtures;
    use pos_fakes::FakeStore;
    use pos_ports::event_store::{EventQuery, EventStore};
    use pos_ports::{Transactional as _, TxContext as _};
    use pos_proto::BusinessDate;
    use pos_proto::envelope::{EventEnvelope, EventTypeRef, RawPayload};
    use pos_proto::events::EventType;
    use pos_proto::ids::{StoreId, TenantId};
    use pos_proto::ulid::Ulid;
    use serde_json::json;

    use crate::dashboard::from_log::daily_rollups_from_log;
    use crate::types::DailyRevenue;

    fn store_id() -> StoreId {
        StoreId::new(Ulid::from_u128(0x0ADA))
    }

    fn tenant() -> TenantId {
        TenantId::new(Ulid::from_u128(0x7E11A))
    }

    /// A run of activation events re-dated onto one trading day.
    fn dated(
        first_seed: u32,
        count: u32,
        year: i16,
        month: u8,
        day: u8,
    ) -> Vec<EventEnvelope<RawPayload>> {
        let date = BusinessDate::from_ymd(year, month, day).expect("a valid date");
        let mut events = fixtures::activations(store_id(), first_seed, count);
        for event in &mut events {
            event.business_date = date;
        }
        events
    }

    /// A bill settled on 2026-03-`day` with `service_charge` and `fee_lines` as (code, amount,
    /// tax), none for a bill from an edge before fee lines. Its event id sorts by `seed`, as an
    /// activation's.
    fn settled(
        seed: u32,
        day: u8,
        service_charge: i64,
        fee_lines: &[(&str, i64, i64)],
    ) -> EventEnvelope<RawPayload> {
        let vnd = |minor: i64| json!({ "currency_code": "VND", "amount_minor": minor });
        let id = Ulid::from_u128(u128::from(seed)).to_string();
        let fee_lines: Vec<_> = fee_lines
            .iter()
            .map(|(code, amount, tax)| {
                json!({
                    "fee_id": id, "code": code, "display_name": code,
                    "amount": vnd(*amount), "tax": vnd(*tax),
                })
            })
            .collect();
        let mut event = dated(seed, 1, 2026, 3, day).remove(0);
        event.event_type = EventTypeRef::from_known(EventType::BillingBillSettled);
        event.data = RawPayload::encode(&json!({
            "bill_id": id, "receipt_number": seed,
            "subtotal": vnd(100_000), "reduction_total": vnd(0),
            "service_charge": vnd(service_charge), "tax_total": vnd(8_000),
            "rounding_adjustment": vnd(0), "total_due": vnd(108_000 + service_charge),
            "fee_lines": fee_lines,
        }))
        .expect("encode the settled bill");
        event
    }

    /// An Indian bill settled on 2026-03-15, taxed 5 % on 100,000 paise, whose tax line records its
    /// CGST and SGST where `split`, and records none otherwise, as from an edge before them. Its
    /// event id sorts by `seed`.
    fn indian(seed: u32, split: bool) -> EventEnvelope<RawPayload> {
        let inr = |minor: i64| json!({ "currency_code": "INR", "amount_minor": minor });
        let id = Ulid::from_u128(u128::from(seed)).to_string();
        let mut line = json!({
            "tax_class_id": id, "taxable_base": inr(100_000),
            "rate_basis_points": 500, "tax": inr(5_000),
        });
        if split {
            line["components"] = json!([
                { "name": "CGST", "rate_basis_points": 250, "tax": inr(2_500) },
                { "name": "SGST", "rate_basis_points": 250, "tax": inr(2_500) },
            ]);
        }
        let mut event = dated(seed, 1, 2026, 3, 15).remove(0);
        event.event_type = EventTypeRef::from_known(EventType::BillingBillSettled);
        event.data = RawPayload::encode(&json!({
            "bill_id": id, "receipt_number": seed,
            "subtotal": inr(100_000), "reduction_total": inr(0), "service_charge": inr(0),
            "tax_total": inr(5_000), "rounding_adjustment": inr(0), "total_due": inr(105_000),
            "tax_lines": [line],
        }))
        .expect("encode the settled bill");
        event
    }

    async fn append(store: &FakeStore, events: &[EventEnvelope<RawPayload>]) {
        let mut tx = store.begin().await.expect("begin");
        store.append(&mut tx, events).await.expect("append");
        tx.commit().await.expect("commit");
    }

    /// An in-memory materialised-rollup store, keyed by `(tenant, store)` exactly as the real table.
    #[derive(Default)]
    struct FakeRollups {
        rows: Mutex<HashMap<(TenantId, StoreId), StoredRollups>>,
    }

    impl RollupStore for FakeRollups {
        async fn load(
            &self,
            tenant: TenantId,
            store_id: StoreId,
        ) -> Result<StoredRollups, RollupError> {
            Ok(self
                .rows
                .lock()
                .expect("lock")
                .get(&(tenant, store_id))
                .cloned()
                .unwrap_or_default())
        }

        async fn save(
            &self,
            tenant: TenantId,
            store_id: StoreId,
            rollups: &StoredRollups,
        ) -> Result<(), RollupError> {
            self.rows
                .lock()
                .expect("lock")
                .insert((tenant, store_id), rollups.clone());
            Ok(())
        }
    }

    /// A rollup store that counts its writes, over [`FakeRollups`].
    #[derive(Default)]
    struct CountedRollups {
        inner: FakeRollups,
        saves: Mutex<u32>,
    }

    impl RollupStore for CountedRollups {
        async fn load(
            &self,
            tenant: TenantId,
            store_id: StoreId,
        ) -> Result<StoredRollups, RollupError> {
            self.inner.load(tenant, store_id).await
        }

        async fn save(
            &self,
            tenant: TenantId,
            store_id: StoreId,
            rollups: &StoredRollups,
        ) -> Result<(), RollupError> {
            *self.saves.lock().expect("lock") += 1;
            self.inner.save(tenant, store_id, rollups).await
        }
    }

    #[tokio::test]
    async fn a_pass_that_folds_nothing_does_not_write_the_rollup_back() {
        let events = FakeStore::new();
        let rollups = CountedRollups::default();
        // A store with nothing in its log yet: nothing folded, nothing written.
        let empty = project(&events, &rollups, tenant(), store_id())
            .await
            .expect("project an empty log");
        assert_eq!(empty.folded, 0);
        assert_eq!(*rollups.saves.lock().expect("lock"), 0);

        append(&events, &dated(1, 3, 2026, 3, 15)).await;
        project(&events, &rollups, tenant(), store_id())
            .await
            .expect("project");
        let idle = project(&events, &rollups, tenant(), store_id())
            .await
            .expect("project again with nothing new");
        assert_eq!(idle.folded, 0);
        assert_eq!(
            *rollups.saves.lock().expect("lock"),
            1,
            "only the pass that folded events wrote the rollup"
        );
        let days = dashboard(&rollups, tenant(), store_id(), &RollupWindow::default())
            .await
            .expect("dashboard");
        assert_eq!(days.len(), 1, "and what it wrote is still there");
    }

    #[tokio::test]
    async fn the_materialised_rollup_equals_the_from_log_computation() {
        let events = FakeStore::new();
        append(&events, &dated(1, 3, 2026, 3, 15)).await;
        append(&events, &dated(100, 2, 2026, 7, 1)).await;
        // Revenue too, its fees by code included, and one bill from an edge before fee lines.
        append(
            &events,
            &[
                settled(200, 15, 7_000, &[("SVC", 5_000, 400), ("PACK", 2_000, 0)]),
                settled(201, 15, 5_000, &[]),
            ],
        )
        .await;
        let rollups = FakeRollups::default();

        project(&events, &rollups, tenant(), store_id())
            .await
            .expect("project");
        // More bills after that pass, on its day and the next: the cursor folds only them.
        append(
            &events,
            &[
                settled(300, 15, 5_000, &[("SVC", 5_000, 400)]),
                settled(301, 16, 2_000, &[("PACK", 2_000, 0)]),
            ],
        )
        .await;
        project(&events, &rollups, tenant(), store_id())
            .await
            .expect("project again");
        let materialised = dashboard(&rollups, tenant(), store_id(), &RollupWindow::default())
            .await
            .expect("dashboard");
        let materialised_revenue =
            revenue(&rollups, tenant(), store_id(), &RollupWindow::default())
                .await
                .expect("revenue");

        // The authoritative answer is the full from-log fold.
        let mut rescanned = BTreeMap::new();
        let log = events
            .read(&EventQuery::first(store_id(), NonZeroU32::MAX))
            .await
            .expect("read the whole log");
        let mut channels = KeptChannels::default();
        for event in &log {
            fold_revenue(&mut rescanned, event);
            fold_channels(&mut channels, &mut rescanned, event);
        }
        let authoritative_revenue = render_revenue_window(rescanned, &RollupWindow::default());
        let authoritative = daily_rollups_from_log(&events, store_id())
            .await
            .expect("from-log rollups");
        assert_eq!(
            materialised, authoritative,
            "the maintained rollup must match a full re-scan exactly"
        );
        assert_eq!(
            materialised_revenue, authoritative_revenue,
            "and so must its revenue, fees by code included"
        );
        // Not equal by both being empty: each day's fees are there, under their codes.
        let charged = |day: usize, code: &str| materialised_revenue[day].by_fee[code].amount;
        assert_eq!(
            [charged(0, "SVC"), charged(0, "PACK"), charged(1, "PACK")],
            [10_000, 2_000, 2_000]
        );
    }

    #[tokio::test]
    async fn tax_components_accrue_from_the_cursor_and_a_reset_refolds_every_recorded_one() {
        let components = |days: &[DailyRevenue]| -> Vec<(String, u32, i64)> {
            days[0]
                .by_tax_component
                .iter()
                .map(|total| {
                    let name = total.component_name.clone();
                    (name, total.rate_basis_points, total.tax)
                })
                .collect()
        };
        let split = |tax: i64| [("CGST".to_owned(), 250, tax), ("SGST".to_owned(), 250, tax)];
        let events = FakeStore::new();
        // One bill from an edge before components, and one after.
        append(&events, &[indian(200, false), indian(201, true)]).await;
        let rollups = FakeRollups::default();
        project(&events, &rollups, tenant(), store_id())
            .await
            .expect("project");

        // The day as a rollup stored before the field holds it: with no such key at all.
        let stored = rollups.load(tenant(), store_id()).await.expect("load");
        let mut older = serde_json::to_value(&stored).expect("json");
        let day = older["revenue"]["2026-03-15"]
            .as_object_mut()
            .expect("the day");
        assert!(day.remove("by_tax_component").is_some());
        let older: StoredRollups = serde_json::from_value(older).expect("an older rollup loads");
        rollups
            .save(tenant(), store_id(), &older)
            .await
            .expect("save");

        // After the upgrade the day gains only what the cursor folds from there.
        append(&events, &[indian(300, true)]).await;
        project(&events, &rollups, tenant(), store_id())
            .await
            .expect("project again");
        let window = RollupWindow::default();
        let read = revenue(&rollups, tenant(), store_id(), &window)
            .await
            .expect("revenue");
        assert_eq!(components(&read), split(2_500));
        assert_eq!(read[0].tax, 15_000, "while its tax counted every bill");

        // The ADR-0036 lever: reset the rollup, and the next pass folds the whole log again.
        rollups
            .save(tenant(), store_id(), &StoredRollups::default())
            .await
            .expect("reset");
        project(&events, &rollups, tenant(), store_id())
            .await
            .expect("project from the start");
        let rebuilt = revenue(&rollups, tenant(), store_id(), &window)
            .await
            .expect("revenue");
        assert_eq!(
            (components(&rebuilt), rebuilt[0].tax),
            (split(5_000).to_vec(), 15_000),
            "both bills that recorded components, and nothing for the one that did not"
        );
        let mut rescanned = BTreeMap::new();
        let log = events
            .read(&EventQuery::first(store_id(), NonZeroU32::MAX))
            .await
            .expect("read the whole log");
        let mut channels = KeptChannels::default();
        for event in &log {
            fold_revenue(&mut rescanned, event);
            fold_channels(&mut channels, &mut rescanned, event);
        }
        assert_eq!(
            rebuilt,
            render_revenue_window(rescanned, &window),
            "the replayed rollup is the fold of the log"
        );
    }

    #[tokio::test]
    async fn a_second_projection_with_no_new_events_folds_nothing() {
        let events = FakeStore::new();
        append(&events, &dated(1, 4, 2026, 3, 15)).await;
        let rollups = FakeRollups::default();

        let first = project(&events, &rollups, tenant(), store_id())
            .await
            .expect("first");
        assert_eq!(first.folded, 4);
        let before = dashboard(&rollups, tenant(), store_id(), &RollupWindow::default())
            .await
            .expect("read");

        let second = project(&events, &rollups, tenant(), store_id())
            .await
            .expect("second");
        assert_eq!(
            second.folded, 0,
            "the cursor is at the end, so nothing is refolded"
        );
        let after = dashboard(&rollups, tenant(), store_id(), &RollupWindow::default())
            .await
            .expect("read");
        assert_eq!(
            before, after,
            "an idempotent projection does not change the rollup"
        );
    }

    #[tokio::test]
    async fn projection_is_incremental_across_appends() {
        let events = FakeStore::new();
        append(&events, &dated(1, 3, 2026, 3, 15)).await;
        let rollups = FakeRollups::default();
        project(&events, &rollups, tenant(), store_id())
            .await
            .expect("first");

        // More events arrive on a second day; only they are folded on the next pass.
        append(&events, &dated(100, 5, 2026, 3, 16)).await;
        let report = project(&events, &rollups, tenant(), store_id())
            .await
            .expect("second");
        assert_eq!(report.folded, 5, "only the new events were folded");

        let days = dashboard(&rollups, tenant(), store_id(), &RollupWindow::default())
            .await
            .expect("read");
        assert_eq!(days.len(), 2);
        let total: u64 = days.iter().map(|day| day.total_events).sum();
        assert_eq!(total, 8, "both days are reflected");
    }

    #[tokio::test]
    async fn the_dashboard_reads_only_the_materialised_store() {
        // Populate the rollup store directly and read it back — there is no event store in this test
        // at all, which is the point: the dashboard cannot be scanning a log it was never given.
        let rollups = FakeRollups::default();
        let mut state = StoredRollups::default();
        crate::dashboard::rollup::fold_event(&mut state.days, &dated(1, 2, 2026, 3, 15)[0]);
        rollups
            .save(tenant(), store_id(), &state)
            .await
            .expect("save");

        let days = dashboard(&rollups, tenant(), store_id(), &RollupWindow::default())
            .await
            .expect("read");
        assert_eq!(days.len(), 1);
        assert_eq!(days[0].business_date, "2026-03-15");
    }

    #[tokio::test]
    async fn xz_report_is_x_for_the_current_day_and_z_for_a_closed_one() {
        let rollups = FakeRollups::default();
        let mut state = StoredRollups::default();
        // Two trading days of activity; the later one is the current (open) day.
        crate::dashboard::rollup::fold_event(&mut state.days, &dated(1, 1, 2026, 3, 14)[0]);
        crate::dashboard::rollup::fold_event(&mut state.days, &dated(2, 1, 2026, 3, 15)[0]);
        rollups
            .save(tenant(), store_id(), &state)
            .await
            .expect("save");

        // No date → the latest day, reported as X (still open).
        let current = super::xz_report(&rollups, tenant(), store_id(), None)
            .await
            .expect("x report");
        assert_eq!(current.business_date, "2026-03-15");
        assert_eq!(current.kind, "X");

        // An earlier day → Z (closed, immutable).
        let closed = super::xz_report(
            &rollups,
            tenant(),
            store_id(),
            Some("2026-03-14".to_owned()),
        )
        .await
        .expect("z report");
        assert_eq!(closed.business_date, "2026-03-14");
        assert_eq!(closed.kind, "Z");
    }
}
