// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The sweep that keeps operational records for `operational_retention_days`
//! ([ADR-0282](../../../docs/adr/0282-alerts-can-be-emailed-and-operational-records-are-kept-for-a-configured-time.md)
//! decision 6).
//!
//! Daily, it deletes alerts resolved earlier than the window, console sessions that expired
//! earlier than it, guest QR order progress unchanged since before it (ADR-0317 decision 2), and
//! orders queued before it ([ADR-0367](../../../docs/adr/0367-a-queued-orders-content-is-dropped-once-the-store-has-answered.md)). The sessions matter most: each carries the IP address and user agent of a
//! console sign-in, and they were kept forever. Open alerts and live sessions are never touched.
//! `audit_log` is evidence, not an operational record, and is not swept here (ADR-0069).

use core::future::Future;
use core::time::Duration;

use pos_proto::determinism::ClockSource;
use pos_proto::time::Timestamp;

/// How often the sweep runs: daily, ample for a window measured in days.
pub const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

/// What one sweep removed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pruned {
    /// Resolved alerts past the window.
    pub alerts: u64,
    /// Expired console sessions past the window.
    pub sessions: u64,
    /// Guest QR order progress rows unchanged past the window.
    pub guest_orders: u64,
    /// Queued orders past the window that were answered or had expired (ADR-0367).
    pub orders: u64,
    /// Queued orders past the window that still waited: nobody served them.
    pub unserved_orders: u64,
}

/// Where the operational records live.
pub trait OperationalRecords: Send + Sync {
    /// Deletes what is older than `cutoff`, answering how much went.
    fn prune(&self, cutoff: Timestamp) -> impl Future<Output = Result<Pruned, String>> + Send;
}

impl OperationalRecords for store_postgres::PostgresStore {
    async fn prune(&self, cutoff: Timestamp) -> Result<Pruned, String> {
        let (alerts, sessions) = self
            .prune_operational(cutoff.as_milliseconds_since_epoch())
            .await
            .map_err(|error| error.to_string())?;
        let guest_orders = self
            .qr_guest()
            .prune_progress(cutoff.as_milliseconds_since_epoch())
            .await
            .map_err(|error| error.to_string())?;
        let orders = self
            .order_queue()
            .prune(cutoff.as_milliseconds_since_epoch())
            .await
            .map_err(|error| error.to_string())?;
        if orders.unserved > 0 {
            // By the cloud's own ids: a sender chooses its reference, which may be a phone number.
            tracing::warn!(
                orders = orders.unserved,
                queued_ids = ?orders.unserved_ids,
                "removed queued orders no store ever answered"
            );
        }
        Ok(Pruned {
            alerts,
            sessions,
            guest_orders,
            orders: orders.answered,
            unserved_orders: orders.unserved,
        })
    }
}

/// The instant `days` before `now`.
#[must_use]
pub fn cutoff(now: Timestamp, days: u32) -> Option<Timestamp> {
    let window_ms = i64::from(days).saturating_mul(24 * 60 * 60 * 1_000);
    Timestamp::from_milliseconds_since_epoch(
        now.as_milliseconds_since_epoch().saturating_sub(window_ms),
    )
    .ok()
}

/// Sweeps every [`INTERVAL`] until `shutdown`, recording each tick's health.
pub async fn run<R, C, H>(
    records: R,
    days: u32,
    clock: C,
    health: H,
    shutdown: impl Future<Output = ()>,
) where
    R: OperationalRecords,
    C: ClockSource,
    H: crate::health::TaskHealthStore,
{
    tokio::pin!(shutdown);
    loop {
        let now = clock.now();
        let outcome = match cutoff(now, days) {
            Some(cutoff) => records.prune(cutoff).await,
            None => Ok(Pruned::default()),
        };
        let detail = match outcome {
            Ok(pruned) => {
                if pruned != Pruned::default() {
                    tracing::info!(
                        alerts = pruned.alerts,
                        sessions = pruned.sessions,
                        guest_orders = pruned.guest_orders,
                        orders = pruned.orders,
                        unserved_orders = pruned.unserved_orders,
                        "operational retention removed records past the window"
                    );
                }
                crate::health::tick_detail(
                    true,
                    INTERVAL.as_secs(),
                    serde_json::json!({ "alerts": pruned.alerts, "sessions": pruned.sessions, "guest_orders": pruned.guest_orders, "orders": pruned.orders, "unserved_orders": pruned.unserved_orders, "days": days }),
                )
            }
            Err(error) => {
                tracing::error!(%error, "operational retention failed; will retry next interval");
                crate::health::tick_detail(false, INTERVAL.as_secs(), serde_json::json!({}))
            }
        };
        if let Err(error) = health
            .record_tick(crate::health::OPERATIONAL_RETENTION, clock.now(), &detail)
            .await
        {
            tracing::warn!(%error, "recording operational retention health failed");
        }
        tokio::select! {
            biased;
            () = &mut shutdown => return,
            () = tokio::time::sleep(INTERVAL) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use pos_proto::time::Timestamp;

    use super::{OperationalRecords, Pruned, cutoff};

    fn at(ms: i64) -> Timestamp {
        Timestamp::from_milliseconds_since_epoch(ms).expect("an instant")
    }

    #[test]
    fn the_cutoff_is_the_window_before_now() {
        let day = 24 * 60 * 60 * 1_000;
        assert_eq!(cutoff(at(100 * day), 90), Some(at(10 * day)));
        assert_eq!(
            cutoff(at(day), 90),
            Timestamp::from_milliseconds_since_epoch(-89 * day).ok()
        );
    }

    /// Records the cutoff it was asked to prune before.
    #[derive(Clone, Default)]
    struct Spy(std::sync::Arc<Mutex<Vec<Timestamp>>>);

    impl OperationalRecords for Spy {
        async fn prune(&self, cutoff: Timestamp) -> Result<Pruned, String> {
            self.0.lock().expect("lock").push(cutoff);
            Ok(Pruned {
                alerts: 2,
                sessions: 3,
                guest_orders: 4,
                orders: 5,
                unserved_orders: 6,
            })
        }
    }

    /// Records which task ticked.
    #[derive(Clone, Default)]
    struct Ticks(std::sync::Arc<Mutex<Vec<String>>>);

    impl crate::health::TaskHealthStore for Ticks {
        async fn record_tick(
            &self,
            task: &str,
            _at: Timestamp,
            _detail: &serde_json::Value,
        ) -> Result<(), crate::health::TaskHealthError> {
            self.0.lock().expect("lock").push(task.to_owned());
            Ok(())
        }

        async fn list_health(
            &self,
        ) -> Result<Vec<crate::health::TaskHealth>, crate::health::TaskHealthError> {
            Ok(Vec::new())
        }
    }

    #[tokio::test]
    async fn one_tick_prunes_before_the_window_and_records_its_health() {
        let day = 24 * 60 * 60 * 1_000;
        let spy = Spy::default();
        let ticks = Ticks::default();
        let clock = pos_fakes::FakeClock::new(at(100 * day));
        super::run(
            spy.clone(),
            90,
            clock,
            ticks.clone(),
            std::future::ready(()),
        )
        .await;
        assert_eq!(spy.0.lock().expect("lock").as_slice(), &[at(10 * day)]);
        assert_eq!(
            ticks.0.lock().expect("lock").as_slice(),
            [crate::health::OPERATIONAL_RETENTION.to_owned()]
        );
    }
}
