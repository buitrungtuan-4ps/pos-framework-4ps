// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The store compares its log with the cloud's once a day
//! ([ADR-0381](../../../docs/adr/0381-a-store-compares-its-log-with-the-clouds-once-a-day.md)).
//!
//! It sends a count and the last chain hash of each closed business day. For a day that differs it names the
//! events it still holds, sends again those the cloud lacks over the ordinary event route, and then says so,
//! so that a day still short raises an alert. No event leaves the box that the cloud did not ask for.

use core::sync::atomic::{AtomicU32, Ordering};
use core::time::Duration;
use std::sync::Arc;

use cloud_sync_http::{CloudConnection, HttpLink, HttpTransport};
use pos_core::business_date::derive_business_date;
use pos_ports::message_link::MessageLink as _;
use pos_proto::ClockSource as _;
use pos_proto::ids::{EventId, StoreId};
use pos_proto::protocol::{Hello, HelloOutcome};
use pos_proto::time::{BusinessDate, Timestamp};
use store_sqlite::{DayTotal, SqliteStore};
use tokio::time::Instant;

use crate::app::Edge;
use crate::clock::SystemClock;
use crate::cloud_http::CloudHttpClient;
use crate::config::EdgeConfig;

/// How long after a comparison the next is due.
const EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// How long a due comparison waits for a quiet moment.
const PATIENCE: Duration = Duration::from_secs(4 * 60 * 60);
/// How long after a start the first is due, and by how much more at most, by store, so that a fleet started
/// together does not ask together. By then the store has opened and its vault is settled.
const FIRST_AFTER: Duration = Duration::from_secs(15 * 60);
const SPREAD_SECS: u64 = 60 * 60;
/// How long a failed comparison waits.
const RETRY_AFTER: Duration = Duration::from_secs(15 * 60);
/// How often the loop looks whether it may ask.
const LOOK_EVERY: Duration = Duration::from_secs(60);
/// The most days one comparison sends, the cloud's own limit.
const DAYS: u32 = 100;
/// How many events are sent again at once, and how long the store waits before the next, so that its own
/// sales, and a thousand stores at once, keep their place.
const BATCH: usize = 256;
const PACE: Duration = Duration::from_secs(10);

/// Why a comparison did not finish. Holds no event and no one's name, so it is safe to log.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct CompareError(String);

fn failed(error: impl core::fmt::Display) -> CompareError {
    CompareError(error.to_string())
}

/// What a comparison came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Compared {
    /// Events wait to be sent, so there is nothing to compare yet.
    NotYet,
    /// The cloud holds what the store committed.
    Equal,
    /// Some days differed.
    Differed {
        /// How many events were sent again.
        resent: u32,
        /// How many days still differ.
        days_left: usize,
    },
}

/// When the next comparison may run.
#[derive(Debug, Clone, Copy)]
struct Due {
    at: Instant,
    not_before: Instant,
}

impl Due {
    /// The first one of a store whose comparison starts at `started`.
    fn first(started: Instant, store_id: StoreId) -> Self {
        let spread = u64::try_from(store_id.as_ulid().to_u128() % u128::from(SPREAD_SECS));
        let at = started + Duration::from_secs(spread.unwrap_or(0));
        Self { at, not_before: at }
    }

    /// Whether to ask at `now`: due, and either the store is quiet or it has waited long enough.
    fn may_ask(self, now: Instant, quiet: bool) -> bool {
        now >= self.not_before && now >= self.at && (quiet || now >= self.at + PATIENCE)
    }

    fn after(self, now: Instant, outcome: &Result<Compared, CompareError>) -> Self {
        match outcome {
            Ok(Compared::NotYet) => self,
            Ok(_) => Self {
                at: now + EVERY,
                not_before: now + EVERY,
            },
            Err(_) => Self {
                not_before: now + RETRY_AFTER,
                ..self
            },
        }
    }
}

/// The comparison, over the store's own log and a transport that carries its credential.
#[derive(Debug)]
pub struct LogCompare<T> {
    edge: Arc<Edge<SqliteStore>>,
    transport: T,
    link: HttpLink<T>,
    pace: Duration,
    /// How many events were sent again that the cloud has not been told of, also over a failed comparison.
    resent: AtomicU32,
}

/// What the days route is sent.
#[derive(serde::Serialize)]
struct DaysWire<'a> {
    days: &'a [DayWire],
    /// How many events were sent again, once all that could be were.
    #[serde(skip_serializing_if = "Option::is_none")]
    resent: Option<u32>,
}

#[derive(serde::Serialize)]
struct DayWire {
    business_date: BusinessDate,
    events: u64,
    last_event_id: EventId,
    last_hash: String,
}

impl From<DayTotal> for DayWire {
    fn from(day: DayTotal) -> Self {
        Self {
            business_date: day.business_date,
            events: day.events,
            last_event_id: day.last_event_id,
            last_hash: day.last_hash.as_str().to_owned(),
        }
    }
}

#[derive(serde::Deserialize)]
struct DifferingWire {
    differing: Vec<BusinessDate>,
}

#[derive(serde::Deserialize)]
struct MissingWire {
    missing: Vec<EventId>,
}

impl<T: HttpTransport + Clone> LogCompare<T> {
    /// A comparison of `edge`'s log over `transport`, sending a batch again each `pace`.
    pub fn new(edge: Arc<Edge<SqliteStore>>, transport: T, pace: Duration) -> Self {
        let link = HttpLink::new(transport.clone(), edge.store_id());
        Self {
            edge,
            transport,
            link,
            pace,
            resent: AtomicU32::new(0),
        }
    }

    /// One comparison of the business days that had ended at `now`.
    ///
    /// # Errors
    ///
    /// The store's log or the cloud could not be reached, or the cloud refused. What was sent again until
    /// then stays sent, and the next comparison goes on from there.
    pub async fn compare_once(&self, now: Timestamp) -> Result<Compared, CompareError> {
        let session = self.edge.session();
        let today = derive_business_date(now, &session.timezone, session.cutoff).map_err(failed)?;
        let store_id = self.edge.store_id();
        let totals = self.edge.store().day_totals(store_id, today, DAYS).await;
        let Some(totals) = totals.map_err(failed)? else {
            return Ok(Compared::NotYet);
        };
        let days: Vec<DayWire> = totals.into_iter().map(DayWire::from).collect();
        let differing = self.ask_days(&days, None).await?;
        if differing.is_empty() && self.resent.load(Ordering::Relaxed) == 0 {
            return Ok(Compared::Equal);
        }
        for day in differing {
            self.resend(day).await?;
        }
        let resent = self.resent.load(Ordering::Relaxed);
        let days_left = self.ask_days(&days, Some(resent)).await?.len();
        self.resent.store(0, Ordering::Relaxed);
        Ok(Compared::Differed { resent, days_left })
    }

    async fn ask_days(
        &self,
        days: &[DayWire],
        resent: Option<u32>,
    ) -> Result<Vec<BusinessDate>, CompareError> {
        let answer: DifferingWire = self
            .post("reconcile/days", &DaysWire { days, resent })
            .await?;
        Ok(answer.differing)
    }

    /// Sends again the events of `day` the store still holds and the cloud does not, counting them.
    async fn resend(&self, day: BusinessDate) -> Result<(), CompareError> {
        let store_id = self.edge.store_id();
        let mut held = Vec::new();
        let mut after = Some(0);
        while let Some(from) = after {
            let part = self.edge.store().day_events(store_id, day, from).await;
            let part = part.map_err(failed)?;
            held.extend(part.event_ids);
            after = part.next;
        }
        for ids in held.chunks(BATCH * 16) {
            let asked = serde_json::json!({ "event_ids": ids });
            let answer: MissingWire = self.post("reconcile", &asked).await?;
            for batch in answer.missing.chunks(BATCH) {
                self.publish(batch).await?;
            }
        }
        Ok(())
    }

    async fn publish(&self, ids: &[EventId]) -> Result<(), CompareError> {
        let events = self
            .edge
            .store()
            .events_by_id(self.edge.store_id(), ids.to_vec());
        let events = events.await.map_err(failed)?;
        let mut left = events.as_slice();
        while !left.is_empty() {
            self.handshake().await?;
            // A batch too large for one request goes in as many as it takes.
            let accepted = self.link.publish(left).await.map_err(failed)?.accepted;
            let taken = usize::try_from(accepted).unwrap_or(usize::MAX);
            if taken == 0 {
                return Err(failed("the cloud took none of the events it asked for"));
            }
            left = left.get(taken..).unwrap_or_default();
            // Taken by one comparison at a time, so a load and a store lose nothing.
            let resent = self.resent.load(Ordering::Relaxed);
            self.resent
                .store(resent.saturating_add(accepted), Ordering::Relaxed);
            tokio::time::sleep(self.pace).await;
        }
        Ok(())
    }

    async fn handshake(&self) -> Result<(), CompareError> {
        let hello = Hello::current(self.edge.store_id(), crate::version::tag());
        match self.link.handshake(&hello).await.map_err(failed)? {
            HelloOutcome::Accepted { .. } => Ok(()),
            HelloOutcome::Refused { .. } => Err(failed(
                "the cloud speaks no protocol version this build does",
            )),
        }
    }

    /// One `POST` on the store's own `/sync` surface, whose answer is `200` and an `A`.
    async fn post<A: serde::de::DeserializeOwned>(
        &self,
        route: &str,
        body: &impl serde::Serialize,
    ) -> Result<A, CompareError> {
        let path = format!("/sync/stores/{}/{route}", self.edge.store_id());
        let body = serde_json::to_vec(body).map_err(failed)?;
        let response = self
            .transport
            .post_json(&path, body)
            .await
            .map_err(failed)?;
        if response.status != 200 {
            return Err(failed(format!(
                "the cloud answered {route} with {}",
                response.status
            )));
        }
        serde_json::from_slice(&response.body).map_err(failed)
    }

    /// Compares whenever it is due, for as long as the process lives, and calls `rest` after each time.
    /// Nothing here stops a sale.
    async fn run(self, rest: impl Fn()) {
        let mut due = Due::first(Instant::now(), self.edge.store_id());
        loop {
            tokio::time::sleep(LOOK_EVERY).await;
            let now = SystemClock.now();
            if !due.may_ask(Instant::now(), self.edge.is_quiet(now)) {
                continue;
            }
            let outcome = self.compare_once(now).await;
            rest();
            log(&outcome);
            due = due.after(Instant::now(), &outcome);
        }
    }
}

fn log(outcome: &Result<Compared, CompareError>) {
    match outcome {
        Ok(Compared::NotYet) => {}
        Ok(Compared::Equal) => tracing::info!("the cloud holds every event of the days compared"),
        Ok(Compared::Differed { resent, days_left }) => tracing::warn!(
            resent,
            days_left,
            "the cloud's log differed from this store's; what it lacked was sent again"
        ),
        Err(error) => {
            tracing::warn!(%error, "comparing the log with the cloud's failed; trying again later");
        }
    }
}

/// Starts the comparison, [`FIRST_AFTER`] from now. A store without a cloud, or not yet activated, has
/// nothing to compare with.
pub fn spawn(edge: Arc<Edge<SqliteStore>>, config: &EdgeConfig) {
    let Some(cloud_url) = config.cloud_url.clone() else {
        return;
    };
    let ca_file = config.cloud_ca_file.clone();
    tokio::spawn(async move {
        tokio::time::sleep(FIRST_AFTER).await;
        let Some(credential) = crate::server::device_credential().await else {
            tracing::info!("no device credential yet; the log is not compared with the cloud's");
            return;
        };
        let roots = crate::cloud_roots::load(ca_file).await;
        // A connection of its own, closed after each comparison: what is sent again in bulk must not hold a
        // sale up.
        match CloudConnection::trusting(&cloud_url, &roots) {
            Ok(connection) => {
                let client = CloudHttpClient::over(&connection, credential);
                LogCompare::new(edge, client, PACE)
                    .run(|| connection.close())
                    .await;
            }
            Err(error) => tracing::error!(%error, "the log cannot be compared with the cloud's"),
        }
    });
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use pos_proto::ids::StoreId;
    use pos_proto::ulid::Ulid;
    use tokio::time::Instant;

    use super::{CompareError, Compared, Due, EVERY, PATIENCE, RETRY_AFTER};

    const MINUTE: Duration = Duration::from_secs(60);

    #[test]
    fn a_comparison_waits_for_a_quiet_moment_but_not_for_ever() {
        let start = Instant::now();
        let due = Due::first(start, StoreId::new(Ulid::from_u128(3_600 * 7 + 90)));
        let first = start + Duration::from_secs(90);
        assert!(!due.may_ask(start + MINUTE, true), "not due");
        assert!(due.may_ask(first, true));
        assert!(!due.may_ask(first, false), "someone is being served");
        assert!(
            due.may_ask(first + PATIENCE, false),
            "a shop that never rests"
        );

        // Events still waiting to be sent leave it due; a failure waits a little; a finished one, a day.
        assert!(
            due.after(first, &Ok(Compared::NotYet))
                .may_ask(first + MINUTE, true)
        );
        let failed = due.after(first, &Err(CompareError("down".to_owned())));
        assert!(!failed.may_ask(first + MINUTE, true));
        assert!(failed.may_ask(first + RETRY_AFTER, true));
        let done = due.after(first, &Ok(Compared::Equal));
        assert!(!done.may_ask(first + EVERY - MINUTE, true));
        assert!(done.may_ask(first + EVERY, true));
    }

    #[test]
    fn stores_started_together_do_not_ask_together() {
        let start = Instant::now();
        let at = |store: u128| Due::first(start, StoreId::new(Ulid::from_u128(store))).at;
        assert_ne!(at(1), at(2));
        assert!(at(u128::MAX) <= start + 60 * MINUTE);
    }
}
