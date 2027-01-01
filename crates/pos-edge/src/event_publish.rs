// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Draining the store's outbox to the cloud
//! ([ADR-0087](../../../docs/adr/0087-edge-relay-and-event-publish.md)).
//!
//! Every event the store commits lands in its **outbox** in commit order
//! ([ADR-0015](../../../docs/adr/0015-sqlite-access.md)). This loop is the other end of that
//! table: it publishes batches over the [`MessageLink`] port and acknowledges exactly what the far
//! side accepted. The cloud's consumer has been running since P7; until this slice there was no
//! publisher, so a committed sale never left the box.
//!
//! # Why commit → publish → acknowledge, in that order
//!
//! There is no transaction spanning the cloud and SQLite, and pretending otherwise would either lose
//! events on a crash or publish them twice ([`pos_ports::message_link`] is explicit about this). So
//! delivery is **at-least-once**: an event is acknowledged only once the stream has it, a crash
//! anywhere in the sequence replays the tail, and the cloud's ingest is idempotent by event id. The
//! outbox is what makes that safe, and what lets the counter keep selling while the cloud is
//! unreachable — the table simply grows.
//!
//! # Acceptance is a prefix, not a verdict
//!
//! [`PublishOutcome::accepted`] is a **count from the start of the batch**. A batch of fifty
//! accepted as thirty means thirty are durable and twenty are not; this loop acknowledges through
//! the thirtieth record's position and re-sends the rest on the next pass. Acknowledging the whole
//! batch would silently drop the tail, and re-sending the whole batch would make a link that is 60%
//! healthy behave like one that is 0% healthy.
//!
//! # Why a stopping store drains first
//!
//! On a box in a shop, a stop that leaves events in the outbox costs nothing: the SQLite file
//! survives, and the next boot publishes them. That stops being true the moment the *placement* is
//! torn down rather than restarted
//! ([ADR-0110](../../../docs/adr/0110-edge-placement-is-a-deployment-axis.md)) — a hosted edge's
//! container and its volume go together, and unsent events go with them. So a stop asks the loop
//! for one last drain, bounded by [`DRAIN_BUDGET`], and says plainly in the log whether it
//! finished. The budget is what keeps a stop a stop: a store whose cloud is unreachable must still
//! exit, and its events must still be in its own database when it does.

use core::future::Future;
use core::num::NonZeroU32;
use core::time::Duration;
use std::sync::Arc;

use pos_ports::event_store::{OutboxPosition, OutboxRecord};
use pos_ports::message_link::MessageLink;
use pos_proto::ClockSource;
use pos_proto::protocol::{Hello, HelloOutcome};
use pos_proto::text::ReleaseTag;

use crate::app::Edge;
use crate::clock::SystemClock;
use pos_edge_app::store::EdgeStore;

/// How long to wait after draining everything before looking again when no command said that it
/// wrote. A sale is sent within [`GATHER`] of its commit; this is the fallback for what is written
/// any other way.
const IDLE_INTERVAL: Duration = Duration::from_secs(5);

/// How long the loop waits after a command wrote before it reads the outbox, so what one tap or two
/// quick ones write goes out as one batch.
const GATHER: Duration = Duration::from_millis(200);

/// The shortest time between two passes a commit starts. In a busy store it bounds the requests, and
/// the cloud's transactions, to one a second; in a quiet one it is long past.
const SPACING: Duration = Duration::from_secs(1);

/// How long to wait after a failure — the link is down, the stream is full, or the store could not
/// be read. Nothing is lost meanwhile: the outbox holds, and the counter keeps trading (ADR-0001).
const RETRY_BACKOFF: Duration = Duration::from_secs(15);

/// How long to wait after a refused handshake. The cloud speaks no version this build does, which a
/// retry in seconds will not fix; back off far enough to be visible in a log rather than to drown it
/// ([`pos_proto::protocol`] is explicit that a refusal must not become a tight loop).
const REFUSED_BACKOFF: Duration = Duration::from_secs(300);

/// How long a stopping store spends emptying its outbox before it exits anyway.
///
/// Bounded, and bounded *well* under the service manager's own patience: `pos-edge.service` sets
/// `TimeoutStopSec=30`, and a drain that outlived it would be killed mid-batch rather than allowed
/// to finish — the same outcome as not draining, reached more slowly. Ten seconds leaves the
/// in-flight HTTP drain and process teardown the rest.
const DRAIN_BUDGET: Duration = Duration::from_secs(10);

/// How long [`crate::server::serve_until`] waits for that last drain before it stops waiting.
///
/// The drain bounds itself to [`DRAIN_BUDGET`], so this is that budget plus the headroom one
/// in-flight publish needs to return — enough that a loop obeying its own budget is always waited
/// out, and short enough that a link wedged inside a single call cannot hold the process open past
/// `TimeoutStopSec`. Whoever waits owns the deadline; the loop does not get to overrun it.
pub(crate) const STOP_GRACE: Duration = Duration::from_secs(15);

/// What one pass over the outbox did.
///
/// Three outcomes rather than a count, because `0` was ambiguous in the one place it mattered: an
/// empty outbox and a link that accepted nothing both published nothing, and only the first means
/// the store is safe to stop. The main loop idles on either; the stopping drain must tell them
/// apart, and a log line that called a stalled link "drained" would be a lie told at exactly the
/// wrong moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Drained {
    /// The outbox held nothing: every committed event has been acknowledged.
    Empty,
    /// This many records were acknowledged. More may be waiting.
    Published(usize),
    /// Records were read and the link accepted none of them. Nothing is lost; nothing moved.
    Stalled,
}

/// What one handshake came to — three outcomes, because the two failures want different waits.
///
/// A *refusal* is the cloud answering that it speaks no protocol version this build does, which a
/// retry in seconds will not change. A *failure* is the link not answering at all — most often a box
/// that booted before its router did — and that one is worth asking again soon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Handshake {
    /// The cloud accepted a protocol version; the outbox can drain.
    Accepted,
    /// The cloud answered and speaks no version this build does.
    Refused,
    /// The link could not be reached.
    Failed,
}

impl Handshake {
    /// How long to wait before asking again, or `None` once the link is up.
    const fn backoff(self) -> Option<Duration> {
        match self {
            Self::Accepted => None,
            Self::Refused => Some(REFUSED_BACKOFF),
            Self::Failed => Some(RETRY_BACKOFF),
        }
    }
}

/// The position to acknowledge through for an accepted prefix, and how many records that is.
///
/// `accepted` counts from the **start** of the batch, so the last durable record is at index
/// `accepted - 1`. `None` means nothing landed and nothing may be acknowledged — the whole batch is
/// re-sent. An `accepted` larger than the batch is clamped to the batch: a far side claiming more
/// than it was sent must never advance the high-water mark past what this loop actually published.
///
/// Takes the batch's positions rather than its records, so the arithmetic that would otherwise
/// silently drop a tail is a pure function checked in the fast gate.
fn acknowledge_through(
    positions: &[OutboxPosition],
    accepted: u32,
) -> Option<(OutboxPosition, usize)> {
    let accepted = usize::try_from(accepted)
        .unwrap_or(usize::MAX)
        .min(positions.len());
    let last = positions
        .get(..accepted)
        .and_then(<[OutboxPosition]>::last)?;
    Some((*last, accepted))
}

/// Publishes the store's committed events to the cloud, and acknowledges what lands.
///
/// Generic over the store `S` and the link `L` — static dispatch, no `dyn`
/// ([ADR-0013](../../../docs/adr/0013-async-strategy.md)) — so the loop is driven in tests by the
/// in-memory fakes and in the field by `store-sqlite` and `cloud-sync-http`.
#[derive(Debug)]
pub struct EventPublisher<S, L> {
    edge: Arc<Edge<S>>,
    link: L,
    release: ReleaseTag,
}

impl<S, L> EventPublisher<S, L>
where
    S: EdgeStore,
    L: MessageLink,
{
    /// Builds a publisher over the `edge`'s own log and `link`, advertising `release` at handshake.
    ///
    /// It takes the [`Edge`] rather than a bare store because the `Edge` owns the log
    /// ([`Edge::store`]); the publisher only ever reads the outbox and acknowledges it.
    pub const fn new(edge: Arc<Edge<S>>, link: L, release: ReleaseTag) -> Self {
        Self {
            edge,
            link,
            release,
        }
    }

    /// The batch size the link will take: its own declared maximum
    /// ([`MessageLink::max_batch_size`]), so a batch is never refused for being too large.
    fn batch_size(&self) -> NonZeroU32 {
        self.link.max_batch_size()
    }

    /// Negotiates the protocol version for this connection.
    ///
    /// Returns `false` when the cloud refuses — no version in common — which is a condition to log
    /// and back off from, never to retry tightly and never to stop trading over.
    async fn handshake(&self) -> Handshake {
        let hello = Hello::current(self.edge.store_id(), self.release.clone());
        match self.link.handshake(&hello).await {
            Ok(HelloOutcome::Accepted { protocol_version }) => {
                tracing::info!(protocol_version, "event publish: link handshake accepted");
                Handshake::Accepted
            }
            Ok(HelloOutcome::Refused {
                minimum_supported,
                maximum_supported,
            }) => {
                tracing::error!(
                    minimum_supported,
                    maximum_supported,
                    ours = pos_proto::PROTOCOL_VERSION,
                    "event publish: the cloud speaks no protocol version this build does; \
                     events stay in the outbox and the store keeps trading"
                );
                Handshake::Refused
            }
            Err(error) => {
                tracing::warn!(%error, "event publish: the link handshake failed");
                Handshake::Failed
            }
        }
    }

    /// Publishes one batch and acknowledges the accepted prefix.
    ///
    /// Returns how many records were acknowledged — `0` when there was nothing to send, or when the
    /// link accepted nothing; either way the loop idles rather than spinning.
    ///
    /// # Errors
    ///
    /// [`pos_ports::PortError`] if the outbox could not be read, the publish failed, or the
    /// acknowledgement did not land. Every one of those leaves the outbox intact: the same records
    /// are re-read next pass.
    async fn drain_once(&self) -> Result<Drained, pos_ports::PortError> {
        let store_id = self.edge.store_id();
        let batch: Vec<OutboxRecord> = self
            .edge
            .store()
            .outbox_batch(store_id, OutboxPosition::START, self.batch_size())
            .await?;
        if batch.is_empty() {
            return Ok(Drained::Empty);
        }

        let envelopes: Vec<_> = batch.iter().map(|record| record.envelope.clone()).collect();
        let outcome = self.link.publish(&envelopes).await?;

        let positions: Vec<OutboxPosition> = batch.iter().map(|record| record.position).collect();
        let Some((through, accepted)) = acknowledge_through(&positions, outcome.accepted) else {
            tracing::warn!(
                batch = batch.len(),
                "event publish: the link accepted nothing; the outbox holds and will retry"
            );
            return Ok(Drained::Stalled);
        };
        self.edge
            .store()
            .acknowledge_outbox(store_id, through)
            .await?;
        Ok(Drained::Published(accepted))
    }

    /// How many events are still waiting, for a log line that has to be true.
    ///
    /// `None` when the store could not be read — which is itself worth saying rather than
    /// reporting a zero nobody measured.
    async fn waiting(&self) -> Option<u64> {
        self.edge
            .store()
            .outbox_depth(self.edge.store_id())
            .await
            .ok()
    }

    /// One last drain before the process exits, bounded by [`DRAIN_BUDGET`].
    ///
    /// Returns when the outbox is empty, the budget is spent, or the link stops taking events —
    /// and says which in the log. It never sleeps between passes: this is the one moment where
    /// going straight round again is right, because every pass is racing a service manager.
    ///
    /// A failure here is not an error to propagate. The outbox is durable, so the events are in the
    /// store's own database either way; what a stop owes the operator is a truthful line about
    /// whether they also reached the cloud.
    async fn drain_before_stop(&self) {
        let deadline = tokio::time::Instant::now() + DRAIN_BUDGET;
        let mut published: usize = 0;

        let reason = loop {
            if tokio::time::Instant::now() >= deadline {
                break "the drain budget ran out";
            }
            match self.drain_once().await {
                Ok(Drained::Empty) => {
                    tracing::info!(
                        published,
                        "event publish: the outbox is empty; every committed event reached the cloud"
                    );
                    return;
                }
                Ok(Drained::Published(count)) => published = published.saturating_add(count),
                Ok(Drained::Stalled) => break "the link accepted nothing",
                Err(error) => {
                    tracing::warn!(%error, "event publish: the last drain could not complete");
                    break "the link or the store failed";
                }
            }
        };

        // Read the depth before the macro, not inside it: `tracing`'s formatter holds a
        // `core::fmt::Arguments<'_>`, which is not `Send`, so an await under the macro would make
        // the whole publish future unspawnable.
        let waiting = self.waiting().await;
        tracing::error!(
            published,
            waiting,
            reason,
            "event publish: stopping with events still in the outbox. They are durable in this \
             store's own database and the next boot will publish them — but if this placement is \
             being torn down rather than restarted, its database goes with it \
             (ADR-0110, production-readiness D8)"
        );
    }

    /// Resolves when a pass is due because something was written since the last one, which began at
    /// `started`.
    async fn something_to_send(&self, started: tokio::time::Instant) {
        self.edge.written().await;
        let gathered = tokio::time::Instant::now() + GATHER;
        tokio::time::sleep_until(gathered.max(started + SPACING)).await;
    }

    /// Runs until `shutdown` resolves: handshake, then drain the outbox as fast as it fills.
    ///
    /// A full batch means there is probably more waiting, so the loop goes straight round again; an
    /// empty one idles. Every failure is logged and backed off from — the store keeps selling either
    /// way, and the outbox is what makes that safe.
    ///
    /// **A stop does not return here immediately.** It runs one last bounded drain
    /// ([`Self::drain_before_stop`]) so a placement that is about to be torn down takes its
    /// committed events with it. A stop that arrives before the handshake ever succeeded skips the
    /// drain — there is no link to publish over — and says what is left behind instead.
    pub async fn run<F>(self, shutdown: F)
    where
        F: Future<Output = ()> + Send,
    {
        let batch_size = usize::try_from(self.batch_size().get()).unwrap_or(usize::MAX);
        tokio::pin!(shutdown);

        // The handshake is per connection, not per batch. A refusal is re-attempted only after the
        // long backoff, so a version mismatch does not become a hot loop; a link that is simply not
        // up yet — a box that booted before its internet did — is asked again at the ordinary
        // retry interval, so the outbox starts draining soon after the line comes back rather than
        // up to five minutes later.
        loop {
            let Some(backoff) = self.handshake().await.backoff() else {
                break;
            };
            self.edge.sync().mark_offline();
            tokio::select! {
                () = &mut shutdown => {
                    // No link was ever negotiated, so there is nothing to drain over. Say what is
                    // still held rather than exiting quietly on a store that never reached the
                    // cloud at all.
                    let waiting = self.waiting().await.unwrap_or(0);
                    if waiting > 0 {
                        tracing::error!(
                            waiting,
                            "event publish: stopping before the link ever came up. The events are \
                             durable in this store's own database, but nothing has reached the \
                             cloud at all (ADR-0110, production-readiness D8)"
                        );
                    }
                    return;
                }
                () = tokio::time::sleep(backoff) => {}
            }
        }

        loop {
            let started = tokio::time::Instant::now();
            let pass = self.drain_once().await;
            // A commit starts the next pass only while the link takes events: after a failure or a
            // stall the loop keeps its own pause, however much is sold meanwhile.
            let taking = matches!(pass, Ok(Drained::Empty | Drained::Published(_)));
            // What the status bar says about the cloud (ADR-0137). A stalled pass reached the far
            // side and moved nothing, which is "offline" to the one person reading the bar: their
            // sales are not reaching the cloud.
            match &pass {
                Ok(Drained::Empty | Drained::Published(_)) => {
                    self.edge.sync().mark_online(SystemClock.now());
                }
                Ok(Drained::Stalled) | Err(_) => self.edge.sync().mark_offline(),
            }
            let wait = match pass {
                // An empty outbox and a link taking nothing both mean this pass moved no records,
                // so both idle. Only the stopping drain needs to tell them apart.
                Ok(Drained::Empty | Drained::Stalled) => IDLE_INTERVAL,
                Ok(Drained::Published(published)) => {
                    tracing::debug!(published, "event publish: batch acknowledged");
                    // A full batch almost certainly means more is waiting; go straight round.
                    if published >= batch_size {
                        continue;
                    }
                    IDLE_INTERVAL
                }
                Err(error) => {
                    tracing::warn!(
                        %error,
                        "event publish: the batch did not land; the outbox holds and the store keeps trading"
                    );
                    RETRY_BACKOFF
                }
            };
            tokio::select! {
                () = &mut shutdown => {
                    self.drain_before_stop().await;
                    return;
                }
                () = self.something_to_send(started), if taking => {}
                () = tokio::time::sleep(wait) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Handshake, OutboxPosition, REFUSED_BACKOFF, RETRY_BACKOFF, acknowledge_through};

    #[test]
    fn a_link_that_is_not_up_yet_is_asked_again_sooner_than_a_refusal() {
        // A box that boots before its router must start shipping soon after the line comes back;
        // only a cloud that has answered "no common version" earns the long wait.
        assert_eq!(Handshake::Accepted.backoff(), None);
        assert_eq!(Handshake::Failed.backoff(), Some(RETRY_BACKOFF));
        assert_eq!(Handshake::Refused.backoff(), Some(REFUSED_BACKOFF));
        assert!(RETRY_BACKOFF < REFUSED_BACKOFF);
    }

    #[test]
    fn a_whole_batch_acknowledges_through_its_last_record() {
        let batch = [
            OutboxPosition::new(10),
            OutboxPosition::new(11),
            OutboxPosition::new(12),
        ];
        let (through, count) = acknowledge_through(&batch, 3).expect("a full accept acknowledges");
        assert_eq!(through, OutboxPosition::new(12));
        assert_eq!(count, 3);
    }

    #[test]
    fn a_partial_accept_acknowledges_only_the_prefix() {
        // The bug this guards: acknowledging the whole batch on a partial accept silently drops the
        // tail. Two of three accepted must advance the mark to the *second* record, leaving the
        // third to be re-sent (ADR-0087).
        let batch = [
            OutboxPosition::new(10),
            OutboxPosition::new(11),
            OutboxPosition::new(12),
        ];
        let (through, count) =
            acknowledge_through(&batch, 2).expect("a partial accept acknowledges");
        assert_eq!(through, OutboxPosition::new(11));
        assert_eq!(count, 2);
    }

    #[test]
    fn accepting_nothing_acknowledges_nothing() {
        let batch = [OutboxPosition::new(10), OutboxPosition::new(11)];
        assert!(acknowledge_through(&batch, 0).is_none());
    }

    #[test]
    fn an_over_reported_accept_cannot_advance_past_what_was_sent() {
        // A far side claiming more than it was given must not move the high-water mark beyond the
        // batch — that would acknowledge events the loop has not published yet.
        let batch = [OutboxPosition::new(10), OutboxPosition::new(11)];
        let (through, count) = acknowledge_through(&batch, 99).expect("clamped to the batch");
        assert_eq!(through, OutboxPosition::new(11));
        assert_eq!(count, 2);
    }

    #[test]
    fn an_empty_batch_acknowledges_nothing() {
        assert!(acknowledge_through(&[], 5).is_none());
    }
}
