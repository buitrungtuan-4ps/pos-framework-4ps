// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The one fold that turns events into a per-trading-day rollup
//! ([ADR-0036](../../../../docs/adr/0036-materialised-rollups.md)).
//!
//! Both the from-log computation ([`super::from_log`], behind
//! `pos_cloud::cloud::Cloud::daily_rollups`) and the incrementally-**materialised** projection
//! ([`super::projection`]) run *this* function over their events, so the two paths cannot drift:
//! whatever a full re-scan would compute is exactly what the maintained rollup holds. The fold uses
//! only envelope fields (`business_date`, `event_type`), so it needs no per-event-type decoding.

use std::collections::BTreeMap;

use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::events::{
    BillFeeLine, BillTaxLine, BillingBillSettled, CashDrawerPaidIn, CashDrawerPaidOut,
    CashShiftClosed, CashShiftOpened, DeviceAdmissionGranted, DeviceAdmissionRevoked,
    SalesOrderLineAdded,
};

use crate::types::{
    AdmittedDevice, CashTotals, DailyCash, DailyRevenue, DailyRollup, FeeTotal, STORE_DRAWER,
    TaxComponentTotal,
};

/// Folds one event into a store's **admitted-device roster**, keyed by the edge-minted local device
/// id ([ADR-0118](../../../../docs/adr/0118-one-credential-per-box-and-the-cloud-learns.md) §4).
///
/// The reader ADR-0118 §4 requires in the same slice as the two events, so they are not an event
/// with no reader — the state the tree already had one of.
///
/// Two arms, one shape each, and every other event ignored. Like [`fold_revenue`], a payload that
/// fails to decode is skipped rather than failing the pass: these are events this system wrote, so a
/// decode failure is a corrupt row, not the norm.
///
/// # Not keyed by trading day
///
/// Every other fold here buckets by `business_date`, because a day's takings are the question. This
/// one is keyed by **device**, because "which tills does this store have" is a question about the
/// present, not about a day — and because a revocation has to reach the row an admission created,
/// which a per-day bucket would scatter. So the roster is a single map, and both arms are upserts.
///
/// # A revocation keeps the row
///
/// It stamps `revoked_at_ms` rather than removing the entry. A roster that forgets what it retired
/// cannot answer *was this tablet ever admitted here*, which is the first thing asked about a device
/// that turns up where it should not — and the answer would be gone precisely in the case it
/// matters. A revocation for a device the cloud never saw admitted still records the row, because a
/// store may have paired it before this rollup was ever projected: the id and the retirement are the
/// truth available, and inventing an `admitted_at_ms` would be worse than admitting none.
pub fn fold_devices(
    devices: &mut BTreeMap<String, AdmittedDevice>,
    event: &EventEnvelope<RawPayload>,
) {
    match event.event_type.as_str() {
        "device.admission.granted" => {
            let Ok(admitted) = event.data.decode::<DeviceAdmissionGranted>() else {
                return;
            };
            let id = admitted.admitted_device_id.to_string();
            let row = devices.entry(id.clone()).or_default();
            row.local_device_id = id;
            row.admitted_at_ms = event.event_time.as_milliseconds_since_epoch();
            row.admitted_by_device_id = admitted
                .admitted_by_device_id
                .map(|device_id| device_id.to_string());
            // A re-pair of the same device id cannot happen — the edge mints a fresh id per pairing
            // — but a *replayed* admission for a row already revoked must not read as still
            // retired, so the stamp is cleared by the admission that supersedes it.
            row.revoked_at_ms = None;
        }
        "device.admission.revoked" => {
            let Ok(revoked) = event.data.decode::<DeviceAdmissionRevoked>() else {
                return;
            };
            let id = revoked.revoked_device_id.to_string();
            let row = devices.entry(id.clone()).or_default();
            row.local_device_id = id;
            row.revoked_at_ms = Some(event.event_time.as_milliseconds_since_epoch());
        }
        _ => {}
    }
}

/// The roster as the console reads it: still-admitted devices first, newest admission first within
/// each group, so the tills a store is running are at the top and the retired ones show below.
///
/// The device id breaks a tie, so the order is stable across reads — a list that reshuffles between
/// a render and a click is a list an operator acts on the wrong row of.
#[must_use]
pub fn render_devices(devices: BTreeMap<String, AdmittedDevice>) -> Vec<AdmittedDevice> {
    let mut rows: Vec<AdmittedDevice> = devices.into_values().collect();
    rows.sort_by(|left, right| {
        left.revoked_at_ms
            .is_some()
            .cmp(&right.revoked_at_ms.is_some())
            .then_with(|| right.admitted_at_ms.cmp(&left.admitted_at_ms))
            .then_with(|| left.local_device_id.cmp(&right.local_device_id))
    });
    rows
}

/// Folds one event into `days`, creating the trading day's rollup if absent and counting the event
/// against its total and its type.
pub fn fold_event(days: &mut BTreeMap<String, DailyRollup>, event: &EventEnvelope<RawPayload>) {
    let day = days
        .entry(event.business_date.to_string())
        .or_insert_with(|| DailyRollup {
            business_date: event.business_date.to_string(),
            total_events: 0,
            by_type: BTreeMap::new(),
        });
    day.total_events = day.total_events.saturating_add(1);
    let type_count = day
        .by_type
        .entry(event.event_type.as_str().to_owned())
        .or_insert(0);
    *type_count = type_count.saturating_add(1);
}

/// Renders a materialised day map as the dashboard's list, oldest trading day first.
#[must_use]
pub fn render(days: BTreeMap<String, DailyRollup>) -> Vec<DailyRollup> {
    days.into_values().collect()
}

/// Folds one event's **money** into `revenue` (ADR-0081, Track O4): `billing.bill.settled` into the
/// day's recognised revenue totals, its fees by code ([`fold_fees`]) and its tax by component
/// ([`fold_tax_components`]), and `sales.order_line.added` into the day's gross ordered mix. Every
/// other event is ignored. A payload that fails to decode is skipped rather than failing the pass —
/// these are events this system wrote, so a decode failure is a corrupt row, not the norm.
pub fn fold_revenue(
    revenue: &mut BTreeMap<String, DailyRevenue>,
    event: &EventEnvelope<RawPayload>,
) {
    match event.event_type.as_str() {
        "billing.bill.settled" => {
            let Ok(bill) = event.data.decode::<BillingBillSettled>() else {
                return;
            };
            let day = revenue
                .entry(event.business_date.to_string())
                .or_insert_with(|| empty_revenue(&event.business_date.to_string()));
            day.currency_code = bill.total_due.currency_code.to_string();
            day.bills = day.bills.saturating_add(1);
            day.gross = day.gross.saturating_add(bill.subtotal.amount_minor);
            day.reductions = day
                .reductions
                .saturating_add(bill.reduction_total.amount_minor);
            day.service_charge = day
                .service_charge
                .saturating_add(bill.service_charge.amount_minor);
            day.tax = day.tax.saturating_add(bill.tax_total.amount_minor);
            day.net = day.net.saturating_add(bill.total_due.amount_minor);
            fold_fees(&mut day.by_fee, &bill.fee_lines);
            fold_tax_components(&mut day.by_tax_component, &bill.tax_lines);
        }
        "sales.order_line.added" => {
            let Ok(line) = event.data.decode::<SalesOrderLineAdded>() else {
                return;
            };
            let day = revenue
                .entry(event.business_date.to_string())
                .or_insert_with(|| empty_revenue(&event.business_date.to_string()));
            if day.currency_code.is_empty() {
                // A settled bill overwrites this with the authoritative currency; until one lands, the
                // ordered lines are the only currency signal for the day.
                day.currency_code = line.line_total.currency_code.to_string();
            }
            let mix = day
                .by_item
                .entry(line.menu_item_id.to_string())
                .or_default();
            mix.name = line.display_name.to_string();
            mix.ordered_qty_milli = mix
                .ordered_qty_milli
                .saturating_add(line.quantity.as_milli());
            mix.ordered_value = mix
                .ordered_value
                .saturating_add(line.line_total.amount_minor);
        }
        _ => {}
    }
}

/// Folds one settled bill's `fee_lines` into its day's fees by code
/// ([ADR-0159](../../../../docs/adr/0159-a-fee-is-configuration.md) decision 4): what each code
/// charged, the tax on it, and one more bill for each code the bill charged.
///
/// A bill from an edge that predates fee lines records none and adds nothing here, while its
/// `service_charge` still reaches the day's figure ([`DailyRevenue::by_fee`] says why there is no
/// bucket for it). A line that charged nothing and taxed nothing is left out, as the receipt prints
/// no line for it, so a fee in force that charged a bill nothing does not count that bill. The name
/// is the last one a bill recorded, as the product mix keeps an item's.
fn fold_fees(by_fee: &mut BTreeMap<String, FeeTotal>, lines: &[BillFeeLine]) {
    // The codes this bill has counted already: two lines under one code are one bill charging it.
    let mut counted: Vec<&str> = Vec::with_capacity(lines.len());
    for line in lines {
        if line.amount.is_zero() && line.tax.is_zero() {
            continue;
        }
        let code = line.code.as_str();
        let total = by_fee.entry(code.to_owned()).or_default();
        total.name = line.display_name.to_string();
        total.amount = total.amount.saturating_add(line.amount.amount_minor);
        total.tax = total.tax.saturating_add(line.tax.amount_minor);
        if !counted.contains(&code) {
            counted.push(code);
            total.bills = total.bills.saturating_add(1);
        }
    }
}

/// Folds one settled bill's tax lines' `components` into its day's tax by component
/// ([ADR-0168](../../../../docs/adr/0168-a-settled-bill-records-its-tax-components.md) decision 5):
/// each component's tax to the entry of its name and rate, kept in order of name, then rate.
///
/// Its fee lines' `tax_components` are not read ([`DailyRevenue::by_tax_component`] says why). A
/// line that recorded no components adds nothing here; its tax still reaches the day's figure.
fn fold_tax_components(totals: &mut Vec<TaxComponentTotal>, lines: &[BillTaxLine]) {
    for component in lines.iter().flat_map(|line| &line.components) {
        let key = (component.name.as_str(), component.rate_basis_points);
        match totals.binary_search_by(|total| {
            (total.component_name.as_str(), total.rate_basis_points).cmp(&key)
        }) {
            Ok(found) => {
                if let Some(total) = totals.get_mut(found) {
                    total.tax = total.tax.saturating_add(component.tax.amount_minor);
                }
            }
            Err(at) => totals.insert(
                at,
                TaxComponentTotal {
                    component_name: component.name.as_str().to_owned(),
                    rate_basis_points: component.rate_basis_points,
                    tax: component.tax.amount_minor,
                },
            ),
        }
    }
}

/// Folds one event's **cash movement** into `cash` (ADR-0081, Track O4): shift open/close (float,
/// expected/counted/variance) and drawer paid-in/paid-out. `cash.shift.counted` is deliberately not
/// folded — the blind count is recorded on the close, and folding the pre-close count would blur the
/// blindness the control depends on. A payload that fails to decode is skipped.
///
/// Each event's figures are added to the store's and to its drawer's alike, the till it names or
/// the store's one drawer ([`STORE_DRAWER`]), so the drawers add up to the store by construction
/// (ADR-0167 decision 13). `cash.drawer.opened` is not folded: nothing in the X/Z counts drawer
/// openings, and the day's activity counts it by type already.
pub fn fold_cash(cash: &mut BTreeMap<String, DailyCash>, event: &EventEnvelope<RawPayload>) {
    let folded = match event.event_type.as_str() {
        "cash.shift.opened" => event.data.decode::<CashShiftOpened>().ok().map(|ev| {
            let totals = CashTotals {
                opening_float: ev.opening_float.amount_minor,
                shifts_opened: 1,
                ..CashTotals::default()
            };
            (
                ev.opening_float.currency_code,
                ev.terminal_device_id,
                totals,
            )
        }),
        "cash.shift.closed" => event.data.decode::<CashShiftClosed>().ok().map(|ev| {
            let totals = CashTotals {
                shifts_closed: 1,
                expected: ev.expected_amount.amount_minor,
                counted: ev.counted_amount.amount_minor,
                variance: ev.variance.amount_minor,
                ..CashTotals::default()
            };
            (
                ev.expected_amount.currency_code,
                ev.terminal_device_id,
                totals,
            )
        }),
        "cash.drawer.paid_in" => event.data.decode::<CashDrawerPaidIn>().ok().map(|ev| {
            let totals = CashTotals {
                paid_in: ev.amount.amount_minor,
                ..CashTotals::default()
            };
            (ev.amount.currency_code, ev.terminal_device_id, totals)
        }),
        "cash.drawer.paid_out" => event.data.decode::<CashDrawerPaidOut>().ok().map(|ev| {
            let totals = CashTotals {
                paid_out: ev.amount.amount_minor,
                ..CashTotals::default()
            };
            (ev.amount.currency_code, ev.terminal_device_id, totals)
        }),
        _ => None,
    };
    let Some((currency, till, totals)) = folded else {
        return;
    };
    let date = event.business_date.to_string();
    let day = cash
        .entry(date.clone())
        .or_insert_with(|| empty_cash(&date));
    set_currency(&mut day.currency_code, currency.to_string());
    add_to_store(day, &totals);
    let drawer = till.map_or_else(|| STORE_DRAWER.to_owned(), |till| till.to_string());
    add_to_drawer(day.by_drawer.entry(drawer).or_default(), &totals);
}

/// Adds one event's figures to the store's day, each saturating as every rollup sum does.
fn add_to_store(sum: &mut DailyCash, figures: &CashTotals) {
    sum.opening_float = sum.opening_float.saturating_add(figures.opening_float);
    sum.paid_in = sum.paid_in.saturating_add(figures.paid_in);
    sum.paid_out = sum.paid_out.saturating_add(figures.paid_out);
    sum.shifts_opened = sum.shifts_opened.saturating_add(figures.shifts_opened);
    sum.shifts_closed = sum.shifts_closed.saturating_add(figures.shifts_closed);
    sum.expected = sum.expected.saturating_add(figures.expected);
    sum.counted = sum.counted.saturating_add(figures.counted);
    sum.variance = sum.variance.saturating_add(figures.variance);
}

/// Adds the same figures to the drawer's day, by the same rule as [`add_to_store`].
fn add_to_drawer(sum: &mut CashTotals, figures: &CashTotals) {
    sum.opening_float = sum.opening_float.saturating_add(figures.opening_float);
    sum.paid_in = sum.paid_in.saturating_add(figures.paid_in);
    sum.paid_out = sum.paid_out.saturating_add(figures.paid_out);
    sum.shifts_opened = sum.shifts_opened.saturating_add(figures.shifts_opened);
    sum.shifts_closed = sum.shifts_closed.saturating_add(figures.shifts_closed);
    sum.expected = sum.expected.saturating_add(figures.expected);
    sum.counted = sum.counted.saturating_add(figures.counted);
    sum.variance = sum.variance.saturating_add(figures.variance);
}

/// Sets `slot` to `code` only if it is still empty — the first cash event of the day fixes the
/// currency, and a store is single-currency (`docs/pos-spec.md` §19).
pub(super) fn set_currency(slot: &mut String, code: String) {
    if slot.is_empty() {
        *slot = code;
    }
}

/// An empty cash summary for a trading day.
#[must_use]
pub fn empty_cash(business_date: &str) -> DailyCash {
    DailyCash {
        business_date: business_date.to_owned(),
        ..DailyCash::default()
    }
}

/// An empty activity rollup for a trading day.
#[must_use]
pub fn empty_activity(business_date: &str) -> DailyRollup {
    DailyRollup {
        business_date: business_date.to_owned(),
        total_events: 0,
        by_type: BTreeMap::new(),
    }
}

/// An empty revenue rollup for a trading day.
#[must_use]
pub fn empty_revenue(business_date: &str) -> DailyRevenue {
    DailyRevenue {
        business_date: business_date.to_owned(),
        ..DailyRevenue::default()
    }
}

/// The default window when a read names no range: the most recent quarter of trading days.
pub const DEFAULT_WINDOW_DAYS: usize = 90;

/// The most trading days one read may return, so a caller cannot ask for a store's whole history in
/// one response (the O4 "stop shipping all history" bound).
pub const MAX_WINDOW_DAYS: usize = 366;

/// A date range and cap for a rollup read (ADR-0081, Track O4).
///
/// `from`/`to` are inclusive `YYYY-MM-DD` business dates; `limit` caps the days returned and keeps the
/// **newest** ones in range. Absent bounds and the default `limit` give the most recent
/// [`DEFAULT_WINDOW_DAYS`] trading days, never the store's entire retained history.
#[derive(Debug, Clone)]
pub struct RollupWindow {
    pub(crate) from: Option<String>,
    pub(crate) to: Option<String>,
    pub(crate) limit: usize,
}

impl Default for RollupWindow {
    fn default() -> Self {
        Self {
            from: None,
            to: None,
            limit: DEFAULT_WINDOW_DAYS,
        }
    }
}

impl RollupWindow {
    /// Builds a window from optional query params, validating shape.
    ///
    /// # Errors
    ///
    /// A human-readable message (for a `400`) if `from`/`to` are not `YYYY-MM-DD`, if `from` is after
    /// `to`, or if `limit` is zero. `limit` is clamped to [`MAX_WINDOW_DAYS`].
    pub fn new(
        from: Option<String>,
        to: Option<String>,
        limit: Option<usize>,
    ) -> Result<Self, WindowError> {
        // Each bound is checked by name rather than in a loop that discards which one failed. The
        // loop knew, and threw it away one line before the caller needed it.
        if from
            .as_deref()
            .is_some_and(|bound| !is_business_date(bound))
        {
            return Err(WindowError::MalformedFrom);
        }
        if to.as_deref().is_some_and(|bound| !is_business_date(bound)) {
            return Err(WindowError::MalformedTo);
        }
        if let (Some(lower), Some(upper)) = (from.as_deref(), to.as_deref())
            && lower > upper
        {
            return Err(WindowError::Inverted);
        }
        let limit = match limit {
            Some(0) => return Err(WindowError::LimitTooSmall),
            Some(requested) => requested.min(MAX_WINDOW_DAYS),
            None => DEFAULT_WINDOW_DAYS,
        };
        Ok(Self { from, to, limit })
    }
}

/// Why a requested window is not one.
///
/// An enum rather than a message, so the HTTP layer can name the query parameter: this module knows
/// *what* is wrong, and only the route knows the wire names (`from`, `to`, `limit`). Keeping the
/// field naming there is also what stops this domain type growing an opinion about `details`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowError {
    /// `from` is not a `YYYY-MM-DD` business date.
    MalformedFrom,
    /// `to` is not a `YYYY-MM-DD` business date.
    MalformedTo,
    /// `from` is after `to`. Neither is wrong on its own, which is why it names neither.
    Inverted,
    /// `limit` is zero, which selects nothing.
    LimitTooSmall,
}

/// Filters an ascending-by-date list to the window's inclusive range and caps it to the newest
/// `limit` entries, preserving oldest-first order. Shared by the counts and revenue readers.
pub(crate) fn window_slice<T>(
    items: Vec<T>,
    date: impl Fn(&T) -> &str,
    window: &RollupWindow,
) -> Vec<T> {
    let mut filtered: Vec<T> = items
        .into_iter()
        .filter(|item| {
            window
                .from
                .as_deref()
                .is_none_or(|lower| date(item) >= lower)
                && window.to.as_deref().is_none_or(|upper| date(item) <= upper)
        })
        .collect();
    if filtered.len() > window.limit {
        filtered.drain(0..filtered.len() - window.limit);
    }
    filtered
}

/// Renders a materialised day map as the dashboard's list, filtered to the window's inclusive date
/// range and capped to its newest `limit` trading days — still oldest trading day first.
#[must_use]
pub fn render_window(
    days: BTreeMap<String, DailyRollup>,
    window: &RollupWindow,
) -> Vec<DailyRollup> {
    // The map iterates ascending by `YYYY-MM-DD`, which for this format is chronological order.
    window_slice(
        days.into_values().collect(),
        |day| day.business_date.as_str(),
        window,
    )
}

/// Renders a materialised revenue map as a list, windowed exactly as [`render_window`].
#[must_use]
pub fn render_revenue_window(
    revenue: BTreeMap<String, DailyRevenue>,
    window: &RollupWindow,
) -> Vec<DailyRevenue> {
    window_slice(
        revenue.into_values().collect(),
        |day| day.business_date.as_str(),
        window,
    )
}

/// Whether `value` is a `YYYY-MM-DD` calendar-shaped string (digits with dashes at positions 4 and 7).
/// Shape only — lexicographic order then equals chronological order, which is all the window needs.
fn is_business_date(value: &str) -> bool {
    value.len() == 10
        && value
            .as_bytes()
            .iter()
            .enumerate()
            .all(|(index, byte)| match index {
                4 | 7 => *byte == b'-',
                _ => byte.is_ascii_digit(),
            })
}

#[cfg(test)]
mod tests;
