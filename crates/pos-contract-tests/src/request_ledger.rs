// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The `RequestLedger` suite: a request key is used in the act's own transaction, once, and its first
//! answer stands ([ADR-0354](../../../docs/adr/0354-a-money-or-create-request-carries-a-key-and-is-carried-out-once.md)).

use core::num::NonZeroU32;

use pos_ports::request_ledger::{
    RequestAnswer, RequestFingerprint, RequestKey, RequestLedger, RequestRecord,
};
use pos_ports::{EventQuery, EventStore as _, PortError, PortName, Transactional, TxContext};
use pos_proto::ErrorStatus;
use pos_proto::ids::{DeviceId, EmployeeId, StoreId};
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;

use crate::harness::RequestLedgerHarness;
use crate::{CaseFailure, Obligation, fixtures};

/// Emits every `RequestLedger` case as a `#[test]`.
#[macro_export]
macro_rules! request_ledger_suite {
    ($harness:expr, $block_on:path) => {
        $crate::contract_cases! {
            harness = $harness,
            block_on = $block_on,
            port = $crate::__PORT_REQUEST_LEDGER,
            module = request_ledger,
            cases = [
                a_committed_key_reads_back_whole,
                an_uncommitted_key_is_free,
                a_used_key_is_refused_with_its_events,
                the_first_answer_stands,
                a_sweep_forgets_the_oldest_first,
            ]
        }
    };
}

fn atomicity() -> Obligation {
    Obligation::new(
        PortName::RequestLedger,
        "a key is used with the act it was sent for, or not at all",
    )
}

fn once() -> Obligation {
    Obligation::new(
        PortName::RequestLedger,
        "a used key is refused, and its first answer stands",
    )
}

fn forgetting() -> Obligation {
    Obligation::new(
        PortName::RequestLedger,
        "a sweep forgets the oldest keys, and only old ones",
    )
}

fn key(n: u8) -> Result<RequestKey, PortError> {
    RequestKey::parse(&format!("contract-key-{n:04}"))
        .ok_or_else(|| PortError::internal(PortName::RequestLedger, "the suite's key is not one"))
}

fn request(seed: u8, employee: Option<u128>) -> Result<RequestRecord, PortError> {
    let received_at = Timestamp::from_milliseconds_since_epoch(1_767_225_600_000 + i64::from(seed))
        .map_err(|error| {
            PortError::internal(PortName::RequestLedger, "the suite's time is not one")
                .with_source(error)
        })?;
    Ok(RequestRecord {
        fingerprint: RequestFingerprint::from_bytes([seed; 32]),
        device_id: DeviceId::new(Ulid::from_u128(0xD0 + u128::from(seed))),
        employee_id: employee.map(|n| EmployeeId::new(Ulid::from_u128(n))),
        received_at,
    })
}

fn answer(status: u16) -> RequestAnswer {
    RequestAnswer {
        status,
        reason: (status >= 400).then(|| "STORE_BUSY".to_owned()),
        content_type: Some("application/json".to_owned()),
        body: Some(format!("{{\"status\":{status}}}")),
    }
}

async fn spend<L: RequestLedger>(
    ledger: &L,
    store_id: StoreId,
    n: u8,
    request: &RequestRecord,
) -> Result<(), PortError> {
    let mut tx = ledger.begin().await?;
    ledger.use_key(&mut tx, store_id, &key(n)?, request).await?;
    tx.commit().await
}

/// A free key reads as nothing; a used one reads back with every field, with a person and without.
///
/// # Errors
///
/// [`CaseFailure`] if the obligation does not hold.
pub async fn a_committed_key_reads_back_whole<H: RequestLedgerHarness>(
    harness: &H,
) -> Result<(), CaseFailure> {
    let ledger = harness.fresh().await?;
    let store_id = harness.store_id();
    let obligation = atomicity();
    obligation.require(
        ledger.used_key(store_id, &key(1)?).await?.is_none(),
        "a fresh ledger reported a key it never used",
    )?;
    for (n, employee) in [(1, Some(0xE1)), (2, None)] {
        let request = request(n, employee)?;
        spend(&ledger, store_id, n, &request).await?;
        let found = ledger.used_key(store_id, &key(n)?).await?;
        let used = obligation.require_nth(found.as_slice(), 0, "the used key")?;
        obligation.require_eq(&used.request, &request, "a used key reads back unchanged")?;
        obligation.require(used.answer.is_none(), "nothing has answered it yet")?;
    }
    Ok(())
}

/// A transaction that does not commit leaves its key free, so the request can be sent again.
///
/// # Errors
///
/// [`CaseFailure`] if the obligation does not hold.
pub async fn an_uncommitted_key_is_free<H: RequestLedgerHarness>(
    harness: &H,
) -> Result<(), CaseFailure> {
    let ledger = harness.fresh().await?;
    let store_id = harness.store_id();
    let mut tx = ledger.begin().await?;
    ledger
        .use_key(&mut tx, store_id, &key(1)?, &request(1, None)?)
        .await?;
    tx.rollback().await?;
    atomicity().require(
        ledger.used_key(store_id, &key(1)?).await?.is_none(),
        "a rolled-back key still read as used, so the act could never be done",
    )
}

/// A second transaction on a used key fails at commit, and its events do not land.
///
/// # Errors
///
/// [`CaseFailure`] if the obligation does not hold.
pub async fn a_used_key_is_refused_with_its_events<H: RequestLedgerHarness>(
    harness: &H,
) -> Result<(), CaseFailure> {
    let ledger = harness.fresh().await?;
    let store_id = harness.store_id();
    let first = request(1, Some(0xE1))?;
    spend(&ledger, store_id, 1, &first).await?;

    let events = fixtures::activations(store_id, 1, 1);
    let mut tx = ledger.begin().await?;
    ledger.append(&mut tx, &events).await?;
    ledger
        .use_key(&mut tx, store_id, &key(1)?, &request(2, None)?)
        .await?;
    let obligation = once();
    let status = tx.commit().await.err().map(|error| error.status());
    obligation.require_eq(
        &status,
        &Some(ErrorStatus::AlreadyExists),
        "a used key fails its commit with AlreadyExists",
    )?;
    let landed = ledger
        .read(&EventQuery::first(store_id, NonZeroU32::MIN))
        .await?;
    obligation.require(
        landed.is_empty(),
        "the refused transaction's events landed all the same",
    )?;
    let found = ledger.used_key(store_id, &key(1)?).await?;
    let used = obligation.require_nth(found.as_slice(), 0, "the used key")?;
    obligation.require_eq(&used.request, &first, "the first use stands")
}

/// The first answer is kept, a second changes nothing, and a free key keeps none.
///
/// # Errors
///
/// [`CaseFailure`] if the obligation does not hold.
pub async fn the_first_answer_stands<H: RequestLedgerHarness>(
    harness: &H,
) -> Result<(), CaseFailure> {
    let ledger = harness.fresh().await?;
    let store_id = harness.store_id();
    spend(&ledger, store_id, 1, &request(1, None)?).await?;
    let obligation = once();
    let mut kept = Vec::new();
    for (n, status) in [(1, 503), (1, 200), (2, 200)] {
        kept.push(
            ledger
                .keep_answer(store_id, &key(n)?, &answer(status))
                .await?,
        );
    }
    obligation.require_eq(
        &kept,
        &vec![true, false, false],
        "an answer is kept once, and only for a used key",
    )?;
    let found = ledger.used_key(store_id, &key(1)?).await?;
    let used = obligation.require_nth(found.as_slice(), 0, "the used key")?;
    obligation.require_eq(&used.answer, &Some(answer(503)), "the first answer stands")?;
    obligation.require(
        ledger.used_key(store_id, &key(2)?).await?.is_none(),
        "keeping an answer used a free key",
    )
}

/// A sweep takes at most its limit, oldest first, and never a key as new as the time it is given.
///
/// # Errors
///
/// [`CaseFailure`] if the obligation does not hold.
pub async fn a_sweep_forgets_the_oldest_first<H: RequestLedgerHarness>(
    harness: &H,
) -> Result<(), CaseFailure> {
    let ledger = harness.fresh().await?;
    let store_id = harness.store_id();
    for n in [3, 1, 4, 2] {
        spend(&ledger, store_id, n, &request(n, None)?).await?;
    }
    let before = request(4, None)?.received_at;
    let obligation = forgetting();
    for (went, left) in [(2, vec![3, 4]), (1, vec![4]), (0, vec![4])] {
        let swept = ledger.forget_keys(store_id, before, 2).await?;
        obligation.require_eq(&swept, &went, "how many a sweep forgets")?;
        let mut found = Vec::new();
        for n in 1..=4 {
            if ledger.used_key(store_id, &key(n)?).await?.is_some() {
                found.push(n);
            }
        }
        obligation.require_eq(&found, &left, "which keys are left")?;
    }
    Ok(())
}
