// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! How the loop makes a check: archived stores, stores that cannot be read, going on, and giving way.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use pos_proto::ids::{StoreId, TenantId};
use pos_proto::ulid::Ulid;

use super::{GiveWay, STORES_AT_ONCE, TRIES, make};
use crate::change_checks::{
    Boxed, ChainAuthoring, ChainReader, ChangeCheck, ChangeCheckError, ChangeChecks, ChangedStore,
    CheckCounts, CheckScope, CheckStatus, Found, FoundChange, NewChangeCheck, STORE_ARCHIVED,
    STORE_NOT_READ, StoreToCheck,
};

fn store(seed: u128) -> StoreId {
    StoreId::new(Ulid::from_parts(1, seed))
}

fn tenant() -> TenantId {
    TenantId::new(Ulid::from_parts(1, 1))
}

type Recorded = Result<Vec<FoundChange>, String>;

/// One check over some stores, in memory.
struct OneCheck {
    check: Mutex<ChangeCheck>,
    active: BTreeMap<StoreId, bool>,
    recorded: Mutex<BTreeMap<StoreId, Recorded>>,
}

impl OneCheck {
    fn over(stores: impl IntoIterator<Item = (StoreId, bool)>) -> Self {
        Self {
            check: Mutex::new(ChangeCheck {
                id: "check".to_owned(),
                tenant_id: tenant(),
                status: CheckStatus::Checking,
                scope: CheckScope::Chain,
                nodes: vec!["tax".to_owned()],
                created_by: "admin".to_owned(),
                created_at_ms: 0,
                updated_at_ms: 0,
            }),
            active: stores.into_iter().collect(),
            recorded: Mutex::default(),
        }
    }

    fn status(&self) -> CheckStatus {
        self.check.lock().expect("lock").status
    }

    fn recorded(&self) -> BTreeMap<StoreId, Recorded> {
        self.recorded.lock().expect("lock").clone()
    }
}

impl ChangeChecks for OneCheck {
    async fn start(&self, _check: &NewChangeCheck) -> Result<bool, ChangeCheckError> {
        Ok(false)
    }

    async fn newest(&self, _tenant_id: TenantId) -> Result<Option<ChangeCheck>, ChangeCheckError> {
        Ok(None)
    }

    async fn at_work(&self) -> Result<Vec<ChangeCheck>, ChangeCheckError> {
        let check = self.check.lock().expect("lock").clone();
        Ok(Some(check)
            .filter(|check| check.status == CheckStatus::Checking)
            .into_iter()
            .collect())
    }

    async fn unchecked(
        &self,
        _check: &ChangeCheck,
        limit: usize,
    ) -> Result<Vec<StoreToCheck>, ChangeCheckError> {
        let recorded = self.recorded.lock().expect("lock");
        Ok(self
            .active
            .iter()
            .filter(|(store, _)| !recorded.contains_key(store))
            .take(limit)
            .map(|(store_id, active)| StoreToCheck {
                store_id: *store_id,
                active: *active,
            })
            .collect())
    }

    async fn record(
        &self,
        _check: &ChangeCheck,
        store_id: StoreId,
        result: Result<&[FoundChange], &str>,
    ) -> Result<(), ChangeCheckError> {
        self.recorded
            .lock()
            .expect("lock")
            .insert(store_id, result.map(<[_]>::to_vec).map_err(str::to_owned));
        Ok(())
    }

    async fn finish(&self, _check: &ChangeCheck) -> Result<bool, ChangeCheckError> {
        self.check.lock().expect("lock").status = CheckStatus::Ready;
        Ok(true)
    }

    async fn counts(
        &self,
        _tenant_id: TenantId,
        _id: &str,
        _withheld: &[&str],
    ) -> Result<CheckCounts, ChangeCheckError> {
        Ok(CheckCounts::default())
    }

    async fn stores(
        &self,
        _tenant_id: TenantId,
        _id: &str,
        _node: Option<&str>,
        _after: Option<StoreId>,
        _limit: usize,
    ) -> Result<Vec<ChangedStore>, ChangeCheckError> {
        Ok(Vec::new())
    }
}

/// A chain where every store's tax differs, except `unreadable`, which never answers.
#[derive(Default)]
struct Differs {
    unreadable: Option<StoreId>,
    chain_away: bool,
    reads: AtomicUsize,
    asked: Mutex<Vec<StoreId>>,
}

impl ChainReader for Differs {
    fn read<'a>(
        &'a self,
        _tenant_id: TenantId,
        _nodes: &'a [String],
    ) -> Boxed<'a, Result<Box<dyn ChainAuthoring + 'a>, String>> {
        Box::pin(async move {
            self.reads.fetch_add(1, Ordering::Relaxed);
            if self.chain_away {
                return Err("the database is away".to_owned());
            }
            Ok(Box::new(AStoreAtATime(self)) as Box<dyn ChainAuthoring + 'a>)
        })
    }
}

struct AStoreAtATime<'a>(&'a Differs);

impl ChainAuthoring for AStoreAtATime<'_> {
    fn compare(&self, store_id: StoreId) -> Boxed<'_, Result<Vec<FoundChange>, String>> {
        Box::pin(async move {
            self.0.asked.lock().expect("lock").push(store_id);
            if self.0.unreadable == Some(store_id) {
                return Err("no answer".to_owned());
            }
            Ok(found())
        })
    }
}

fn found() -> Vec<FoundChange> {
    vec![FoundChange {
        node: "tax".to_owned(),
        found: Found::Change {
            digest: "d".to_owned(),
            fields: 1,
        },
    }]
}

/// Counts how often a check gave way, and how many stores it had compared by each time.
#[derive(Default)]
struct Turns<'a> {
    compared: Vec<usize>,
    of: Option<&'a Differs>,
}

impl GiveWay for Turns<'_> {
    async fn give_way(&mut self) {
        let asked = self.of.map_or(0, |of| of.asked.lock().expect("lock").len());
        self.compared.push(asked);
    }
}

#[tokio::test]
async fn a_check_compares_every_store_once_over_one_read_of_the_chain_and_is_ready() {
    let checks = OneCheck::over((0..9).map(|seed| (store(seed), true)));
    let chain = Differs::default();
    make(&checks, &chain, &mut Turns::default())
        .await
        .expect("the check goes to its end");
    assert_eq!(checks.status(), CheckStatus::Ready);
    assert_eq!(checks.recorded().len(), 9);
    assert!(
        checks
            .recorded()
            .values()
            .all(|result| *result == Ok(found()))
    );
    assert_eq!(chain.reads.load(Ordering::Relaxed), 1);
    assert_eq!(chain.asked.lock().expect("lock").len(), 9);
}

#[tokio::test]
async fn it_gives_way_before_every_few_stores() {
    let checks = OneCheck::over((0..9).map(|seed| (store(seed), true)));
    let chain = Differs::default();
    let mut turns = Turns {
        of: Some(&chain),
        ..Turns::default()
    };
    make(&checks, &chain, &mut turns).await.expect("made");
    assert_eq!(turns.compared, [0, STORES_AT_ONCE, 2 * STORES_AT_ONCE, 9]);
}

#[tokio::test]
async fn a_store_archived_since_it_was_listed_is_refused_with_that_reason_and_not_compared() {
    let checks = OneCheck::over([(store(1), true), (store(2), false)]);
    let chain = Differs::default();
    make(&checks, &chain, &mut Turns::default())
        .await
        .expect("made");
    assert_eq!(
        checks.recorded().get(&store(2)),
        Some(&Err(STORE_ARCHIVED.to_owned()))
    );
    assert_eq!(*chain.asked.lock().expect("lock"), [store(1)]);
}

#[tokio::test(start_paused = true)]
async fn a_store_that_cannot_be_read_is_tried_three_times_and_the_others_go_on() {
    let checks = OneCheck::over([(store(1), true), (store(2), true)]);
    let chain = Differs {
        unreadable: Some(store(1)),
        ..Differs::default()
    };
    make(&checks, &chain, &mut Turns::default())
        .await
        .expect("made");
    assert_eq!(
        checks.recorded().get(&store(1)),
        Some(&Err(STORE_NOT_READ.to_owned()))
    );
    assert_eq!(checks.recorded().get(&store(2)), Some(&Ok(found())));
    let asked = chain.asked.lock().expect("lock");
    assert_eq!(asked.iter().filter(|s| **s == store(1)).count(), TRIES);
}

#[tokio::test]
async fn a_check_begun_before_a_restart_goes_on_with_the_stores_it_has_not_reached() {
    let checks = OneCheck::over((0..6).map(|seed| (store(seed), true)));
    for seed in 0..5 {
        checks
            .recorded
            .lock()
            .expect("lock")
            .insert(store(seed), Ok(Vec::new()));
    }
    let chain = Differs::default();
    make(&checks, &chain, &mut Turns::default())
        .await
        .expect("made");
    assert_eq!(*chain.asked.lock().expect("lock"), [store(5)]);
    assert_eq!(checks.status(), CheckStatus::Ready);
}

#[tokio::test]
async fn a_chain_that_cannot_be_read_leaves_its_check_at_work() {
    let checks = OneCheck::over([(store(1), true)]);
    let chain = Differs {
        chain_away: true,
        ..Differs::default()
    };
    make(&checks, &chain, &mut Turns::default())
        .await
        .expect_err("it could not go on");
    assert_eq!(checks.status(), CheckStatus::Checking);
    assert!(checks.recorded().is_empty());
}
