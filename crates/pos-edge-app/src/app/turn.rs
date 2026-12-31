// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! One command at a time
//! ([ADR-0346](../../../../docs/adr/0346-a-store-runs-one-command-at-a-time-and-finishes-what-it-starts.md)):
//! a command that writes takes its turn before its first read and gives it back after its fold, so no
//! two decide on the same state.
//!
//! Every public command that writes starts with `let _turn = self.turn().await?;`. A command that calls
//! another keeps the turn it has. A command that asks a card terminal or a scale takes its turn only
//! once it has the answer.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use pos_ports::Transactional;

use crate::app::{AppError, Edge};
use crate::store::EdgeStore;

/// How long a command waits for its turn before it is refused, not having started. Far past any queue
/// of SQLite commits, and well inside a request's own time limit, so the device hears the refusal.
const TURN_WAIT: Duration = Duration::from_secs(20);

/// Who has the turn: the runtime task, or `None` for a caller that is no task, of which a process has
/// one (its `block_on`).
type Holder = Option<tokio::task::Id>;

/// The store's turn.
#[derive(Debug, Default)]
pub(in crate::app) struct Turns {
    lock: tokio::sync::Mutex<()>,
    /// Set while the lock is held, so the same task's next command knows it already has the turn.
    holder: Mutex<Option<Holder>>,
    /// Set once the command that has the turn opened a transaction.
    wrote: AtomicBool,
    /// Told when a turn that wrote ends.
    written: tokio::sync::Notify,
}

impl Turns {
    fn held_here(&self) -> bool {
        *self.holder.lock().unwrap_or_else(PoisonError::into_inner) == Some(tokio::task::try_id())
    }

    fn set_holder(&self, holder: Option<Holder>) {
        *self.holder.lock().unwrap_or_else(PoisonError::into_inner) = holder;
    }
}

/// A command's turn. Dropping the outermost one gives it back.
#[derive(Debug)]
pub(in crate::app) struct Turn<'a> {
    /// `None` for a command another one called.
    outermost: Option<(&'a Turns, tokio::sync::MutexGuard<'a, ()>)>,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        // Before the lock goes, which it does right after this.
        if let Some((turns, _)) = &self.outermost {
            turns.set_holder(None);
            if turns.wrote.swap(false, Ordering::Relaxed) {
                turns.written.notify_one();
            }
        }
    }
}

impl<S: EdgeStore> Edge<S> {
    /// Waits for this command's turn, or answers at once when the command that called it has it.
    ///
    /// # Errors
    ///
    /// [`AppError::StoreBusy`] if the turn does not come in [`TURN_WAIT`]: nothing was read or written,
    /// so the command may be sent again.
    pub(in crate::app) async fn turn(&self) -> Result<Turn<'_>, AppError> {
        if self.turns.held_here() {
            return Ok(Turn { outermost: None });
        }
        // Tried first, so a turn nobody holds is taken without a timer and without suspending.
        let guard = match self.turns.lock.try_lock() {
            Ok(guard) => guard,
            Err(_held) => tokio::time::timeout(TURN_WAIT, self.turns.lock.lock())
                .await
                .map_err(|_elapsed| {
                    tracing::error!("a command waited too long for its turn and was refused");
                    AppError::StoreBusy
                })?,
        };
        Ok(self.took(guard))
    }

    /// [`Self::turn`] for recording what a card terminal already did: it waits however long it takes,
    /// because refusing would leave money moved and nothing written.
    pub(in crate::app) async fn turn_to_record(&self) -> Turn<'_> {
        if self.turns.held_here() {
            return Turn { outermost: None };
        }
        let guard = match self.turns.lock.try_lock() {
            Ok(guard) => guard,
            Err(_held) => self.turns.lock.lock().await,
        };
        self.took(guard)
    }

    fn took<'a>(&'a self, guard: tokio::sync::MutexGuard<'a, ()>) -> Turn<'a> {
        self.turns.set_holder(Some(tokio::task::try_id()));
        Turn {
            outermost: Some((&self.turns, guard)),
        }
    }

    /// Resolves once a command that wrote has finished, at once when one did since the last call. For
    /// the one loop that sends the outbox: it is told after the commit, so nothing waits for it. A
    /// command that wrote nothing after all may resolve it too.
    pub async fn written(&self) {
        self.turns.written.notified().await;
    }

    /// Opens the transaction a command commits in: the one way the application writes to the store.
    /// Without the turn it stops a debug build, so the command's first test finds it, and is logged by a
    /// shipped one, which writes all the same. The first one of a request that carries a key uses the key
    /// (ADR-0354 decision 3).
    ///
    /// # Errors
    ///
    /// [`AppError::Port`] if the store cannot begin one.
    pub(in crate::app) async fn begin_commit(&self) -> Result<<S as Transactional>::Tx, AppError> {
        if !self.turns.held_here() {
            debug_assert!(
                false,
                "a command writes without its turn: ADR-0346 decision 3"
            );
            tracing::error!("a command wrote without its turn");
        }
        let mut tx = self.store.begin().await?;
        self.turns.wrote.store(true, Ordering::Relaxed);
        if let Some((key, request)) = super::requests::take_for_commit() {
            self.store
                .use_key(&mut tx, self.identity.store_id, &key, &request)
                .await?;
        }
        Ok(tx)
    }
}
