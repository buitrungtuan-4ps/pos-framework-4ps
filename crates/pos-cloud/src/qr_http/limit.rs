// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The per-table limits on what a table's guests may do in the rate window: orders against
//! `qr.per_table_limit` (ADR-0057) and reads against `qr.guest_reads_per_window` (ADR-0316), each
//! on a counter of its own
//! ([ADR-0317](../../../../docs/adr/0317-a-guest-follows-their-order-on-a-bounded-stream-and-the-table-limit-can-be-shared.md)
//! decision 6).
//!
//! Where the counters live is the deployment's choice, `[guest_qr] table_limit` in `cloud.toml`:
//!
//! - **`process`** (the default): [`ProcessLimits`], an exact sliding window in this process's
//!   memory. Right for one replica, which is what the cloud runs (ADR-0003): with N replicas
//!   behind a balancer a table would get N times its budget. It resets on restart, which for a
//!   nuisance guard (the signed token is the security boundary) is an accepted trade.
//! - **`shared`**: [`SharedLimits`], one row per store, table and budget in PostgreSQL holding the
//!   previous and the current window's counts. The count is the sliding-window estimate
//!   ([`estimate`]): the current window's, plus the previous window's weighted by how much of it
//!   the sliding window still covers. Right for any number of replicas, at one read and one upsert
//!   per request let through. Rows are bounded by the tables printed: two per table.
//!
//! Both fail open: a counter that cannot be read counts nothing, as a restart already does, and is
//! logged.

use core::fmt::Debug;
use core::time::Duration;
use std::collections::HashMap;
use std::sync::Mutex;

use pos_ports::dynamic::BoxFuture;
use pos_proto::ids::{StoreId, TableId, TenantId};

/// Above this many tables tracked, a count first forgets every table with no submission inside
/// [`SWEEP_HORIZON_MS`] (or the window asked for, if longer), so the counters have an explicit
/// ceiling rather than one set by how many codes are printed.
const SWEEP_TABLES: usize = 4_096;
/// How long a table with no submission is remembered once the counters are over [`SWEEP_TABLES`].
const SWEEP_HORIZON_MS: i64 = 86_400_000;

/// Which of a table's budgets a request counts against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Budget {
    /// Orders sent, against `qr.per_table_limit`.
    Orders,
    /// Menu and order-status reads, against `qr.guest_reads_per_window`.
    Reads,
}

impl Budget {
    /// The budget's name as the shared table keeps it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Orders => "orders",
            Self::Reads => "reads",
        }
    }
}

/// One table's budget: whose table, and which budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TableBudget {
    /// The tenant the token names.
    pub tenant: TenantId,
    /// The store the token names.
    pub store: StoreId,
    /// The table the token names.
    pub table: TableId,
    /// Which budget.
    pub budget: Budget,
}

/// Counts what a table's guests did in the rate window, and lets a request through while there is room.
pub trait TableLimiter: Send + Sync + Debug {
    /// How many requests `key` made in the `window` ending at `now_ms`.
    fn count<'a>(
        &'a self,
        key: &'a TableBudget,
        now_ms: i64,
        window: Duration,
    ) -> BoxFuture<'a, u32>;

    /// Counts one request of `key` at `now_ms` if the window has fewer than `limit`, and returns
    /// whether it did. One step, so requests at the same moment never pass the limit together.
    fn take<'a>(
        &'a self,
        key: &'a TableBudget,
        now_ms: i64,
        window: Duration,
        limit: u32,
    ) -> BoxFuture<'a, bool>;

    /// In how many whole seconds the `window` has room for a request of `key` again, if nothing more
    /// is counted: what a refusal's `Retry-After` says. At least one.
    fn free_in_secs<'a>(
        &'a self,
        key: &'a TableBudget,
        now_ms: i64,
        window: Duration,
        limit: u32,
    ) -> BoxFuture<'a, u64>;
}

/// The first whole second from `now_ms` at which `count` is under `limit`, at least one and at most two
/// windows, when a shared row has aged out. By halves, as a count with nothing added only falls.
fn first_free_second(now_ms: i64, window: Duration, limit: u32, count: impl Fn(i64) -> u32) -> u64 {
    let (mut low, mut high) = (1, window.as_secs().saturating_add(1).saturating_mul(2));
    while low < high {
        let middle = low + (high - low) / 2;
        let later = i64::try_from(middle)
            .unwrap_or(i64::MAX)
            .saturating_mul(1_000);
        if count(now_ms.saturating_add(later)) < limit {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    low
}

/// The exact sliding windows in this process: one [`TableRateLimiter`] per budget.
#[derive(Debug, Default)]
pub struct ProcessLimits {
    orders: TableRateLimiter,
    reads: TableRateLimiter,
}

impl ProcessLimits {
    /// Empty counters.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    const fn of(&self, budget: Budget) -> &TableRateLimiter {
        match budget {
            Budget::Orders => &self.orders,
            Budget::Reads => &self.reads,
        }
    }
}

impl TableLimiter for ProcessLimits {
    fn count<'a>(
        &'a self,
        key: &'a TableBudget,
        now_ms: i64,
        window: Duration,
    ) -> BoxFuture<'a, u32> {
        let counted = self
            .of(key.budget)
            .count_in_window(key.store, key.table, now_ms, window);
        Box::pin(async move { counted })
    }

    fn take<'a>(
        &'a self,
        key: &'a TableBudget,
        now_ms: i64,
        window: Duration,
        limit: u32,
    ) -> BoxFuture<'a, bool> {
        let taken = self
            .of(key.budget)
            .take(key.store, key.table, now_ms, window, limit);
        Box::pin(async move { taken })
    }

    fn free_in_secs<'a>(
        &'a self,
        key: &'a TableBudget,
        now_ms: i64,
        window: Duration,
        limit: u32,
    ) -> BoxFuture<'a, u64> {
        let times = self.of(key.budget).times(key.store, key.table);
        let held = window_ms(window);
        let seconds = first_free_second(now_ms, window, limit, |at| {
            let cutoff = at.saturating_sub(held);
            let counted = times.iter().filter(|&&time| time >= cutoff).count();
            u32::try_from(counted).unwrap_or(u32::MAX)
        });
        Box::pin(async move { seconds })
    }
}

/// One shared counter row: the window it counts in, when its current window began, and the
/// counts of the current and the previous window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowCounts {
    /// The window length the row was counted in, in milliseconds.
    pub window_ms: i64,
    /// When the current window began: a multiple of `window_ms` since the epoch.
    pub current_start_ms: i64,
    /// Requests in the current window.
    pub current: u32,
    /// Requests in the window before it.
    pub previous: u32,
}

/// The sliding-window estimate at `now_ms` over `window_ms` from a row: the current window's count
/// plus the previous window's, weighted by the part of it the sliding window still covers, rounded
/// up so the estimate never undercounts a whole request. A row counted in another window length, or
/// two or more windows old, counts nothing.
#[must_use]
pub fn estimate(row: &WindowCounts, now_ms: i64, window_ms: i64) -> u32 {
    if window_ms <= 0 || row.window_ms != window_ms {
        return 0;
    }
    let start = now_ms.saturating_sub(now_ms.rem_euclid(window_ms));
    let (current, previous) = if start <= row.current_start_ms {
        (row.current, row.previous)
    } else if start == row.current_start_ms.saturating_add(window_ms) {
        (0, row.current)
    } else {
        return 0;
    };
    let into = now_ms.saturating_sub(start).clamp(0, window_ms);
    let left = i128::from(window_ms - into);
    let weighted =
        (i128::from(previous) * left + i128::from(window_ms) - 1) / i128::from(window_ms);
    u32::try_from(weighted)
        .unwrap_or(u32::MAX)
        .saturating_add(current)
}

/// Where the shared rows live: PostgreSQL in the binary.
pub trait WindowCounterStore: Send + Sync + Debug {
    /// The row for `key`, or `None` when it has none.
    ///
    /// # Errors
    ///
    /// What went wrong, if it could not be read.
    fn read<'a>(
        &'a self,
        key: &'a TableBudget,
    ) -> BoxFuture<'a, Result<Option<WindowCounts>, String>>;

    /// Adds one to `key`'s row at `now_ms` in `window_ms` if its [`estimate`] is under `limit`, in one
    /// step, and returns whether it did. The window rolls as [`estimate`] reads it: the same window
    /// adds to the current count, the next one moves the current count to the previous, and anything
    /// else starts over.
    ///
    /// # Errors
    ///
    /// What went wrong, if it could not be written.
    fn take<'a>(
        &'a self,
        key: &'a TableBudget,
        now_ms: i64,
        window_ms: i64,
        limit: u32,
    ) -> BoxFuture<'a, Result<bool, String>>;
}

impl<T: WindowCounterStore + ?Sized> WindowCounterStore for std::sync::Arc<T> {
    fn read<'a>(
        &'a self,
        key: &'a TableBudget,
    ) -> BoxFuture<'a, Result<Option<WindowCounts>, String>> {
        (**self).read(key)
    }

    fn take<'a>(
        &'a self,
        key: &'a TableBudget,
        now_ms: i64,
        window_ms: i64,
        limit: u32,
    ) -> BoxFuture<'a, Result<bool, String>> {
        (**self).take(key, now_ms, window_ms, limit)
    }
}

/// The counters every replica shares, over a [`WindowCounterStore`].
#[derive(Debug)]
pub struct SharedLimits<S> {
    store: S,
}

impl<S> SharedLimits<S> {
    /// Counts in `store`.
    #[must_use]
    pub const fn new(store: S) -> Self {
        Self { store }
    }
}

/// A window as whole milliseconds, never below one.
fn window_ms(window: Duration) -> i64 {
    i64::try_from(window.as_millis()).unwrap_or(i64::MAX).max(1)
}

impl<S: WindowCounterStore> TableLimiter for SharedLimits<S> {
    fn count<'a>(
        &'a self,
        key: &'a TableBudget,
        now_ms: i64,
        window: Duration,
    ) -> BoxFuture<'a, u32> {
        Box::pin(async move {
            match self.store.read(key).await {
                Ok(row) => row.map_or(0, |row| estimate(&row, now_ms, window_ms(window))),
                Err(error) => {
                    tracing::warn!(store = %key.store, %error, "a shared table counter could not be read; it counts nothing");
                    0
                }
            }
        })
    }

    fn take<'a>(
        &'a self,
        key: &'a TableBudget,
        now_ms: i64,
        window: Duration,
        limit: u32,
    ) -> BoxFuture<'a, bool> {
        Box::pin(async move {
            let taken = self.store.take(key, now_ms, window_ms(window), limit).await;
            taken.unwrap_or_else(|error| {
                tracing::warn!(store = %key.store, %error, "a shared table counter could not be written; the request is let through");
                true
            })
        })
    }

    fn free_in_secs<'a>(
        &'a self,
        key: &'a TableBudget,
        now_ms: i64,
        window: Duration,
        limit: u32,
    ) -> BoxFuture<'a, u64> {
        Box::pin(async move {
            // A row that cannot be read counts nothing, as in `count`: one second.
            let row = self.store.read(key).await.ok().flatten();
            first_free_second(now_ms, window, limit, |at| {
                row.map_or(0, |row| estimate(&row, at, window_ms(window)))
            })
        })
    }
}

/// The same rolling rows as the shared table, in memory: for a test of what several replicas
/// sharing one database see. At most [`SWEEP_TABLES`] rows; a new row past that is refused.
#[derive(Debug, Default)]
pub struct MemoryWindowCounters {
    rows: Mutex<HashMap<TableBudget, WindowCounts>>,
}

impl WindowCounterStore for MemoryWindowCounters {
    fn read<'a>(
        &'a self,
        key: &'a TableBudget,
    ) -> BoxFuture<'a, Result<Option<WindowCounts>, String>> {
        let row = self
            .rows
            .lock()
            .map_err(|_poisoned| "the counters are poisoned".to_owned())
            .map(|rows| rows.get(key).copied());
        Box::pin(async move { row })
    }

    fn take<'a>(
        &'a self,
        key: &'a TableBudget,
        now_ms: i64,
        window_ms: i64,
        limit: u32,
    ) -> BoxFuture<'a, Result<bool, String>> {
        let added = self
            .rows
            .lock()
            .map_err(|_poisoned| "the counters are poisoned".to_owned())
            .and_then(|mut rows| {
                if !rows.contains_key(key) && rows.len() >= SWEEP_TABLES {
                    return Err("the counters are full".to_owned());
                }
                let counted = rows
                    .get(key)
                    .map_or(0, |held| estimate(held, now_ms, window_ms));
                if counted >= limit {
                    return Ok(false);
                }
                let start = now_ms.saturating_sub(now_ms.rem_euclid(window_ms.max(1)));
                let rolled = rows.get(key).map_or(
                    WindowCounts {
                        window_ms,
                        current_start_ms: start,
                        current: 1,
                        previous: 0,
                    },
                    |held| roll(held, start, window_ms),
                );
                rows.insert(*key, rolled);
                Ok(true)
            });
        Box::pin(async move { added })
    }
}

/// `held` after one more request in the window starting at `start`: the rule the shared table's
/// upsert follows.
#[must_use]
pub fn roll(held: &WindowCounts, start: i64, window_ms: i64) -> WindowCounts {
    let fresh = WindowCounts {
        window_ms,
        current_start_ms: start,
        current: 1,
        previous: 0,
    };
    if held.window_ms != window_ms {
        fresh
    } else if start <= held.current_start_ms {
        WindowCounts {
            current: held.current.saturating_add(1),
            ..*held
        }
    } else if start == held.current_start_ms.saturating_add(window_ms) {
        WindowCounts {
            previous: held.current,
            ..fresh
        }
    } else {
        fresh
    }
}

/// An in-memory, per-`(store, table)` sliding-window counter of QR submissions.
#[derive(Debug, Default)]
pub struct TableRateLimiter {
    hits: Mutex<HashMap<(StoreId, TableId), Vec<i64>>>,
}

impl TableRateLimiter {
    /// A fresh, empty limiter.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// How many submissions this table has made within `window` ending at `now_ms`, pruning older
    /// entries as it counts. A table left with none is forgotten, and past [`SWEEP_TABLES`] every
    /// table idle for [`SWEEP_HORIZON_MS`] (or `window`, if longer) is too.
    fn count_in_window(
        &self,
        store: StoreId,
        table: TableId,
        now_ms: i64,
        window: Duration,
    ) -> u32 {
        let window_ms: i64 = window.as_millis().try_into().unwrap_or(i64::MAX);
        let cutoff = now_ms.saturating_sub(window_ms);
        let mut hits = self
            .hits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if hits.len() > SWEEP_TABLES {
            let horizon = now_ms.saturating_sub(window_ms.max(SWEEP_HORIZON_MS));
            hits.retain(|_key, times| times.last().is_some_and(|&last| last >= horizon));
        }
        let key = (store, table);
        let Some(entry) = hits.get_mut(&key) else {
            return 0;
        };
        entry.retain(|&at| at >= cutoff);
        let count = entry.len();
        if count == 0 {
            hits.remove(&key);
        }
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    /// When each request of this table still counted was made.
    fn times(&self, store: StoreId, table: TableId) -> Vec<i64> {
        self.hits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&(store, table))
            .cloned()
            .unwrap_or_default()
    }

    /// How many tables the counters hold.
    #[cfg(test)]
    fn tracked(&self) -> usize {
        self.hits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    /// Counts one request of this table at `now_ms` if the `window` ending there holds fewer than
    /// `limit`, under one lock, and returns whether it did.
    fn take(
        &self,
        store: StoreId,
        table: TableId,
        now_ms: i64,
        window: Duration,
        limit: u32,
    ) -> bool {
        let mut hits = self
            .hits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let cutoff = now_ms.saturating_sub(window_ms(window));
        let counted = hits
            .get(&(store, table))
            .map_or(0, |times| times.iter().filter(|&&at| at >= cutoff).count());
        if u32::try_from(counted).unwrap_or(u32::MAX) >= limit {
            return false;
        }
        hits.entry((store, table)).or_default().push(now_ms);
        true
    }
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use pos_proto::ids::{StoreId, TableId, TenantId};
    use pos_proto::ulid::Ulid;

    use super::{
        Budget, MemoryWindowCounters, ProcessLimits, SWEEP_HORIZON_MS, SWEEP_TABLES, SharedLimits,
        TableBudget, TableLimiter, TableRateLimiter, WindowCounts, estimate, roll,
    };

    fn store() -> StoreId {
        StoreId::new(Ulid::from_u128(1))
    }
    fn table() -> TableId {
        TableId::new(Ulid::from_u128(2))
    }

    #[test]
    fn the_rate_limiter_counts_within_the_window_and_prunes() {
        let limiter = TableRateLimiter::new();
        let window = Duration::from_secs(60);
        // Two hits at t=0 and t=30s.
        assert!(limiter.take(store(), table(), 0, window, u32::MAX));
        assert!(limiter.take(store(), table(), 30_000, window, u32::MAX));
        assert_eq!(
            limiter.count_in_window(store(), table(), 30_000, window),
            2,
            "both hits are within the 60s window"
        );
        // At t=90s the first hit (t=0) has aged out of the 60s window.
        assert_eq!(
            limiter.count_in_window(store(), table(), 90_000, window),
            1,
            "the first hit aged out"
        );
    }

    #[test]
    fn the_rate_limiter_is_per_table() {
        let limiter = TableRateLimiter::new();
        let window = Duration::from_secs(60);
        let other_table = TableId::new(Ulid::from_u128(3));
        assert!(limiter.take(store(), table(), 0, window, u32::MAX));
        assert_eq!(limiter.count_in_window(store(), other_table, 0, window), 0);
        assert_eq!(limiter.count_in_window(store(), table(), 0, window), 1);
    }

    /// A table whose window has emptied is forgotten, and a table that never submitted is never
    /// remembered (phase 9 security review, finding G5).
    #[test]
    fn the_rate_limiter_forgets_a_table_with_nothing_in_its_window() {
        let limiter = TableRateLimiter::new();
        let window = Duration::from_secs(60);
        assert_eq!(limiter.count_in_window(store(), table(), 0, window), 0);
        assert_eq!(limiter.tracked(), 0, "counting stores nothing");
        assert!(limiter.take(store(), table(), 0, window, u32::MAX));
        assert_eq!(limiter.tracked(), 1);
        assert_eq!(limiter.count_in_window(store(), table(), 61_000, window), 0);
        assert_eq!(limiter.tracked(), 0, "an empty window is forgotten");
    }

    /// Past the ceiling, every table idle for the horizon is forgotten at the next count, and a table
    /// still inside it is kept with its hits.
    #[test]
    fn the_rate_limiter_has_a_ceiling() {
        let limiter = TableRateLimiter::new();
        let window = Duration::from_secs(60);
        let idle = u128::try_from(SWEEP_TABLES).expect("fits") + 1;
        for n in 0..idle {
            assert!(limiter.take(
                store(),
                TableId::new(Ulid::from_u128(1_000 + n)),
                0,
                window,
                u32::MAX
            ));
        }
        let now = SWEEP_HORIZON_MS + 1;
        assert!(limiter.take(store(), table(), now, window, u32::MAX));
        assert!(limiter.tracked() > SWEEP_TABLES);
        assert_eq!(limiter.count_in_window(store(), table(), now, window), 1);
        assert_eq!(
            limiter.tracked(),
            1,
            "only the table inside the horizon is kept"
        );
    }

    #[test]
    fn the_estimate_weights_the_previous_window_by_what_it_still_covers() {
        let row = WindowCounts {
            window_ms: 60_000,
            current_start_ms: 60_000,
            current: 2,
            previous: 10,
        };
        // A quarter into the current window, three quarters of the previous one still count.
        assert_eq!(estimate(&row, 75_000, 60_000), 2 + 8);
        // In the next window the current count becomes the previous one.
        assert_eq!(estimate(&row, 150_000, 60_000), 1);
        // Two windows on, or in another window length, nothing counts.
        assert_eq!(estimate(&row, 180_000, 60_000), 0);
        assert_eq!(estimate(&row, 75_000, 30_000), 0);
    }

    #[test]
    fn a_roll_adds_moves_or_starts_over() {
        let held = WindowCounts {
            window_ms: 60_000,
            current_start_ms: 60_000,
            current: 3,
            previous: 1,
        };
        assert_eq!(roll(&held, 60_000, 60_000).current, 4);
        assert_eq!(
            roll(&held, 0, 60_000).current,
            4,
            "a replica whose clock is behind"
        );
        let next = roll(&held, 120_000, 60_000);
        assert_eq!(
            (next.previous, next.current, next.current_start_ms),
            (3, 1, 120_000)
        );
        let later = roll(&held, 240_000, 60_000);
        assert_eq!((later.previous, later.current), (0, 1));
        assert_eq!(
            roll(&held, 60_000, 30_000).current,
            1,
            "a new window length starts over"
        );
    }

    /// ADR-0317 decision 6: two replicas sharing the counters give a table one budget, not two.
    #[tokio::test]
    async fn two_replicas_sharing_the_counters_give_a_table_one_budget() {
        let shared = std::sync::Arc::new(MemoryWindowCounters::default());
        let replicas = [SharedLimits::new(shared.clone()), SharedLimits::new(shared)];
        let key = TableBudget {
            tenant: TenantId::new(Ulid::from_u128(9)),
            store: store(),
            table: table(),
            budget: Budget::Orders,
        };
        let window = Duration::from_secs(60);
        for (n, replica) in replicas.iter().cycle().take(6).enumerate() {
            assert!(
                replica
                    .take(&key, 1_000 + i64::try_from(n).expect("small"), window, 6)
                    .await
            );
        }
        for replica in &replicas {
            assert_eq!(replica.count(&key, 2_000, window).await, 6);
            assert!(!replica.take(&key, 2_000, window, 6).await, "none is left");
        }
        let reads = TableBudget {
            budget: Budget::Reads,
            ..key
        };
        assert_eq!(
            replicas[0].count(&reads, 2_000, window).await,
            0,
            "a budget of its own"
        );
    }

    /// A refusal says when to come back, and a request made then is let through, one a second earlier
    /// is not: exactly where this process counts, and as the shared rows estimate it.
    #[tokio::test]
    async fn a_refused_table_is_told_when_its_window_has_room() {
        let key = TableBudget {
            tenant: TenantId::new(Ulid::from_u128(9)),
            store: store(),
            table: table(),
            budget: Budget::Orders,
        };
        let window = Duration::from_secs(60);
        let process: Box<dyn TableLimiter> = Box::new(ProcessLimits::new());
        let shared: Box<dyn TableLimiter> =
            Box::new(SharedLimits::new(MemoryWindowCounters::default()));
        for (limiter, expected) in [(process, 41), (shared, 70)] {
            assert_eq!(limiter.free_in_secs(&key, 0, window, 2).await, 1, "free");
            assert!(limiter.take(&key, 0, window, 2).await);
            assert!(limiter.take(&key, 10_000, window, 2).await);
            assert!(!limiter.take(&key, 20_000, window, 2).await);
            let wait = limiter.free_in_secs(&key, 20_000, window, 2).await;
            assert_eq!(wait, expected);
            let then = 20_000 + i64::try_from(wait).expect("small") * 1_000;
            assert!(limiter.count(&key, then - 1_000, window).await >= 2);
            assert!(limiter.take(&key, then, window, 2).await);
        }
    }

    /// Requests at one moment take what is left of the limit and no more, and a refused one is not
    /// counted, so the table has its budget back when the window has passed.
    #[test]
    fn requests_at_one_moment_take_the_limit_and_no_more() {
        let limiter = TableRateLimiter::new();
        let window = Duration::from_secs(60);
        let taken = std::thread::scope(|scope| {
            let asked: Vec<_> = (0..16)
                .map(|_| scope.spawn(|| limiter.take(store(), table(), 1_000, window, 5)))
                .collect();
            asked
                .into_iter()
                .map(|request| request.join().expect("join"))
                .filter(|taken| *taken)
                .count()
        });
        assert_eq!(taken, 5);
        assert_eq!(limiter.count_in_window(store(), table(), 1_000, window), 5);
        assert!(limiter.take(store(), table(), 62_000, window, 5));
    }
}
