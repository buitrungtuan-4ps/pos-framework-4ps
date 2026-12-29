// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A card through the terminal (ADR-0230, ADR-0353): the attempt is recorded before the terminal is
//! asked, a capture is a payment, a decline ends the attempt, and an unknown result holds the bill
//! until a person resolves it — across a restart too.

use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};

use pos_fakes::{FakePaymentTerminal, FakeStore};
use pos_ports::dynamic::BoxFuture;
use pos_ports::event_store::{EventQuery, EventStore};
use pos_ports::payment::{PaymentAttempt, PaymentReference, PaymentRequest, PaymentTerminal};
use pos_ports::{PortError, PortName};
use pos_proto::events::BillingPaymentCaptured;
use pos_proto::ids::{BillId, FeeId, PaymentId, ReasonCodeId, TableId};
use pos_proto::money::Money;
use pos_proto::ulid::Ulid;
use pos_proto::{BillState, EventType, PaymentOutcome};

use crate::app::tests::{a_line, actor, cash, identity, vnd};
use crate::app::{
    AppError, CardAsk, CardOutcome, CardRefusal, CardResolution, Edge, EdgeSession, TillScope,
};
use crate::receipt::InMemoryReceipts;

fn edge_over(store: FakeStore, terminal: &FakePaymentTerminal) -> Edge<FakeStore> {
    Edge::new(
        store,
        identity(),
        EdgeSession::bootstrap(),
        Arc::new(InMemoryReceipts::new()),
    )
    .expect("seeds")
    .with_card_terminal(terminal.clone())
}

/// The bootstrap session with a manager, `MGR-1` (PIN `4417`), who may void a bill: the approver a
/// confirm by hand needs (ADR-0243).
fn with_a_manager() -> EdgeSession {
    use argon2::Argon2;
    use argon2::password_hash::PasswordHasher as _;
    use pos_core::permission::{Permission, PermissionSet};

    let pin_phc = Argon2::default()
        .hash_password_with_salt(b"4417", b"a-fixed-test-slt")
        .expect("hash")
        .to_string();
    let mut session = EdgeSession::bootstrap();
    session.staff.insert(
        "MGR-1",
        crate::app::StaffAuth {
            employee_id: Some(pos_proto::ids::EmployeeId::new(Ulid::from_u128(11))),
            permissions: PermissionSet::EMPTY.with(Permission::VoidBill),
            permissions_with_approval: PermissionSet::EMPTY,
            discount_ceiling: None,
            pin_phc: Some(pin_phc),
        },
    );
    session
}

/// Seats a table, sells one line and opens its bill: the bill and what it owes.
async fn an_open_bill(edge: &Edge<FakeStore>, table: u128) -> (BillId, Money) {
    let table = TableId::new(Ulid::from_u128(table));
    edge.seat_table(actor(), table, None).await.expect("seats");
    edge.add_line(actor(), table, a_line()).await.expect("adds");
    let bill_id = edge.open_bill(actor(), table).await.expect("opens").bill_id;
    let owed = edge.bill_totals(bill_id).expect("assembles").total_due;
    (bill_id, owed)
}

fn ask(amount: Money) -> CardAsk {
    CardAsk {
        amount,
        tip: vnd(0),
        split_ways: None,
    }
}

async fn payments(store: &FakeStore) -> Vec<BillingPaymentCaptured> {
    store
        .read(&EventQuery::first(
            identity().store_id,
            NonZeroU32::new(1_000).expect("not zero"),
        ))
        .await
        .expect("reads")
        .iter()
        .filter(|envelope| envelope.event_type.known() == Some(EventType::BillingPaymentCaptured))
        .map(|envelope| envelope.data.decode().expect("decodes"))
        .collect()
}

fn outcomes(payments: &[BillingPaymentCaptured]) -> Vec<PaymentOutcome> {
    payments
        .iter()
        .map(|payment| payment.outcome.known())
        .collect()
}

fn bill_state(edge: &Edge<FakeStore>, bill_id: BillId) -> BillState {
    edge.lock_projection().bill(bill_id).expect("known").state
}

#[test]
fn a_captured_card_settles_the_bill_under_the_id_the_terminal_was_given() {
    pos_fakes::executor::run_ready(async {
        let store = FakeStore::default();
        let terminal = FakePaymentTerminal::new();
        let edge = edge_over(store.clone(), &terminal);
        let (bill_id, owed) = an_open_bill(&edge, 1).await;

        let outcome = edge
            .take_card_at(actor(), TillScope::default(), bill_id, ask(owed))
            .await
            .expect("takes the card");
        let CardOutcome::Captured { payment_id, taken } = outcome else {
            panic!("a staged capture is captured: {outcome:?}");
        };
        assert!(
            taken.settled.is_some(),
            "it covered the bill, so it settled it"
        );
        assert_eq!(bill_state(&edge, bill_id), BillState::Settled);
        assert_eq!(terminal.authorisation_count(), 1);

        let recorded = payments(&store).await;
        assert_eq!(
            outcomes(&recorded),
            [PaymentOutcome::Requested, PaymentOutcome::Captured]
        );
        assert!(recorded.iter().all(|event| event.payment_id == payment_id));
        assert_eq!(
            recorded[1]
                .terminal_reference
                .as_ref()
                .map(|r| r.as_str().to_owned()),
            Some(format!("fake-{payment_id}"))
        );
    });
}

#[test]
fn a_declined_card_ends_its_attempt_and_the_bill_stays_open() {
    pos_fakes::executor::run_ready(async {
        let store = FakeStore::default();
        let terminal = FakePaymentTerminal::new();
        let edge = edge_over(store.clone(), &terminal);
        let (bill_id, owed) = an_open_bill(&edge, 2).await;

        terminal.stage_outcome(PaymentOutcome::Declined);
        let outcome = edge
            .take_card_at(actor(), TillScope::default(), bill_id, ask(owed))
            .await
            .expect("asks the terminal");
        assert!(matches!(outcome, CardOutcome::Declined { .. }));
        assert_eq!(
            outcomes(&payments(&store).await),
            [PaymentOutcome::Requested, PaymentOutcome::Declined]
        );
        assert_eq!(bill_state(&edge, bill_id), BillState::Open);
        // Another tender is taken as before.
        edge.settle_bill(actor(), bill_id, vec![cash(owed.amount_minor)], None)
            .await
            .expect("settles in cash");
    });
}

#[test]
fn an_unknown_result_parks_the_bill_and_it_takes_nothing_else_even_after_a_restart() {
    pos_fakes::executor::run_ready(async {
        let store = FakeStore::default();
        let terminal = FakePaymentTerminal::new();
        let edge = edge_over(store.clone(), &terminal);
        let (bill_id, owed) = an_open_bill(&edge, 3).await;

        terminal.stage_outcome(PaymentOutcome::Unknown);
        let outcome = edge
            .take_card_at(actor(), TillScope::default(), bill_id, ask(owed))
            .await
            .expect("asks the terminal");
        let CardOutcome::Unknown { payment_id } = outcome else {
            panic!("an unknown result is never guessed: {outcome:?}");
        };
        let recorded = payments(&store).await;
        assert_eq!(
            outcomes(&recorded),
            [PaymentOutcome::Requested, PaymentOutcome::Unknown]
        );
        let order_id = edge
            .lock_projection()
            .bill(bill_id)
            .expect("known")
            .order_id;
        assert!(
            edge.paid_towards(order_id, Some(bill_id)).is_none(),
            "an unknown card pays nothing"
        );

        // Every act that would take money twice, or drop it, is refused.
        let refused = edge
            .settle_bill(actor(), bill_id, vec![cash(owed.amount_minor)], None)
            .await;
        assert!(
            matches!(refused, Err(AppError::Card(CardRefusal::ResultUnknown))),
            "{refused:?}"
        );
        let refused = edge
            .take_card_at(actor(), TillScope::default(), bill_id, ask(owed))
            .await;
        assert!(
            matches!(refused, Err(AppError::Card(CardRefusal::ResultUnknown))),
            "{refused:?}"
        );
        let refused = edge
            .void_bill_at(
                actor(),
                TillScope::default(),
                bill_id,
                ReasonCodeId::new(Ulid::from_u128(1)),
                None,
            )
            .await;
        assert!(
            matches!(refused, Err(AppError::Card(CardRefusal::ResultUnknown))),
            "{refused:?}"
        );

        // A restart reads the park back off the log.
        let restarted = edge_over(store.clone(), &terminal);
        restarted.rebuild().await.expect("rebuilds");
        let parked = restarted.parked_card(bill_id).expect("still parked");
        assert_eq!(parked.payment_id, payment_id);
        assert_eq!(parked.reference, Some(format!("fake-{payment_id}")));
    });
}

/// ADR-0353 decision 3: nothing that changes what a parked bill owes or covers, so a card that turns out
/// captured still fits it.
#[test]
fn a_parked_bill_refuses_split_merge_discount_comp_waive_and_line_void() {
    pos_fakes::executor::run_ready(async {
        let store = FakeStore::default();
        let terminal = FakePaymentTerminal::new();
        let edge = edge_over(store.clone(), &terminal);
        let (bill_id, owed) = an_open_bill(&edge, 31).await;
        let (other, _) = an_open_bill(&edge, 32).await;
        let line = edge
            .lock_projection()
            .bill(bill_id)
            .expect("known")
            .order_line_ids[0];
        terminal.stage_outcome(PaymentOutcome::Unknown);
        edge.take_card_at(actor(), TillScope::default(), bill_id, ask(owed))
            .await
            .expect("asks the terminal");

        let reason = ReasonCodeId::new(Ulid::from_u128(1));
        let fee = FeeId::new(Ulid::from_u128(1));
        let refusals = [
            (
                "split",
                edge.split_bill(actor(), bill_id, vec![vec![line]])
                    .await
                    .err(),
            ),
            (
                "merge into",
                edge.merge_bills(actor(), bill_id, vec![other]).await.err(),
            ),
            (
                "merge from",
                edge.merge_bills(actor(), other, vec![bill_id]).await.err(),
            ),
            (
                "discount",
                edge.discount_bill(actor(), bill_id, vnd(1_000), reason, None)
                    .await
                    .err(),
            ),
            (
                "comp",
                edge.comp_line(actor(), bill_id, line, reason, None)
                    .await
                    .err(),
            ),
            (
                "waive",
                edge.waive_fee(actor(), bill_id, fee, reason, None)
                    .await
                    .err(),
            ),
            ("line void", edge.void_leaves_a_payable_bill(line).err()),
        ];
        for (act, refused) in refusals {
            assert!(
                matches!(refused, Some(AppError::Card(CardRefusal::ResultUnknown))),
                "{act}: {refused:?}"
            );
        }
    });
}

#[test]
fn a_look_up_settles_a_card_the_acquirer_later_says_was_captured() {
    pos_fakes::executor::run_ready(async {
        let store = FakeStore::default();
        let terminal = FakePaymentTerminal::new();
        let edge = edge_over(store.clone(), &terminal);
        let (bill_id, owed) = an_open_bill(&edge, 4).await;
        terminal.stage_outcome(PaymentOutcome::Unknown);
        let CardOutcome::Unknown { payment_id } = edge
            .take_card_at(actor(), TillScope::default(), bill_id, ask(owed))
            .await
            .expect("asks")
        else {
            panic!("staged unknown");
        };

        // Still unknown: nothing changes.
        let still = edge
            .resolve_card_at(
                actor(),
                TillScope::default(),
                (bill_id, payment_id),
                CardResolution::LookUp,
            )
            .await
            .expect("looks up");
        assert!(matches!(still, CardOutcome::Unknown { .. }));
        assert!(edge.parked_card(bill_id).is_some());

        terminal.conclude(payment_id, PaymentOutcome::Captured);
        let resolved = edge
            .resolve_card_at(
                actor(),
                TillScope::default(),
                (bill_id, payment_id),
                CardResolution::LookUp,
            )
            .await
            .expect("looks up");
        assert!(matches!(resolved, CardOutcome::Captured { .. }));
        assert!(edge.parked_card(bill_id).is_none());
        assert_eq!(bill_state(&edge, bill_id), BillState::Settled);
        assert_eq!(terminal.authorisation_count(), 1, "the money moved once");

        // The replay agrees: settled, not parked, paid once.
        let restarted = edge_over(store.clone(), &terminal);
        restarted.rebuild().await.expect("rebuilds");
        assert!(restarted.parked_card(bill_id).is_none());
        assert_eq!(bill_state(&restarted, bill_id), BillState::Settled);
    });
}

#[test]
fn a_cancel_voids_the_attempt_and_the_bill_is_paid_another_way() {
    pos_fakes::executor::run_ready(async {
        let store = FakeStore::default();
        let terminal = FakePaymentTerminal::new();
        let edge = edge_over(store.clone(), &terminal);
        let (bill_id, owed) = an_open_bill(&edge, 5).await;
        terminal.stage_outcome(PaymentOutcome::Unknown);
        let CardOutcome::Unknown { payment_id } = edge
            .take_card_at(actor(), TillScope::default(), bill_id, ask(owed))
            .await
            .expect("asks")
        else {
            panic!("staged unknown");
        };

        let cancelled = edge
            .resolve_card_at(
                actor(),
                TillScope::default(),
                (bill_id, payment_id),
                CardResolution::Cancel,
            )
            .await
            .expect("cancels");
        assert!(matches!(cancelled, CardOutcome::Declined { .. }));
        assert!(edge.parked_card(bill_id).is_none());
        edge.settle_bill(actor(), bill_id, vec![cash(owed.amount_minor)], None)
            .await
            .expect("settles in cash");

        assert_eq!(
            outcomes(&payments(&store).await),
            [
                PaymentOutcome::Requested,
                PaymentOutcome::Unknown,
                PaymentOutcome::Declined,
                PaymentOutcome::Captured
            ]
        );
        // The replay counts the cash alone.
        let restarted = edge_over(store.clone(), &terminal);
        restarted.rebuild().await.expect("rebuilds");
        assert_eq!(bill_state(&restarted, bill_id), BillState::Settled);
        assert_eq!(
            restarted
                .lock_projection()
                .paid(bill_id)
                .map(|paid| (paid.cash, paid.other)),
            Some((owed, vnd(0)))
        );
    });
}

#[test]
fn a_cancel_of_a_card_the_acquirer_took_is_refused_and_a_confirm_records_it() {
    pos_fakes::executor::run_ready(async {
        let store = FakeStore::default();
        let terminal = FakePaymentTerminal::new();
        let edge = edge_over(store.clone(), &terminal);
        let (bill_id, owed) = an_open_bill(&edge, 6).await;
        terminal.stage_outcome(PaymentOutcome::Unknown);
        let CardOutcome::Unknown { payment_id } = edge
            .take_card_at(actor(), TillScope::default(), bill_id, ask(owed))
            .await
            .expect("asks")
        else {
            panic!("staged unknown");
        };
        terminal.conclude(payment_id, PaymentOutcome::Captured);

        let refused = edge
            .resolve_card_at(
                actor(),
                TillScope::default(),
                (bill_id, payment_id),
                CardResolution::Cancel,
            )
            .await;
        assert!(
            matches!(refused, Err(AppError::Card(CardRefusal::AlreadyCaptured))),
            "{refused:?}"
        );
        assert!(edge.parked_card(bill_id).is_some());

        // ADR-0243: by default a confirm by hand needs a manager, as a void does.
        let alone = edge
            .resolve_card_at(
                actor(),
                TillScope::default(),
                (bill_id, payment_id),
                CardResolution::Confirm,
            )
            .await;
        assert!(
            matches!(alone, Err(AppError::ApprovalRequired)),
            "{alone:?}"
        );
        assert!(edge.parked_card(bill_id).is_some(), "nothing changed");

        edge.apply_session(with_a_manager());
        let manager = crate::app::Approval {
            code: "MGR-1".to_owned(),
            pin: "4417".to_owned(),
        };
        let confirmed = edge
            .resolve_card_with(
                actor(),
                TillScope::default(),
                (bill_id, payment_id),
                CardResolution::Confirm,
                Some(&manager),
            )
            .await
            .expect("confirms with a manager");
        assert!(matches!(confirmed, CardOutcome::Captured { .. }));
        assert_eq!(bill_state(&edge, bill_id), BillState::Settled);
        let logged = store
            .read(&EventQuery::first(
                identity().store_id,
                NonZeroU32::new(200).expect("200 is not zero"),
            ))
            .await
            .expect("reads");
        let position = |wanted: EventType| {
            logged
                .iter()
                .rposition(|event| event.event_type.as_str() == wanted.as_str())
        };
        let approved = position(EventType::SecurityPermissionOverridden)
            .expect("the manager who agreed is recorded");
        let settled = position(EventType::BillingBillSettled).expect("the bill settled");
        assert!(
            approved < settled,
            "the manager is written in the capture's own transaction, before the settle that closes \
             it, not after it in one of its own"
        );
    });
}

#[test]
fn an_edge_with_no_terminal_says_so_and_a_card_is_recorded_by_hand() {
    pos_fakes::executor::run_ready(async {
        let edge = Edge::new(
            FakeStore::default(),
            identity(),
            EdgeSession::bootstrap(),
            Arc::new(InMemoryReceipts::new()),
        )
        .expect("seeds");
        let (bill_id, owed) = an_open_bill(&edge, 7).await;
        assert!(!edge.takes_card_by_terminal());
        let refused = edge
            .take_card_at(actor(), TillScope::default(), bill_id, ask(owed))
            .await;
        assert!(
            matches!(refused, Err(AppError::Card(CardRefusal::TerminalNone))),
            "{refused:?}"
        );
        let resolved = edge
            .resolve_card_at(
                actor(),
                TillScope::default(),
                (bill_id, PaymentId::new(Ulid::from_u128(9))),
                CardResolution::LookUp,
            )
            .await;
        assert!(
            matches!(resolved, Err(AppError::Card(CardRefusal::NotParked))),
            "{resolved:?}"
        );
    });
}

#[test]
fn a_card_for_more_than_the_bill_owes_never_reaches_the_terminal() {
    pos_fakes::executor::run_ready(async {
        let terminal = FakePaymentTerminal::new();
        let edge = edge_over(FakeStore::default(), &terminal);
        let (bill_id, owed) = an_open_bill(&edge, 8).await;
        let over = owed.checked_add(vnd(1)).expect("adds");
        let refused = edge
            .take_card_at(actor(), TillScope::default(), bill_id, ask(over))
            .await;
        assert!(
            matches!(refused, Err(AppError::PaymentExceedsRemaining)),
            "{refused:?}"
        );
        assert_eq!(terminal.authorisation_count(), 0);
    });
}

/// ADR-0243 decision 1: a store that sets `CARD_CONFIRM_APPROVAL_NONE` confirms by hand alone.
#[test]
fn a_store_that_asks_no_manager_confirms_a_card_alone() {
    pos_fakes::executor::run_ready(async {
        let store = FakeStore::default();
        let terminal = FakePaymentTerminal::new();
        let edge = edge_over(store.clone(), &terminal);
        let mut session = EdgeSession::bootstrap();
        session.billing.card_confirm_approval =
            pos_proto::Open::from_known(pos_proto::billing::CardConfirmApproval::None);
        edge.apply_session(session);
        let (bill_id, owed) = an_open_bill(&edge, 7).await;
        terminal.stage_outcome(PaymentOutcome::Unknown);
        let CardOutcome::Unknown { payment_id } = edge
            .take_card_at(actor(), TillScope::default(), bill_id, ask(owed))
            .await
            .expect("asks")
        else {
            panic!("staged unknown");
        };
        let confirmed = edge
            .resolve_card_at(
                actor(),
                TillScope::default(),
                (bill_id, payment_id),
                CardResolution::Confirm,
            )
            .await
            .expect("confirms alone");
        assert!(matches!(confirmed, CardOutcome::Captured { .. }));
    });
}

// --- while the terminal is being asked (ADR-0353) ---------------------------------------------------

/// A terminal that lets something else happen in the store before it answers, as a guest at the keypad
/// does.
#[derive(Clone, Default)]
struct SlowTerminal {
    inner: FakePaymentTerminal,
    meanwhile: Arc<Mutex<Option<BoxFuture<'static, ()>>>>,
    /// It is never reached.
    unreachable: bool,
    /// It reverses a capture, as one that has not sent its day's batch does.
    voids_captures: bool,
}

impl SlowTerminal {
    fn meanwhile(&self, act: impl Future<Output = ()> + Send + 'static) {
        *self.meanwhile.lock().expect("lock") = Some(Box::pin(act));
    }
}

impl PaymentTerminal for SlowTerminal {
    async fn authorize(&self, request: &PaymentRequest) -> Result<PaymentAttempt, PortError> {
        let act = self.meanwhile.lock().expect("lock").take();
        if let Some(act) = act {
            act.await;
        }
        if self.unreachable {
            return Err(PortError::unavailable(
                PortName::PaymentTerminal,
                "the cable is out",
            ));
        }
        self.inner.authorize(request).await
    }

    async fn look_up(
        &self,
        payment_id: PaymentId,
        reference: Option<&PaymentReference>,
    ) -> Result<PaymentAttempt, PortError> {
        self.inner.look_up(payment_id, reference).await
    }

    async fn void(
        &self,
        payment_id: PaymentId,
        reference: Option<&PaymentReference>,
    ) -> Result<PaymentAttempt, PortError> {
        if self.voids_captures {
            self.inner.conclude(payment_id, PaymentOutcome::Unknown);
        }
        self.inner.void(payment_id, reference).await
    }
}

/// A store over `terminal` with a bill open, shared so that something can happen in it while it asks.
async fn a_slow_store(
    store: &FakeStore,
    terminal: &SlowTerminal,
) -> (Arc<Edge<FakeStore>>, BillId, Money) {
    let edge = Edge::new(
        store.clone(),
        identity(),
        with_a_manager(),
        Arc::new(InMemoryReceipts::new()),
    )
    .expect("seeds")
    .with_card_terminal(terminal.clone());
    let edge = Arc::new(edge);
    let (bill_id, owed) = an_open_bill(&edge, 40).await;
    (edge, bill_id, owed)
}

/// A second till is refused while the first asks, before any terminal is asked, and so is every other
/// tender.
#[test]
fn a_second_till_is_refused_while_the_first_one_asks() {
    pos_fakes::executor::run_ready(async {
        let (store, terminal) = (FakeStore::default(), SlowTerminal::default());
        let (edge, bill_id, owed) = a_slow_store(&store, &terminal).await;
        let (second, log) = (Arc::clone(&edge), store.clone());
        terminal.meanwhile(async move {
            assert_eq!(
                outcomes(&payments(&log).await),
                [PaymentOutcome::Requested],
                "the attempt is in the log before the terminal is asked"
            );
            let card = second
                .take_card_at(actor(), TillScope::default(), bill_id, ask(owed))
                .await
                .err();
            let cash = second
                .settle_bill(actor(), bill_id, vec![cash(owed.amount_minor)], None)
                .await
                .err();
            for refused in [card, cash] {
                assert!(
                    matches!(refused, Some(AppError::Card(CardRefusal::InProgress))),
                    "{refused:?}"
                );
            }
        });
        let outcome = edge
            .take_card_at(actor(), TillScope::default(), bill_id, ask(owed))
            .await
            .expect("takes the card");
        assert!(matches!(outcome, CardOutcome::Captured { .. }));
        assert_eq!(terminal.inner.authorisation_count(), 1);
        assert_eq!(bill_state(&edge, bill_id), BillState::Settled);
    });
}

/// A store that stops while the terminal is being asked finds the attempt when it starts again, holds the
/// bill, and learns what became of it by its own id.
#[test]
fn a_store_that_stops_while_asking_holds_the_bill_and_finds_the_attempt() {
    for taken in [true, false] {
        pos_fakes::executor::run_ready(async {
            let (store, terminal) = (FakeStore::default(), SlowTerminal::default());
            let (edge, bill_id, owed) = a_slow_store(&store, &terminal).await;
            let copy = FakeStore::default();
            let (from, to) = (store.clone(), copy.clone());
            // The log as it is when the store stops: the terminal is asked, and nothing is answered.
            terminal.meanwhile(async move { copy_log(&from, &to).await });
            edge.take_card_at(actor(), TillScope::default(), bill_id, ask(owed))
                .await
                .expect("takes the card");

            let at_the_acquirer = if taken {
                terminal.inner.clone()
            } else {
                FakePaymentTerminal::new()
            };
            let restarted = edge_over(copy.clone(), &at_the_acquirer);
            restarted.rebuild().await.expect("rebuilds");
            let held = restarted.parked_card(bill_id).expect("the bill is held");
            assert_eq!(held.reference, None);
            let refused = restarted
                .settle_bill(actor(), bill_id, vec![cash(owed.amount_minor)], None)
                .await;
            assert!(
                matches!(refused, Err(AppError::Card(CardRefusal::ResultUnknown))),
                "nobody is asking any more: {refused:?}"
            );

            let found = restarted
                .resolve_card_at(
                    actor(),
                    TillScope::default(),
                    (bill_id, held.payment_id),
                    CardResolution::LookUp,
                )
                .await
                .expect("looks up");
            if taken {
                assert!(matches!(found, CardOutcome::Captured { .. }));
                assert_eq!(bill_state(&restarted, bill_id), BillState::Settled);
            } else {
                assert!(matches!(found, CardOutcome::Declined { .. }));
                restarted
                    .settle_bill(actor(), bill_id, vec![cash(owed.amount_minor)], None)
                    .await
                    .expect("settles in cash");
            }
        });
    }
}

async fn copy_log(from: &FakeStore, to: &FakeStore) {
    use pos_ports::{Transactional as _, TxContext as _};

    let all = EventQuery::first(identity().store_id, NonZeroU32::MAX);
    let events = from.read(&all).await.expect("reads");
    let mut tx = to.begin().await.expect("begins");
    to.append(&mut tx, &events).await.expect("appends");
    tx.commit().await.expect("commits");
}

/// ADR-0353 decision 8: a card cancelled while it was asked, and then taken, is recorded and voided once;
/// one the terminal will not void holds the bill for a person.
#[test]
fn a_capture_after_a_cancel_is_voided_or_holds_the_bill() {
    for voids_captures in [true, false] {
        pos_fakes::executor::run_ready(async {
            let store = FakeStore::default();
            let terminal = SlowTerminal {
                voids_captures,
                ..SlowTerminal::default()
            };
            let (edge, bill_id, owed) = a_slow_store(&store, &terminal).await;
            let other = Arc::clone(&edge);
            terminal.meanwhile(async move {
                let held = other.parked_card(bill_id).expect("held").payment_id;
                other
                    .resolve_card_at(
                        actor(),
                        TillScope::default(),
                        (bill_id, held),
                        CardResolution::Cancel,
                    )
                    .await
                    .expect("cancels: the terminal knows nothing of it yet");
            });
            let outcome = edge
                .take_card_at(actor(), TillScope::default(), bill_id, ask(owed))
                .await
                .expect("answers");
            let recorded = outcomes(&payments(&store).await);
            let before = [
                PaymentOutcome::Requested,
                PaymentOutcome::Declined,
                PaymentOutcome::Unknown,
            ];
            assert_eq!(recorded[..3], before);
            if voids_captures {
                assert!(matches!(outcome, CardOutcome::Declined { .. }));
                assert_eq!(recorded[3..], [PaymentOutcome::Declined]);
                assert!(edge.parked_card(bill_id).is_none());
            } else {
                assert!(matches!(outcome, CardOutcome::Unknown { .. }));
                assert_eq!(recorded.len(), 3);
                let refused = edge
                    .settle_bill(actor(), bill_id, vec![cash(owed.amount_minor)], None)
                    .await;
                assert!(
                    matches!(refused, Err(AppError::Card(CardRefusal::ResultUnknown))),
                    "{refused:?}"
                );
            }
        });
    }
}

/// A card a manager confirmed from the slip while it was asked is taken once, whatever the terminal then
/// answers.
#[test]
fn a_card_confirmed_while_it_was_asked_is_recorded_once() {
    pos_fakes::executor::run_ready(async {
        let (store, terminal) = (FakeStore::default(), SlowTerminal::default());
        let (edge, bill_id, owed) = a_slow_store(&store, &terminal).await;
        let other = Arc::clone(&edge);
        terminal.meanwhile(async move {
            let held = other.parked_card(bill_id).expect("held").payment_id;
            other
                .resolve_card_with(
                    actor(),
                    TillScope::default(),
                    (bill_id, held),
                    CardResolution::Confirm,
                    Some(&crate::app::Approval {
                        code: "MGR-1".to_owned(),
                        pin: "4417".to_owned(),
                    }),
                )
                .await
                .expect("confirms");
        });
        let refused = edge
            .take_card_at(actor(), TillScope::default(), bill_id, ask(owed))
            .await;
        assert!(
            matches!(refused, Err(AppError::Card(CardRefusal::NotParked))),
            "{refused:?}"
        );
        assert_eq!(
            outcomes(&payments(&store).await),
            [PaymentOutcome::Requested, PaymentOutcome::Captured]
        );
        assert_eq!(bill_state(&edge, bill_id), BillState::Settled);
    });
}

#[test]
fn a_terminal_never_reached_ends_the_attempt() {
    pos_fakes::executor::run_ready(async {
        let store = FakeStore::default();
        let terminal = SlowTerminal {
            unreachable: true,
            ..SlowTerminal::default()
        };
        let (edge, bill_id, owed) = a_slow_store(&store, &terminal).await;
        let refused = edge
            .take_card_at(actor(), TillScope::default(), bill_id, ask(owed))
            .await;
        assert!(
            matches!(
                refused,
                Err(AppError::Card(CardRefusal::TerminalUnavailable))
            ),
            "{refused:?}"
        );
        assert_eq!(
            outcomes(&payments(&store).await),
            [PaymentOutcome::Requested, PaymentOutcome::Declined]
        );
        edge.settle_bill(actor(), bill_id, vec![cash(owed.amount_minor)], None)
            .await
            .expect("settles in cash");
    });
}

/// A terminal that never answers leaves the bill held and not known once the wait is over, with no
/// reference to ask by (ADR-0353 decision 4).
#[tokio::test(start_paused = true)]
async fn a_terminal_that_never_answers_holds_the_bill_after_the_wait() {
    let (store, terminal) = (FakeStore::default(), SlowTerminal::default());
    let (edge, bill_id, owed) = a_slow_store(&store, &terminal).await;
    let mut session = with_a_manager();
    session.billing.card_answer_wait_seconds = Some(45);
    edge.apply_session(session);
    terminal.meanwhile(core::future::pending());

    let began = tokio::time::Instant::now();
    let outcome = edge
        .take_card_at(actor(), TillScope::default(), bill_id, ask(owed))
        .await
        .expect("gives up waiting");
    assert_eq!(began.elapsed().as_secs(), 45);
    let CardOutcome::Unknown { payment_id } = outcome else {
        panic!("no answer is never a decline: {outcome:?}");
    };
    let held = edge.parked_card(bill_id).expect("held");
    assert_eq!((held.payment_id, held.reference), (payment_id, None));
    assert!(!edge.card_is_asked(payment_id));
    assert_eq!(
        outcomes(&payments(&store).await),
        [PaymentOutcome::Requested, PaymentOutcome::Unknown]
    );
}

/// ADR-0353 decision 10: beside a terminal, `billing.card_by_hand` says who may record a card by hand,
/// whole or as a part, and the manager who agrees is recorded with it.
#[test]
fn a_card_by_hand_beside_a_terminal_needs_a_manager() {
    use crate::app::Approval;
    use pos_core::billing::Payment;
    use pos_proto::billing::CardByHand;
    use pos_proto::{Open, PaymentMethod};

    let edge_with = |by_hand: CardByHand, terminal: bool| {
        let mut session = with_a_manager();
        session.billing.card_by_hand = Open::from_known(by_hand);
        let store = FakeStore::default();
        let receipts = Arc::new(InMemoryReceipts::new());
        let edge = Edge::new(store.clone(), identity(), session, receipts).expect("seeds");
        if terminal {
            (store, edge.with_card_terminal(FakePaymentTerminal::new()))
        } else {
            (store, edge)
        }
    };
    let card = |amount: Money| Payment {
        method: PaymentMethod::Card,
        ..cash(amount.amount_minor)
    };
    let manager = Approval {
        code: "MGR-1".to_owned(),
        pin: "4417".to_owned(),
    };
    pos_fakes::executor::run_ready(async {
        let (store, edge) = edge_with(CardByHand::Unspecified, true);
        let (bill, owed) = an_open_bill(&edge, 1).await;
        let alone = edge
            .settle_bill(actor(), bill, vec![card(owed)], None)
            .await;
        assert!(
            matches!(alone, Err(AppError::ApprovalRequired)),
            "{alone:?}"
        );
        let (scope, half) = (TillScope::default(), vnd(100_000));
        let part = edge
            .take_payment_at(actor(), scope, bill, card(half), None, None)
            .await;
        assert!(matches!(part, Err(AppError::ApprovalRequired)), "{part:?}");
        edge.settle_bill_at(actor(), scope, bill, vec![card(owed)], None, Some(&manager))
            .await
            .expect("settles with a manager");
        let all = EventQuery::first(identity().store_id, NonZeroU32::new(100).expect("not zero"));
        let log = store.read(&all).await.expect("reads");
        let agreed = log.iter().filter(|event| {
            event.event_type.known() == Some(EventType::SecurityPermissionOverridden)
        });
        assert_eq!(agreed.count(), 1, "the manager is on record");

        let (_store, edge) = edge_with(CardByHand::Refused, true);
        let (bill, owed) = an_open_bill(&edge, 1).await;
        let refused = edge
            .settle_bill_at(actor(), scope, bill, vec![card(owed)], None, Some(&manager))
            .await;
        assert!(
            matches!(refused, Err(AppError::Card(CardRefusal::ByHandRefused))),
            "{refused:?}"
        );
        edge.settle_bill(actor(), bill, vec![cash(owed.amount_minor)], None)
            .await
            .expect("cash is not a card");

        for (by_hand, terminal) in [(CardByHand::Allowed, true), (CardByHand::Refused, false)] {
            let (_store, edge) = edge_with(by_hand, terminal);
            let (bill, owed) = an_open_bill(&edge, 1).await;
            edge.settle_bill(actor(), bill, vec![card(owed)], None)
                .await
                .expect("the cashier alone");
        }
    });
}
