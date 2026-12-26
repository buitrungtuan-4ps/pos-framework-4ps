// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Which tables' printed codes still open the guest page at its old address, `/qr/#t=<token>`
//! ([ADR-0332](../../../docs/adr/0332-the-guest-pages-own-files-may-weigh-eighteen-and-a-half-kilobytes-gzip-for-hydration.md)
//! decision 3).
//!
//! The page at `/qr/` says so on its menu read (`pos-guest-address: table`). The cloud keeps the time
//! it last did, per table, so the console's QR sheet can name the tables to print again. A table id
//! and a time, no person. The map is in this process's memory and bounded: the oldest table seen
//! goes first, and a restart forgets everything. The prompt is advisory, so that is accepted.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use pos_proto::Timestamp;
use pos_proto::ids::{StoreId, TableId, TenantId};

/// How long a sighting keeps a table on the console's list: 14 days.
pub const OLD_ADDRESS_WINDOW_MS: i64 = 14 * 24 * 60 * 60 * 1000;

/// The tables held, and their keys in the order they were first held.
type Held = (
    HashMap<(TenantId, StoreId, TableId), Timestamp>,
    VecDeque<(TenantId, StoreId, TableId)>,
);

/// When each table's code was last opened at the old address, for at most `capacity` tables.
#[derive(Debug)]
pub struct OldAddresses {
    capacity: usize,
    held: Mutex<Held>,
}

impl Default for OldAddresses {
    /// Room for 16,384 tables: the default menu cache's 1,024 entries × 16 (ADR-0332).
    fn default() -> Self {
        Self::new(16 * 1024)
    }
}

impl OldAddresses {
    /// A record of at most `capacity` tables; `0` keeps none.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            held: Mutex::new((HashMap::new(), VecDeque::new())),
        }
    }

    /// The table's code was opened at the old address at `now`.
    pub fn record(&self, tenant: TenantId, store: StoreId, table: TableId, now: Timestamp) {
        if self.capacity == 0 {
            return;
        }
        let Ok(mut held) = self.held.lock() else {
            return;
        };
        let (map, order) = &mut *held;
        let key = (tenant, store, table);
        if map.insert(key, now).is_none() {
            order.push_back(key);
        }
        while map.len() > self.capacity {
            let Some(oldest) = order.pop_front() else {
                break;
            };
            map.remove(&oldest);
        }
    }

    /// When `table` of `store` was last seen at the old address, if within the window before `now`.
    #[must_use]
    pub fn seen(
        &self,
        tenant: TenantId,
        store: StoreId,
        table: TableId,
        now: Timestamp,
    ) -> Option<Timestamp> {
        let held = self.held.lock().ok()?;
        held.0.get(&(tenant, store, table)).copied().filter(|at| {
            now.as_milliseconds_since_epoch()
                .saturating_sub(at.as_milliseconds_since_epoch())
                <= OLD_ADDRESS_WINDOW_MS
        })
    }
}

#[cfg(test)]
mod tests {
    use pos_proto::Timestamp;
    use pos_proto::ids::{StoreId, TableId, TenantId};
    use pos_proto::ulid::Ulid;

    use super::{OLD_ADDRESS_WINDOW_MS, OldAddresses};

    fn at(ms: i64) -> Timestamp {
        Timestamp::from_milliseconds_since_epoch(ms).expect("a valid instant")
    }

    fn table(n: u128) -> TableId {
        TableId::new(Ulid::from_u128(n))
    }

    #[test]
    fn a_table_seen_is_listed_for_fourteen_days_and_the_oldest_goes_first() {
        let tenant = TenantId::new(Ulid::from_u128(1));
        let store = StoreId::new(Ulid::from_u128(2));
        let seen = OldAddresses::new(2);
        seen.record(tenant, store, table(1), at(1_000));
        assert_eq!(
            seen.seen(tenant, store, table(1), at(2_000)),
            Some(at(1_000))
        );
        assert_eq!(
            seen.seen(tenant, store, table(1), at(1_001 + OLD_ADDRESS_WINDOW_MS)),
            None
        );
        assert_eq!(
            seen.seen(
                tenant,
                StoreId::new(Ulid::from_u128(3)),
                table(1),
                at(2_000)
            ),
            None
        );
        seen.record(tenant, store, table(2), at(1_000));
        seen.record(tenant, store, table(3), at(1_000));
        assert_eq!(
            seen.seen(tenant, store, table(1), at(2_000)),
            None,
            "the oldest went first"
        );
        assert!(seen.seen(tenant, store, table(3), at(2_000)).is_some());
        let none = OldAddresses::new(0);
        none.record(tenant, store, table(1), at(1_000));
        assert_eq!(none.seen(tenant, store, table(1), at(1_000)), None);
    }
}
