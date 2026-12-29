// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A void that arrives before its bill's settle, or before a payment of it
//! ([ADR-0358](../../../../docs/adr/0358-a-void-with-no-settle-is-kept-and-folded-again.md)).
//!
//! The rollup reads events in the order they arrive. A void whose bill has no kept settle is folded at
//! once, as any void, and kept here too. When a payment or the settle of its bill arrives later, the void
//! is folded again after it, so the bill does not count as sold. What the first fold gave back is no
//! longer there to give back twice. The count of events by type is not touched.

use std::collections::BTreeMap;

use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::events::{BillingBillSettled, BillingBillVoided, BillingPaymentCaptured, EventType};
use serde::{Deserialize, Serialize};

use super::projection::StoredRollups;
use super::{channels, sold, vendors, voids};

/// The most voids kept for a store. Most are of bills never paid, which meet no settle, so the one with
/// the smallest event id goes first: the least likely to meet one.
pub const HELD_VOIDS_MAX: usize = 256;

/// One kept void.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldVoid {
    /// The voided bill.
    pub bill_id: String,
    /// The void's trading day, `YYYY-MM-DD`: where cash it gives back is counted.
    pub business_date: String,
    /// The shift it was stamped with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shift_id: Option<String>,
}

/// The kept voids, by the void's event id.
pub type HeldVoids = BTreeMap<String, HeldVoid>;

/// Whether `event` voids a bill whose settle the rollup does not keep. Asked before the event is folded,
/// which forgets the settle.
pub(super) fn arrives_early(state: &StoredRollups, event: &EventEnvelope<RawPayload>) -> bool {
    voided_bill(event).is_some_and(|bill_id| {
        !state
            .voids
            .days
            .values()
            .any(|bills| bills.contains_key(&bill_id))
    })
}

fn voided_bill(event: &EventEnvelope<RawPayload>) -> Option<String> {
    (event.event_type.known() == Some(EventType::BillingBillVoided))
        .then(|| event.data.decode::<BillingBillVoided>().ok())?
        .map(|voided| voided.bill_id.to_string())
}

/// Keeps the void `event` is. Past [`HELD_VOIDS_MAX`] the one with the smallest event id goes, and is
/// counted.
pub(super) fn hold(state: &mut StoredRollups, event: &EventEnvelope<RawPayload>) {
    let Some(bill_id) = voided_bill(event) else {
        return;
    };
    state.held_voids.insert(
        event.event_id.to_string(),
        HeldVoid {
            bill_id,
            business_date: event.business_date.to_string(),
            shift_id: event.shift_id.map(|shift| shift.to_string()),
        },
    );
    while state.held_voids.len() > HELD_VOIDS_MAX {
        state.held_voids.pop_first();
        state.voids_dropped = state.voids_dropped.saturating_add(1);
    }
}

/// Folds the kept void of the bill `event` pays or settles again, after `event` itself, and lets go of it
/// once the bill has settled.
pub(super) fn fold_again(state: &mut StoredRollups, event: &EventEnvelope<RawPayload>) {
    if state.held_voids.is_empty() {
        return;
    }
    let (bill_id, settled) = match event.event_type.known() {
        Some(EventType::BillingPaymentCaptured) => {
            match event.data.decode::<BillingPaymentCaptured>() {
                Ok(payment) => (payment.bill_id.to_string(), false),
                Err(_) => return,
            }
        }
        Some(EventType::BillingBillSettled) => match event.data.decode::<BillingBillSettled>() {
            Ok(bill) => (bill.bill_id.to_string(), true),
            Err(_) => return,
        },
        _ => return,
    };
    let Some((event_id, held)) = state
        .held_voids
        .iter()
        .find(|(_, held)| held.bill_id == bill_id)
        .map(|(event_id, held)| (event_id.clone(), held.clone()))
    else {
        return;
    };
    sold::void(&mut state.sold, &mut state.revenue, &bill_id);
    voids::void(
        &mut state.voids,
        &mut state.revenue,
        &mut state.cash,
        (&held.business_date, held.shift_id.as_deref()),
        &bill_id,
    );
    vendors::void(&mut state.vendors, &bill_id);
    channels::void(&mut state.channels, &mut state.revenue, &bill_id);
    if settled {
        state.held_voids.remove(&event_id);
    }
}

/// Lets go of the voids more than `days` trading days older than `newest`, and counts them.
pub(super) fn drop_older(state: &mut StoredRollups, newest: &str, days: u32) {
    let Some(oldest) = day_number(newest).map(|day| day.saturating_sub(i64::from(days))) else {
        return;
    };
    let before = state.held_voids.len();
    state
        .held_voids
        .retain(|_, void| day_number(&void.business_date).is_none_or(|day| day >= oldest));
    let gone = u64::try_from(before - state.held_voids.len()).unwrap_or(u64::MAX);
    state.voids_dropped = state.voids_dropped.saturating_add(gone);
}

/// `YYYY-MM-DD` as a count of days, to compare two dates by.
fn day_number(date: &str) -> Option<i64> {
    let mut parts = date.splitn(3, '-').map(|part| part.parse::<i64>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    // A year that begins in March, so that a leap day is its last.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    Some(
        365 * year + year.div_euclid(4) - year.div_euclid(100)
            + year.div_euclid(400)
            + (153 * month + 2) / 5
            + day,
    )
}

#[cfg(test)]
mod tests {
    use super::{HeldVoid, StoredRollups, day_number, drop_older};

    #[test]
    fn a_date_counts_its_days() {
        let days = |from: &str, to: &str| {
            day_number(to).expect("a date") - day_number(from).expect("a date")
        };
        assert_eq!(days("2027-12-31", "2028-01-01"), 1);
        assert_eq!(days("2028-02-28", "2028-03-01"), 2, "a leap year");
        assert_eq!(days("2026-01-01", "2027-01-01"), 365);
        assert_eq!(day_number("not a date"), None);
    }

    #[test]
    fn a_void_older_than_what_is_kept_goes() {
        let mut state = StoredRollups::default();
        for (event_id, date) in [
            ("A", "2026-11-23"),
            ("B", "2026-11-24"),
            ("C", "2026-12-01"),
        ] {
            let held = HeldVoid {
                bill_id: event_id.to_owned(),
                business_date: date.to_owned(),
                shift_id: None,
            };
            state.held_voids.insert(event_id.to_owned(), held);
        }
        drop_older(&mut state, "2026-12-01", 7);
        assert_eq!(state.held_voids.keys().collect::<Vec<_>>(), ["B", "C"]);
        assert_eq!(state.voids_dropped, 1);
    }
}
