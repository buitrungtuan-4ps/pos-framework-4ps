// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Which events a store's rollup has counted, by id
//! ([ADR-0384](../../../../../docs/adr/0384-a-report-counts-an-event-once-by-its-id.md)).
//!
//! The cursor counts each row of the log once. An event the cloud lost, or whose month was archived, and
//! that the store sends again is a new row at a new position, so a pass also leaves out the ids it has
//! counted. An event above the highest id counted never was; only the others are looked up, among the ids
//! of the days inside them.

use std::collections::{BTreeMap, BTreeSet};

use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::ids::EventId;

/// Counted ids by the day inside them ([`id_day`]).
pub type CountedIds = BTreeMap<i32, BTreeSet<EventId>>;

const DAY_MS: u64 = 24 * 60 * 60 * 1_000;

/// The day inside `event_id`: the UTC day of its timestamp, counted from 1970-01-01. Not the business
/// date, which the id does not hold: one id is always looked for in one place.
#[must_use]
pub fn id_day(event_id: EventId) -> i32 {
    // 48 bits of milliseconds are at most 3.3 million days.
    i32::try_from(event_id.as_ulid().timestamp_ms() / DAY_MS).unwrap_or(i32::MAX)
}

/// The days whose counted ids say whether an event of `batch` was counted before. None where every event
/// is above `highest`, as those of a store that sends in order are.
#[must_use]
pub fn days_to_look_up(
    batch: &[EventEnvelope<RawPayload>],
    highest: Option<EventId>,
) -> BTreeSet<i32> {
    batch
        .iter()
        .filter(|event| highest.is_some_and(|highest| event.event_id <= highest))
        .map(|event| id_day(event.event_id))
        .collect()
}

/// The events of `batch` that `counted` does not hold, the first of each id, and the ids they add.
#[must_use]
pub fn not_counted<'a>(
    batch: &'a [EventEnvelope<RawPayload>],
    counted: &CountedIds,
) -> (Vec<&'a EventEnvelope<RawPayload>>, CountedIds) {
    let mut added = CountedIds::new();
    let events = batch
        .iter()
        .filter(|event| {
            let day = id_day(event.event_id);
            let before = counted
                .get(&day)
                .is_some_and(|ids| ids.contains(&event.event_id));
            !before && added.entry(day).or_default().insert(event.event_id)
        })
        .collect();
    added.retain(|_, ids| !ids.is_empty());
    (events, added)
}

#[cfg(test)]
mod tests {
    use pos_contract_tests::fixtures;
    use pos_proto::ids::{EventId, StoreId};
    use pos_proto::ulid::Ulid;

    use super::{CountedIds, days_to_look_up, id_day, not_counted};

    fn id(ms: u64, low: u128) -> EventId {
        EventId::new(Ulid::from_parts(ms, low))
    }

    #[test]
    fn an_id_is_looked_up_by_the_day_inside_it_and_only_below_the_highest() {
        let mut events = fixtures::activations(StoreId::new(Ulid::from_u128(1)), 1, 3);
        events[0].event_id = id(86_399_999, 1);
        events[1].event_id = id(86_400_000, 1);
        events[2].event_id = id(3 * 86_400_000, 1);
        assert_eq!(id_day(events[0].event_id), 0);
        assert_eq!(id_day(events[1].event_id), 1);
        assert!(days_to_look_up(&events, None).is_empty());
        let highest = events[1].event_id;
        let days: Vec<i32> = days_to_look_up(&events, Some(highest))
            .into_iter()
            .collect();
        assert_eq!(days, [0, 1]);
    }

    #[test]
    fn an_id_is_let_through_once_even_twice_in_one_page() {
        let mut events = fixtures::activations(StoreId::new(Ulid::from_u128(1)), 1, 3);
        events[2].event_id = events[1].event_id;
        let (first, added) = not_counted(&events, &CountedIds::new());
        assert_eq!(first.len(), 2);
        let (again, none) = not_counted(&events, &added);
        assert!(again.is_empty() && none.is_empty());
    }
}
