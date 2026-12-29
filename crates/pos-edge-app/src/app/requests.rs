// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A request sent twice is carried out once
//! ([ADR-0354](../../../../docs/adr/0354-a-money-or-create-request-carries-a-key-and-is-carried-out-once.md)).
//!
//! The device sends a key with the request. [`Edge::receive`] says whether the key is new; the work of a
//! new one runs inside [`NewRequest::carry_out`], where the first transaction a command opens takes the
//! key's row with it ([`Edge::begin_commit`]). So no command knows about keys, and a request that wrote
//! nothing leaves its key free.

use std::collections::BTreeSet;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use hmac::{Hmac, KeyInit as _, Mac as _};
use pos_core::decision::Actor;
use pos_ports::request_ledger::{
    RequestAnswer, RequestFingerprint, RequestKey, RequestRecord, UsedKey,
};
use pos_proto::ClockSource as _;
use pos_proto::time::Timestamp;
use sha2::Sha256;

use super::{AppError, Edge};
use crate::store::EdgeStore;

/// How many bytes the secret of the fingerprints has: one block of the hash.
pub const REQUEST_SECRET_BYTES: usize = 64;

/// How long a used key and its answer are kept: a day.
const KEPT_FOR_MS: i64 = 24 * 60 * 60 * 1_000;
/// How many keys one step of the sweep forgets.
const SWEEP_BATCH: u32 = 500;

tokio::task_local! {
    /// The keyed request this task carries out.
    static IN_HAND: InHand;
}

struct InHand {
    key: RequestKey,
    request: RequestRecord,
    /// Set once a transaction has taken the row.
    taken: AtomicBool,
}

/// The key and record of the request in hand, the first time a transaction of it asks.
pub(in crate::app) fn take_for_commit() -> Option<(RequestKey, RequestRecord)> {
    IN_HAND
        .try_with(|hand| {
            (!hand.taken.swap(true, Ordering::Relaxed))
                .then(|| (hand.key.clone(), hand.request.clone()))
        })
        .ok()
        .flatten()
}

/// What the edge holds to tell requests apart.
pub(in crate::app) struct Requests {
    secret: RwLock<[u8; REQUEST_SECRET_BYTES]>,
    /// The keys being carried out now.
    running: Arc<Mutex<BTreeSet<RequestKey>>>,
}

impl core::fmt::Debug for Requests {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Requests(..)")
    }
}

impl Requests {
    /// Under a secret made now, which [`Edge::keep_request_secret`] replaces with the machine's own.
    pub(in crate::app) fn new() -> Result<Self, getrandom::Error> {
        let mut secret = [0; REQUEST_SECRET_BYTES];
        getrandom::fill(&mut secret)?;
        Ok(Self {
            secret: RwLock::new(secret),
            running: Arc::default(),
        })
    }

    /// A keyed hash, because a body can hold an approver's PIN (ADR-0354 decision 4).
    fn fingerprint(&self, asked: &AskedFor<'_>) -> RequestFingerprint {
        let secret = *self.secret.read().unwrap_or_else(PoisonError::into_inner);
        let mut mac = Hmac::<Sha256>::new(&secret.into());
        // Neither a method nor a request target can hold a line end, so no two requests run together.
        for part in [asked.method, asked.target] {
            mac.update(part.as_bytes());
            mac.update(b"\n");
        }
        mac.update(asked.body);
        RequestFingerprint::from_bytes(mac.finalize().into_bytes().into())
    }
}

/// What a request asks for, as it arrived.
#[derive(Clone, Copy)]
pub struct AskedFor<'a> {
    /// The HTTP method.
    pub method: &'a str,
    /// The path and query.
    pub target: &'a str,
    /// The body.
    pub body: &'a [u8],
}

/// Leaves the body out: it can hold a PIN.
impl core::fmt::Debug for AskedFor<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("AskedFor")
            .field("method", &self.method)
            .field("target", &self.target)
            .finish_non_exhaustive()
    }
}

/// What the store makes of a request's key (ADR-0354 decision 6).
#[derive(Debug)]
pub enum Received {
    /// The key is free: carry the request out.
    New(NewRequest),
    /// The same request was carried out, and this is what it was answered.
    Answered(RequestAnswer),
    /// The same request was carried out, and the store stopped before it kept the answer.
    AnswerNotKept,
    /// The first request with this key is still being carried out.
    InProgress,
    /// The key was used for another request, by another device or by another person.
    KeyReused,
}

/// A request with a free key. While it lives, another with the same key is [`Received::InProgress`].
pub struct NewRequest {
    key: RequestKey,
    request: RequestRecord,
    running: Arc<Mutex<BTreeSet<RequestKey>>>,
}

impl core::fmt::Debug for NewRequest {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("NewRequest").finish_non_exhaustive()
    }
}

impl NewRequest {
    /// Runs the request's work; the first transaction it commits uses the key.
    pub async fn carry_out<F: Future>(&self, work: F) -> F::Output {
        let hand = InHand {
            key: self.key.clone(),
            request: self.request.clone(),
            taken: AtomicBool::new(false),
        };
        IN_HAND.scope(hand, work).await
    }
}

impl Drop for NewRequest {
    fn drop(&mut self) {
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        running.remove(&self.key);
    }
}

impl<S: EdgeStore> Edge<S> {
    /// Hashes requests under `secret` from now on: the machine's own, so a request sent again after a
    /// restart is still known.
    pub fn keep_request_secret(&self, secret: [u8; REQUEST_SECRET_BYTES]) {
        *self
            .requests
            .secret
            .write()
            .unwrap_or_else(PoisonError::into_inner) = secret;
    }

    /// Whether `actor`'s request with `key` is to be carried out. Takes no turn and writes nothing.
    ///
    /// # Errors
    ///
    /// [`AppError::Port`] if the store cannot say.
    pub async fn receive(
        &self,
        key: RequestKey,
        actor: Actor,
        asked: &AskedFor<'_>,
    ) -> Result<Received, AppError> {
        let running = Arc::clone(&self.requests.running);
        // Before the ledger is read, so of two sent at once one is carried out and the other told so.
        if !running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.clone())
        {
            return Ok(Received::InProgress);
        }
        let new = NewRequest {
            key,
            request: RequestRecord {
                fingerprint: self.requests.fingerprint(asked),
                device_id: actor.device_id,
                employee_id: Some(actor.employee_id),
                received_at: self.clock.now(),
            },
            running,
        };
        let used = self
            .store
            .used_key(self.identity.store_id, &new.key)
            .await?;
        Ok(match used {
            None => Received::New(new),
            Some(used) if !same(&used, &new.request) => Received::KeyReused,
            Some(UsedKey {
                answer: Some(answer),
                ..
            }) => Received::Answered(answer),
            Some(_) => Received::AnswerNotKept,
        })
    }

    /// Forgets the keys used more than a day ago, a batch at a time so a sale waits for one batch at most
    /// (ADR-0354 decision 8). How many went.
    ///
    /// # Errors
    ///
    /// [`AppError::Port`] if the store cannot be reached. What went before stays gone.
    pub async fn forget_old_requests(&self, now: Timestamp) -> Result<u64, AppError> {
        let before = now
            .as_milliseconds_since_epoch()
            .saturating_sub(KEPT_FOR_MS);
        let Ok(before) = Timestamp::from_milliseconds_since_epoch(before) else {
            return Ok(0);
        };
        let mut total: u64 = 0;
        loop {
            let gone = self
                .store
                .forget_keys(self.identity.store_id, before, SWEEP_BATCH)
                .await?;
            total = total.saturating_add(gone);
            if gone < u64::from(SWEEP_BATCH) {
                return Ok(total);
            }
        }
    }

    /// Whether `new`'s work used its key, so its answer is to be kept.
    ///
    /// # Errors
    ///
    /// [`AppError::Port`] if the store cannot say.
    pub async fn was_carried_out(&self, new: &NewRequest) -> Result<bool, AppError> {
        let used = self.store.used_key(self.identity.store_id, &new.key);
        Ok(used.await?.is_some())
    }

    /// Keeps what `new` was answered.
    ///
    /// # Errors
    ///
    /// [`AppError::Port`] if the store cannot be reached.
    pub async fn keep_answer(
        &self,
        new: &NewRequest,
        answer: &RequestAnswer,
    ) -> Result<(), AppError> {
        self.store
            .keep_answer(self.identity.store_id, &new.key, answer)
            .await?;
        Ok(())
    }
}

/// Whether the key was used for this very request: the same thing asked for, by the same person on the
/// same device.
fn same(used: &UsedKey, request: &RequestRecord) -> bool {
    used.request.fingerprint == request.fingerprint
        && used.request.device_id == request.device_id
        && used.request.employee_id == request.employee_id
}

#[cfg(test)]
mod tests {
    use pos_ports::request_ledger::RequestKey;
    use pos_proto::ClockSource as _;
    use pos_proto::ids::TableId;
    use pos_proto::time::Timestamp;
    use pos_proto::ulid::Ulid;

    use super::{AskedFor, Received};
    use crate::app::tests::{actor, edge};
    use crate::clock::SystemClock;

    const ASKED: AskedFor<'static> = AskedFor {
        method: "POST",
        target: "/api/tables/1/seat",
        body: b"{}",
    };

    /// The key an act used says so even where no answer was kept, as when the store stopped in between.
    #[test]
    fn a_request_done_with_its_answer_lost_is_not_done_again() {
        pos_fakes::executor::run_ready(async {
            let edge = edge();
            let key = || RequestKey::parse("one-act-0123456789").expect("a key");
            let Ok(Received::New(new)) = edge.receive(key(), actor(), &ASKED).await else {
                panic!("a free key");
            };
            assert!(
                matches!(
                    edge.receive(key(), actor(), &ASKED).await,
                    Ok(Received::InProgress)
                ),
                "the first is not done"
            );
            let table = TableId::new(Ulid::from_u128(1));
            new.carry_out(edge.seat_table(actor(), table, None))
                .await
                .expect("seats");
            assert!(edge.was_carried_out(&new).await.expect("reads"));
            drop(new);
            assert!(matches!(
                edge.receive(key(), actor(), &ASKED).await,
                Ok(Received::AnswerNotKept)
            ));
        });
    }

    #[test]
    fn a_key_is_forgotten_after_a_day_and_not_before() {
        pos_fakes::executor::run_ready(async {
            let edge = edge();
            for n in 0..3 {
                let key = RequestKey::parse(&format!("one-act-00000000{n}")).expect("a key");
                let Ok(Received::New(new)) = edge.receive(key, actor(), &ASKED).await else {
                    panic!("a free key");
                };
                let table = TableId::new(Ulid::from_u128(n + 1));
                new.carry_out(edge.seat_table(actor(), table, None))
                    .await
                    .expect("seats");
            }
            let after = |hours: i64| {
                let now = SystemClock.now().as_milliseconds_since_epoch();
                Timestamp::from_milliseconds_since_epoch(now + hours * 3_600_000).expect("a time")
            };
            let mut forgotten = Vec::new();
            for hours in [23, 25, 25] {
                forgotten.push(
                    edge.forget_old_requests(after(hours))
                        .await
                        .expect("sweeps"),
                );
            }
            assert_eq!(forgotten, [0, 3, 0]);
        });
    }
}
