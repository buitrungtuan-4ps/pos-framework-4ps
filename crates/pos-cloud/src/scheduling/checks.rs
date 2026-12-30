// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Making the checks of pending changes people started
//! ([ADR-0382](../../../../docs/adr/0382-pending-changes-for-a-whole-scope-are-checked-and-applied-by-one-job-in-the-cloud.md)
//! decisions 1 and 3). Nothing here writes a store's configuration.

use core::future::Future;
use core::time::Duration;

use pos_proto::ids::StoreId;

use crate::change_checks::{
    ChainAuthoring, ChainReader, ChangeCheck, ChangeCheckError, ChangeChecks, FoundChange,
    STORE_ARCHIVED, STORE_NOT_READ, StoreToCheck,
};

/// How many stores are compared at a time, the console's own figure (ADR-0262).
const STORES_AT_ONCE: usize = 4;
/// How often a store that could not be read is tried, and the wait between.
const TRIES: usize = 3;
const BETWEEN_TRIES: Duration = Duration::from_millis(200);

/// What a check gives way to between stores: a release that is due.
pub(super) trait GiveWay {
    /// Returns once nothing that goes first is waiting.
    fn give_way(&mut self) -> impl Future<Output = ()> + Send;
}

/// Makes every check that is at work, the oldest first, to its end. One that cannot go on does not
/// hold up another chain's; the last such trouble is the answer.
pub(super) async fn make<K, H, G>(checks: &K, chains: &H, passes: &mut G) -> Result<(), String>
where
    K: ChangeChecks + Sync,
    H: ChainReader,
    G: GiveWay + Send,
{
    let mut result = Ok(());
    for check in checks.at_work().await.map_err(words)? {
        if let Err(error) = make_one(checks, chains, passes, &check).await {
            result = Err(format!("{}: {error}", check.id));
        }
    }
    result
}

/// Compares the stores `check` has not reached, a few at a time, and marks it ready.
async fn make_one<K, H, G>(
    checks: &K,
    chains: &H,
    passes: &mut G,
    check: &ChangeCheck,
) -> Result<(), String>
where
    K: ChangeChecks + Sync,
    H: ChainReader,
    G: GiveWay + Send,
{
    let authoring = chains.read(check.tenant_id, &check.nodes).await?;
    loop {
        passes.give_way().await;
        let stores = checks
            .unchecked(check, STORES_AT_ONCE)
            .await
            .map_err(words)?;
        if stores.is_empty() {
            break;
        }
        let one = |at: usize| one_store(checks, authoring.as_ref(), check, stores.get(at).copied());
        let results: [Result<(), ChangeCheckError>; STORES_AT_ONCE] =
            tokio::join!(one(0), one(1), one(2), one(3)).into();
        for result in results {
            result.map_err(words)?;
        }
    }
    if checks.finish(check).await.map_err(words)? {
        tracing::info!(check = %check.id, "a check of the pending changes is ready");
    }
    Ok(())
}

/// Compares one store and records what was found.
async fn one_store<K: ChangeChecks + Sync>(
    checks: &K,
    authoring: &dyn ChainAuthoring,
    check: &ChangeCheck,
    store: Option<StoreToCheck>,
) -> Result<(), ChangeCheckError> {
    let Some(StoreToCheck { store_id, active }) = store else {
        return Ok(());
    };
    if !active {
        return checks.record(check, store_id, Err(STORE_ARCHIVED)).await;
    }
    match compared(authoring, store_id).await {
        Some(found) => checks.record(check, store_id, Ok(&found)).await,
        None => checks.record(check, store_id, Err(STORE_NOT_READ)).await,
    }
}

/// What differs at one store, or `None` when it could not be read however often it was tried.
async fn compared(authoring: &dyn ChainAuthoring, store_id: StoreId) -> Option<Vec<FoundChange>> {
    for attempt in 1..=TRIES {
        match authoring.compare(store_id).await {
            Ok(found) => return Some(found),
            Err(error) => {
                tracing::warn!(%error, %store_id, attempt, "a store could not be compared");
            }
        }
        if attempt < TRIES {
            tokio::time::sleep(BETWEEN_TRIES).await;
        }
    }
    None
}

fn words(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests;
