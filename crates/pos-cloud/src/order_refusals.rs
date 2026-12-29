// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Telling a delivery vendor of a refusal no store sends
//! ([ADR-0377](../../../docs/adr/0377-a-vendor-or-partner-order-the-store-was-not-handed-expires.md)
//! decision 4).
//!
//! The queue marks each refusal it records of a vendor's order as due, an expiry or the store server's own,
//! and the mark goes once the vendor has been told: in the answer to its webhook, or by this. Each minute it
//! calls the vendor of every mark left, for [`TRIES_FOR`]. What is still untold then keeps its mark, which
//! the alert counts. A vendor whose connection has no answer address, or whose connector takes no answers,
//! cannot be told: its mark goes at once and is never counted. A refusal by a member of staff is the store's to send and is never marked.

use core::future::Future;
use core::num::NonZeroUsize;
use core::time::Duration;
use std::collections::BTreeMap;

use pos_proto::determinism::ClockSource;
use pos_proto::ids::{StoreId, TenantId};
use store_postgres::{PostgresOrderQueue, RefusalDueRow};

use crate::bounded::bounded;
use crate::connections::ConnectionStore;
use crate::connectors::answer::{AnswerKind, DeliveryAnswer, RejectReason, VendorCalls};
use crate::gateway::call::GatewayTransport;
use crate::order_expiry::INTERVAL;

/// How long a vendor is tried, from when its order was refused.
pub const TRIES_FOR: Duration = Duration::from_secs(10 * 60);

/// The most refusals one pass sends.
const PAGE: u32 = 1_000;

/// How many vendors are called beside each other, so a slow one holds up no other.
const VENDORS: NonZeroUsize = match NonZeroUsize::new(16) {
    Some(vendors) => vendors,
    None => NonZeroUsize::MIN,
};

/// How many calls one vendor is sent together.
const CALLS: NonZeroUsize = match NonZeroUsize::new(4) {
    Some(calls) => calls,
    None => NonZeroUsize::MIN,
};

/// Where the refusals still to be told are.
pub trait RefusalsDue: Send + Sync {
    /// Up to `limit` refusals recorded within the last `within`, oldest first.
    fn due(
        &self,
        within: Duration,
        limit: u32,
    ) -> impl Future<Output = Result<Vec<RefusalDueRow>, String>> + Send;

    /// Notes that the vendor of `queued_id` has been told.
    fn told(
        &self,
        tenant_id: &str,
        queued_id: &str,
    ) -> impl Future<Output = Result<(), String>> + Send;
}

impl RefusalsDue for PostgresOrderQueue {
    async fn due(&self, within: Duration, limit: u32) -> Result<Vec<RefusalDueRow>, String> {
        let within = i64::try_from(within.as_secs()).unwrap_or(i64::MAX);
        self.refusals_due(within, i64::from(limit))
            .await
            .map_err(|error| error.to_string())
    }

    async fn told(&self, tenant_id: &str, queued_id: &str) -> Result<(), String> {
        self.refusal_told(tenant_id, queued_id)
            .await
            .map_err(|error| error.to_string())
    }
}

/// What one pass came to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Told {
    /// Refusals a vendor took.
    pub told: u64,
    /// Refusals no vendor took this time.
    pub untold: u64,
    /// Refusals of vendors that, as their connection is set up, cannot be told.
    pub no_answers: u64,
}

/// What came of one refusal.
enum Outcome {
    Told,
    Untold,
    NoAnswers,
}

/// Tells each vendor of its refusals still due, once.
///
/// # Errors
///
/// What the queue answered, when it could not be read. A vendor that cannot be told is no error.
pub async fn tell_all<Q, S, C, T>(
    refusals: &Q,
    vendors: &VendorCalls<S, C, T>,
) -> Result<Told, String>
where
    Q: RefusalsDue,
    S: ConnectionStore + Sync,
    C: ClockSource,
    T: GatewayTransport + Send + Sync,
{
    let mut lanes: BTreeMap<String, Vec<RefusalDueRow>> = BTreeMap::new();
    for row in refusals.due(TRIES_FOR, PAGE).await? {
        lanes.entry(row.vendor_id.clone()).or_default().push(row);
    }
    let mut pass = Told::default();
    let lanes = lanes.into_values().map(|rows| async move {
        let mut lane = Told::default();
        let calls = rows.into_iter().map(|row| tell(refusals, vendors, row));
        bounded(calls, CALLS, |outcome| match outcome {
            Outcome::Told => lane.told += 1,
            Outcome::Untold => lane.untold += 1,
            Outcome::NoAnswers => lane.no_answers += 1,
        })
        .await;
        lane
    });
    bounded(lanes, VENDORS, |lane| {
        pass.told += lane.told;
        pass.untold += lane.untold;
        pass.no_answers += lane.no_answers;
    })
    .await;
    Ok(pass)
}

/// Tells one vendor of one refusal, and says what came of it.
async fn tell<Q, S, C, T>(
    refusals: &Q,
    vendors: &VendorCalls<S, C, T>,
    row: RefusalDueRow,
) -> Outcome
where
    Q: RefusalsDue,
    S: ConnectionStore + Sync,
    C: ClockSource,
    T: GatewayTransport + Send + Sync,
{
    let (Ok(tenant_id), Ok(store_id)) = (row.tenant_id.parse(), row.store_id.parse()) else {
        return Outcome::Untold;
    };
    let answer = DeliveryAnswer {
        kind: AnswerKind::Reject,
        prep_minutes: None,
        reason: Some(if row.expired {
            RejectReason::StoreUnavailable
        } else {
            RejectReason::StoreRefused
        }),
    };
    let place = (TenantId::new(tenant_id), StoreId::new(store_id));
    let outcome = vendors
        .tell(
            place,
            &row.vendor_id,
            Some(&row.external_reference),
            &answer,
        )
        .await;
    if let Err(why) = outcome
        && !why.by_set_up()
    {
        let next = u64::try_from(row.age_secs).unwrap_or(0) + INTERVAL.as_secs();
        if next >= TRIES_FOR.as_secs() {
            // By the cloud's own id: a sender chooses its reference, which may be a phone number.
            tracing::warn!(queued_id = %row.queued_id, ?why, "gave up telling a vendor its order was refused");
        }
        return Outcome::Untold;
    }
    if let Err(error) = refusals.told(&row.tenant_id, &row.queued_id).await {
        // The next pass does the same again, under the same idempotency key.
        tracing::warn!(queued_id = %row.queued_id, %error, "a refusal that is done with could not be noted");
    }
    if outcome.is_ok() {
        Outcome::Told
    } else {
        Outcome::NoAnswers
    }
}

/// Runs a pass every [`INTERVAL`] until `shutdown`, recording each tick's health.
pub async fn run<Q, S, C, T, H>(
    refusals: Q,
    vendors: VendorCalls<S, C, T>,
    clock: C,
    health: H,
    shutdown: impl Future<Output = ()>,
) where
    Q: RefusalsDue,
    S: ConnectionStore + Sync,
    C: ClockSource,
    T: GatewayTransport + Send + Sync,
    H: crate::health::TaskHealthStore,
{
    tokio::pin!(shutdown);
    loop {
        let pass = tell_all(&refusals, &vendors).await;
        if let Err(error) = &pass {
            tracing::error!(%error, "reading the refusals still due failed; the next pass tries again");
        }
        let ok = pass.is_ok();
        let Told {
            told,
            untold,
            no_answers,
        } = pass.unwrap_or_default();
        let detail = crate::health::tick_detail(
            ok,
            INTERVAL.as_secs(),
            serde_json::json!({ "told": told, "untold": untold, "no_answers": no_answers }),
        );
        if let Err(error) = health
            .record_tick(crate::health::ORDER_REFUSALS, clock.now(), &detail)
            .await
        {
            tracing::warn!(%error, "recording the order refusals' health failed");
        }
        tokio::select! {
            biased;
            () = &mut shutdown => return,
            () = tokio::time::sleep(INTERVAL) => {}
        }
    }
}
