// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A card taken through the card terminal
//! ([ADR-0230](../../../../../docs/adr/0230-a-card-is-taken-through-the-terminal-port-and-an-unknown-result-parks-the-bill.md)).
//!
//! The edge mints the payment's id, records that the terminal is about to be asked, asks it, and
//! records what it concluded ([ADR-0353](../../../../../docs/adr/0353-a-card-attempt-is-recorded-before-the-terminal-is-asked-and-holds-its-bill.md)).
//! A capture is a payment as any other, and a decline ends the attempt. From the first record to the
//! last the attempt **holds** the bill, which takes nothing else. An outcome the terminal could not
//! give keeps the hold, as does a store that stopped midway, until a person looks the attempt up,
//! confirms it from the terminal's slip, or cancels it on the terminal. Nothing here ever guesses: a
//! timeout is never a decline. No card data is held, only the terminal's reference.

use core::future::poll_fn;
use core::pin::pin;
use core::task::Poll;
use std::sync::Arc;
use std::time::Duration;

use pos_core::StateMachine;
use pos_core::billing::Payment;
use pos_core::capability::Capability;
use pos_core::decision::{Actor, DecisionCtx};
use pos_core::error::DomainError;
use pos_core::machines::{Bill, BillTrigger};
use pos_core::permission::Permission;
use pos_ports::dynamic::DynPaymentTerminal;
use pos_ports::error::PortError;
use pos_ports::payment::{PaymentAttempt, PaymentReference, PaymentRequest};
use pos_ports::subject_store::SubjectStore;
use pos_proto::billing::CardByHand;
use pos_proto::error::ErrorStatus;
use pos_proto::events::BillingPaymentCaptured;
use pos_proto::ids::{BillId, PaymentId};
use pos_proto::money::Money;
use pos_proto::text::TerminalReference;
use pos_proto::{BillState, Open, PaymentMethod, PaymentOutcome};

use super::PaymentTaken;
use crate::app::{AppError, Edge, Projection, TillScope};
use crate::store::EdgeStore;

/// The terminal an edge takes cards through, behind a trait object.
#[derive(Clone)]
pub(in crate::app) struct CardTerminal(pub(in crate::app) Arc<dyn DynPaymentTerminal>);

impl core::fmt::Debug for CardTerminal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("CardTerminal")
    }
}

/// Why a card through the terminal was refused (ADR-0230), each with the reason the till reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CardRefusal {
    /// The edge has no card terminal: a card is recorded by hand (decision 1).
    #[error("this store takes no card through a terminal")]
    TerminalNone,
    /// The card terminal was not reached, and no money moved (decision 2).
    #[error("the card terminal could not be reached")]
    TerminalUnavailable,
    /// The bill is parked on a card whose outcome is not known, and takes nothing else until it is
    /// resolved (decision 2).
    #[error("a card's result on this bill is not known yet")]
    ResultUnknown,
    /// The terminal is being asked for a card on this bill now (ADR-0353 decision 3).
    #[error("a card is being taken for this bill")]
    InProgress,
    /// The store has a terminal, and takes no card by hand beside it (ADR-0353 decision 10).
    #[error("this store takes a card only through its card terminal")]
    ByHandRefused,
    /// The bill is not parked on the card named (decision 3).
    #[error("this bill is not waiting on that card")]
    NotParked,
    /// A cancel of a card the terminal had already settled: confirm it instead (decision 3).
    #[error("the card terminal has already taken that card")]
    AlreadyCaptured,
}

impl CardRefusal {
    /// Every refusal, for a check that the edge answers each.
    pub const ALL: [Self; 7] = [
        Self::ByHandRefused,
        Self::TerminalNone,
        Self::TerminalUnavailable,
        Self::ResultUnknown,
        Self::InProgress,
        Self::NotParked,
        Self::AlreadyCaptured,
    ];

    /// The token the till translates (`pos-error-reason`).
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::TerminalNone => "CARD_TERMINAL_NONE",
            Self::TerminalUnavailable => "CARD_TERMINAL_UNAVAILABLE",
            Self::ResultUnknown => "CARD_RESULT_UNKNOWN",
            Self::InProgress => "CARD_IN_PROGRESS",
            Self::ByHandRefused => "CARD_BY_HAND_REFUSED",
            Self::NotParked => "CARD_NOT_PARKED",
            Self::AlreadyCaptured => "CARD_ALREADY_CAPTURED",
        }
    }
}

/// A card a till asks the terminal to take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CardAsk {
    /// What it applies to the bill.
    pub amount: Money,
    /// The tip on it, taken on the terminal with the amount and held apart from the sale.
    pub tip: Money,
    /// How many equal shares an even split asked for, when it is one of them (ADR-0220).
    pub split_ways: Option<u8>,
}

/// The attempt a bill is held by: the terminal is being asked, or its outcome is not known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParkedCard {
    /// The attempt.
    pub payment_id: PaymentId,
    /// The terminal's reference for it, which a look-up and a cancel use. `None` until the terminal
    /// has answered, and for an attempt the store stopped in the middle of.
    pub reference: Option<String>,
    /// What it would apply to the bill.
    pub amount: Money,
    /// The tip on it.
    pub tip: Money,
}

/// What came of a card.
#[derive(Debug, Clone)]
pub enum CardOutcome {
    /// The terminal took it, and it is recorded as a payment.
    Captured {
        /// The attempt.
        payment_id: PaymentId,
        /// What the payment came to on the bill, boxed: it holds the settled bill.
        taken: Box<PaymentTaken>,
    },
    /// The terminal declined it, and its decline ends the attempt.
    Declined {
        /// The attempt.
        payment_id: PaymentId,
    },
    /// The outcome is not known: the bill is parked on this attempt.
    Unknown {
        /// The attempt.
        payment_id: PaymentId,
    },
}

/// How a person resolves a parked card (ADR-0230 decision 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardResolution {
    /// Ask the terminal what became of it.
    LookUp,
    /// The terminal's own slip says it was approved.
    Confirm,
    /// Void it on the terminal.
    Cancel,
}

/// A payment the terminal took: the id minted before it was asked and its reference, carried to
/// the `billing.payment.captured` that records it.
#[derive(Debug, Clone)]
pub(in crate::app) struct CardMark {
    /// `None` for a card recorded by hand, which no attempt was made for.
    pub(in crate::app) payment_id: Option<PaymentId>,
    /// `None` for one confirmed by hand that the terminal never gave the store a reference for.
    pub(in crate::app) reference: Option<String>,
    /// Whether a kiosk's own record takes it, which may take this one payment and no other
    /// (ADR-0230 decision 7).
    pub(in crate::app) kiosk: bool,
    /// The manager who agreed to a card confirmed by hand (ADR-0243), recorded beside the capture
    /// in the same transaction.
    pub(in crate::app) confirmed_by: Option<pos_proto::ids::EmployeeId>,
}

impl CardMark {
    /// The terminal's reference, as the payment records it.
    pub(in crate::app) fn terminal_reference(&self) -> Option<TerminalReference> {
        self.reference.as_deref().map(TerminalReference::new)
    }

    /// The override event a hand-confirmed card's manager writes, in the capture's transaction.
    pub(in crate::app) fn approval_record(
        card: Option<&Self>,
    ) -> Option<pos_proto::events::SecurityPermissionOverridden> {
        card.and_then(|card| card.confirmed_by).map(|approver| {
            pos_proto::events::SecurityPermissionOverridden {
                permission_key: pos_proto::text::PermissionKey::new(Permission::VoidBill.meta().id),
                approver_employee_id: approver,
                exceeded_by: None,
            }
        })
    }
}

impl CardMark {
    /// Lets a kiosk's own record take the card the terminal took for it, and nothing else: the
    /// fixed kiosk set does not hold `billing.payment.take`, and this is the one payment it makes.
    pub(in crate::app) fn admit(card: Option<&Self>, ctx: &mut DecisionCtx) {
        if card.is_some_and(|card| card.kiosk) {
            Self::admit_kiosk(ctx);
        }
    }

    fn admit_kiosk(ctx: &mut DecisionCtx) {
        ctx.granted.insert(Permission::TakePayment);
        ctx.granted_directly.insert(Permission::TakePayment);
    }
}

/// What became of an attempt while the terminal was still being asked about it: `None` while it holds
/// its bill, or the outcome a person closed it with.
pub(in crate::app) type AskedCards = std::collections::HashMap<PaymentId, Option<PaymentOutcome>>;

impl Projection {
    /// Holds `bill_id` with `card`, in place of what was known of the same attempt. A bill is held by
    /// one attempt at a time, but for a capture reported after its attempt was closed.
    pub(in crate::app) fn park_card(&mut self, bill_id: BillId, card: ParkedCard) {
        let held = self.parked_cards.entry(bill_id).or_default();
        match held
            .iter_mut()
            .find(|known| known.payment_id == card.payment_id)
        {
            Some(known) => *known = card,
            None => held.push(card),
        }
    }

    /// Ends `payment_id`'s hold on `bill_id`, if it has one.
    pub(in crate::app) fn unpark_card(&mut self, bill_id: BillId, payment_id: PaymentId) {
        if let Some(held) = self.parked_cards.get_mut(&bill_id) {
            held.retain(|card| card.payment_id != payment_id);
            if held.is_empty() {
                self.parked_cards.remove(&bill_id);
            }
        }
    }

    /// Ends `payment_id`'s hold as `outcome`, for the ask that may still be waiting on the terminal.
    fn close_card(&mut self, bill_id: BillId, payment_id: PaymentId, outcome: PaymentOutcome) {
        self.unpark_card(bill_id, payment_id);
        if let Some(asked) = self.asked_cards.get_mut(&payment_id) {
            *asked = Some(outcome);
        }
    }

    /// The attempt `payment_id` that holds `bill_id`.
    fn held_card(&self, bill_id: BillId, payment_id: PaymentId) -> Option<&ParkedCard> {
        self.parked_cards
            .get(&bill_id)?
            .iter()
            .find(|card| card.payment_id == payment_id)
    }

    /// Folds what is recorded of a payment (ADR-0230 decision 5, ADR-0353 decision 5): a capture ends
    /// its hold and moves money, an attempt asked for or with no outcome holds its bill, and a decline
    /// ends the hold.
    /// Whether the payment moves money.
    pub(in crate::app) fn fold_card_outcome(&mut self, event: &BillingPaymentCaptured) -> bool {
        match event.outcome.known() {
            PaymentOutcome::Captured => {
                self.unpark_card(event.bill_id, event.payment_id);
                true
            }
            PaymentOutcome::Declined => {
                self.unpark_card(event.bill_id, event.payment_id);
                false
            }
            _ => {
                let reference = event.terminal_reference.as_ref();
                self.park_card(
                    event.bill_id,
                    ParkedCard {
                        payment_id: event.payment_id,
                        reference: reference.map(|r| r.as_str().to_owned()),
                        amount: event.applied_to_bill,
                        tip: event.tip_amount,
                    },
                );
                false
            }
        }
    }

    /// The attempt that holds `bill_id`.
    pub(in crate::app) fn parked_card(&self, bill_id: BillId) -> Option<&ParkedCard> {
        self.parked_cards.get(&bill_id)?.first()
    }
}

/// The payment `card` makes once it is captured.
fn card_payment(card: &ParkedCard) -> Result<Payment, AppError> {
    Ok(Payment {
        method: PaymentMethod::Card,
        tendered: card
            .amount
            .checked_add(card.tip)
            .map_err(DomainError::from)?,
        applied_to_bill: card.amount,
        tip: card.tip,
    })
}

/// Whether `attempt` is a capture of exactly `total`: anything else that is not a decline is not
/// known, a partial authorisation included (ADR-0230 decision 2).
fn captured_exactly(attempt: &PaymentAttempt, total: Money) -> bool {
    attempt.is_captured() && attempt.amount == total
}

/// Whether the terminal concluded a decline.
fn declined(attempt: &PaymentAttempt) -> bool {
    attempt.outcome.known() == PaymentOutcome::Declined
}

/// The refusal a terminal's error is: the port promises an error only where the terminal was never
/// reached, so nothing happened.
fn terminal_error(error: &PortError) -> AppError {
    tracing::warn!(status = ?error.status(), "the card terminal was not reached");
    AppError::Card(CardRefusal::TerminalUnavailable)
}

impl<S: EdgeStore> Edge<S> {
    /// Refuses an act on `bill_id` while a card attempt holds it (ADR-0230 decision 2): a tender, and
    /// everything that would change what the bill owes or covers, since a card that turns out captured
    /// must still fit it (ADR-0353 decision 3). A capture reported after its bill closed holds nothing.
    pub(in crate::app) fn refuse_parked(&self, bill_id: BillId) -> Result<(), AppError> {
        let projection = self.lock_projection();
        let Some(card) = projection.parked_card(bill_id) else {
            return Ok(());
        };
        if projection
            .bill(bill_id)
            .is_some_and(|bill| bill.state != BillState::Open)
        {
            return Ok(());
        }
        Err(AppError::Card(
            if projection.asked_cards.contains_key(&card.payment_id) {
                CardRefusal::InProgress
            } else {
                CardRefusal::ResultUnknown
            },
        ))
    }
}

/// An attempt the terminal is being asked about. Dropped with the ask, whether it was answered or not,
/// so a hold never reads as in progress when nobody is asking.
struct Asking<'a, S: EdgeStore> {
    edge: &'a Edge<S>,
    payment_id: PaymentId,
}

impl<S: EdgeStore> Asking<'_, S> {
    /// The outcome a person closed the attempt with meanwhile, or `None` while it holds its bill.
    fn closed(&self) -> Option<PaymentOutcome> {
        let projection = self.edge.lock_projection();
        projection.asked_cards.get(&self.payment_id).copied()?
    }
}

impl<S: EdgeStore> Drop for Asking<'_, S> {
    fn drop(&mut self) {
        self.edge
            .lock_projection()
            .asked_cards
            .remove(&self.payment_id);
    }
}

impl<S: EdgeStore + SubjectStore> Edge<S> {
    /// The attempt that holds `bill_id`, for every till's read.
    #[must_use]
    pub fn parked_card(&self, bill_id: BillId) -> Option<ParkedCard> {
        self.lock_projection().parked_card(bill_id).cloned()
    }

    /// Whether the terminal is being asked about `payment_id` now.
    #[must_use]
    pub fn card_is_asked(&self, payment_id: PaymentId) -> bool {
        self.lock_projection().asked_cards.contains_key(&payment_id)
    }

    /// Whether this edge takes cards through a terminal.
    #[must_use]
    pub fn takes_card_by_terminal(&self) -> bool {
        self.card_terminal.is_some()
    }

    fn terminal(&self) -> Result<CardTerminal, AppError> {
        self.card_terminal
            .clone()
            .ok_or(AppError::Card(CardRefusal::TerminalNone))
    }

    /// Takes a card towards `bill_id` through the terminal (ADR-0230 decision 2): records the attempt,
    /// asks with no turn held, and records the answer (ADR-0353 decisions 2 and 4).
    ///
    /// A kiosk's own record may take one only for a bill on an order it opened, for the whole of
    /// what remains, with no tip (decision 7).
    ///
    /// # Errors
    ///
    /// [`CardRefusal::TerminalNone`] where the edge has no terminal; [`CardRefusal::InProgress`] or
    /// [`CardRefusal::ResultUnknown`] for a bill a card holds; [`AppError::UnknownBill`];
    /// [`AppError::PaymentExceedsRemaining`]; [`AppError::Domain`] for a bill that is not open or a
    /// permission not held; or the refusals of [`Self::take_payment_at`]: all before the terminal is
    /// asked. [`CardRefusal::TerminalUnavailable`] where the terminal was not reached: no money moved.
    pub async fn take_card_at(
        &self,
        actor: Actor,
        scope: TillScope,
        bill_id: BillId,
        ask: CardAsk,
    ) -> Result<CardOutcome, AppError> {
        let terminal = self.terminal()?;
        let (card, kiosk, asking) = self.request_card(actor, scope, bill_id, ask).await?;
        let payment_id = card.payment_id;
        let total = card
            .amount
            .checked_add(card.tip)
            .map_err(DomainError::from)?;
        let request = PaymentRequest {
            payment_id,
            store_id: self.identity.store_id,
            bill_id,
            amount: total,
            method: PaymentMethod::Card,
        };
        let answered = self.ask_terminal(&terminal, &request).await;

        let turn = self.turn_to_record().await;
        let closed = asking.closed();
        let attempt = match answered {
            Ok(attempt) if !attempt.as_ref().is_some_and(declined) => attempt,
            unpaid => {
                // Declined, or never reached: no money moved.
                if closed.is_none() {
                    self.record_card_attempt(actor, bill_id, &card, PaymentOutcome::Declined)
                        .await?;
                }
                return match unpaid {
                    Ok(_) => Ok(CardOutcome::Declined { payment_id }),
                    Err(error) => Err(terminal_error(&error)),
                };
            }
        };
        let reference = attempt
            .as_ref()
            .map(|attempt| attempt.reference.as_str().to_owned());
        let card = ParkedCard {
            reference: reference.clone(),
            ..card
        };
        let attempt = attempt.as_ref();
        match closed {
            None if attempt.is_some_and(|attempt| captured_exactly(attempt, total)) => {
                let mark = CardMark {
                    payment_id: Some(payment_id),
                    reference,
                    kiosk,
                    confirmed_by: None,
                };
                let taken = self
                    .record_card_capture(actor, scope, bill_id, (&card, &mark), ask.split_ways)
                    .await;
                match taken {
                    Err(error) => {
                        // The money has moved, so the hold stays for a person.
                        tracing::warn!(%error, "a card the terminal took could not be recorded; its bill is held");
                        self.record_card_attempt(actor, bill_id, &card, PaymentOutcome::Unknown)
                            .await?;
                        Ok(CardOutcome::Unknown { payment_id })
                    }
                    taken => taken,
                }
            }
            None => {
                self.record_card_attempt(actor, bill_id, &card, PaymentOutcome::Unknown)
                    .await?;
                Ok(CardOutcome::Unknown { payment_id })
            }
            // Cancelled while it was asked, and then taken.
            Some(PaymentOutcome::Declined) if attempt.is_some_and(PaymentAttempt::is_captured) => {
                self.record_card_attempt(actor, bill_id, &card, PaymentOutcome::Unknown)
                    .await?;
                drop(turn);
                self.void_late_capture(actor, bill_id, &terminal, &card)
                    .await
            }
            // A person closed it, and the terminal says nothing that contradicts them.
            Some(_) => Err(AppError::Card(CardRefusal::NotParked)),
        }
    }

    /// Asks the terminal, and waits `billing.card_answer_wait_seconds` for it. `None` is no answer in
    /// that time: the terminal may still take the card, and a look-up by the store's id finds out
    /// (ADR-0353 decision 4).
    async fn ask_terminal(
        &self,
        terminal: &CardTerminal,
        request: &PaymentRequest,
    ) -> Result<Option<PaymentAttempt>, PortError> {
        let mut answer = pin!(terminal.0.authorize(request));
        // Polled once first, so an answer already there is taken without a timer.
        if let Poll::Ready(answered) =
            poll_fn(|context| Poll::Ready(answer.as_mut().poll(context))).await
        {
            return answered.map(Some);
        }
        let seconds = self.session().billing.card_answer_wait_seconds();
        let wait = Duration::from_secs(u64::try_from(seconds).unwrap_or(0));
        if let Ok(answered) = tokio::time::timeout(wait, answer).await {
            return answered.map(Some);
        }
        tracing::warn!(payment_id = %request.payment_id, seconds, "the card terminal did not answer in time");
        Ok(None)
    }

    /// Checks a card as a payment is checked, records that the terminal is about to be asked for it,
    /// and holds its bill, all in one turn (ADR-0353 decision 2). The attempt, whether a kiosk's own
    /// record takes it, and the mark that it is being asked.
    async fn request_card(
        &self,
        actor: Actor,
        scope: TillScope,
        bill_id: BillId,
        ask: CardAsk,
    ) -> Result<(ParkedCard, bool, Asking<'_, S>), AppError> {
        let _turn = self.turn().await?;
        self.refuse_parked(bill_id)?;
        let bill = self
            .lock_projection()
            .bill(bill_id)
            .ok_or(AppError::UnknownBill)?;
        Bill::step(bill.state, BillTrigger::Settle).map_err(DomainError::from)?;
        self.refuse_changed_rates(bill_id)?;
        let session = self.session();
        let due = self.bill_totals(bill_id)?.total_due;
        let paid = self.paid_total(bill_id, due.currency_code)?;
        let remaining = due.checked_sub(paid).map_err(DomainError::from)?;
        if ask.amount.amount_minor <= 0
            || remaining
                .checked_sub(ask.amount)
                .map_err(DomainError::from)?
                .is_negative()
        {
            return Err(AppError::PaymentExceedsRemaining);
        }
        let kiosk = self.is_kiosk(actor.employee_id)
            && self.opened_by(bill.order_id, actor.employee_id)
            && ask.amount == remaining
            && ask.tip.is_zero();
        if ask.amount != remaining && !session.billing.part_payments() {
            return Err(AppError::PartPaymentsOff);
        }
        let mut ctx = self.decision_ctx(actor)?;
        if kiosk {
            CardMark::admit_kiosk(&mut ctx);
        }
        // A kiosk's record holds no `billing.payment.take`, so a kiosk outside its one payment is
        // refused here as any person without it is.
        ctx.require(Permission::TakePayment)?;
        if !ask.tip.is_zero() {
            ctx.require_capability(Capability::Tips)?;
        }
        if session.billing.check_before_payment() {
            self.require_fresh_check(bill.order_id, bill_id)?;
        }

        // The id first: a key minted after the answer could not deduplicate an answer that never
        // came (the port's contract, rule 2).
        let card = ParkedCard {
            payment_id: PaymentId::new(self.next_ulid()),
            reference: None,
            amount: ask.amount,
            tip: ask.tip,
        };
        let payment = card_payment(&card)?;
        payment.refuse_unreal().map_err(AppError::Domain)?;
        self.settle_drawer(&mut ctx, scope, core::slice::from_ref(&payment), None)?;
        self.write_card_attempt(
            actor,
            bill_id,
            &card,
            PaymentOutcome::Requested,
            ask.split_ways,
        )
        .await?;
        self.lock_projection()
            .asked_cards
            .insert(card.payment_id, None);
        let asking = Asking {
            edge: self,
            payment_id: card.payment_id,
        };
        Ok((card, kiosk, asking))
    }

    /// Asks the terminal, once, to void a capture it reported after the attempt was cancelled (ADR-0353
    /// decision 8). Voided, the attempt ends; otherwise it stays recorded as not known, for a person to
    /// confirm onto the bill or void on the terminal.
    async fn void_late_capture(
        &self,
        actor: Actor,
        bill_id: BillId,
        terminal: &CardTerminal,
        card: &ParkedCard,
    ) -> Result<CardOutcome, AppError> {
        let payment_id = card.payment_id;
        let reference = card.reference.as_deref().map(PaymentReference::new);
        let voided = terminal.0.void(payment_id, reference.as_ref()).await;
        if !voided.is_ok_and(|attempt| declined(&attempt)) {
            tracing::error!(%payment_id, "a cancelled card was taken by the terminal and could not be voided");
            return Ok(CardOutcome::Unknown { payment_id });
        }
        let _turn = self.turn_to_record().await;
        if self
            .lock_projection()
            .held_card(bill_id, payment_id)
            .is_some()
        {
            self.record_card_attempt(actor, bill_id, card, PaymentOutcome::Declined)
                .await?;
        }
        Ok(CardOutcome::Declined { payment_id })
    }

    /// Resolves the card `bill_id` is parked on (ADR-0230 decision 3).
    ///
    /// # Errors
    ///
    /// [`CardRefusal::NotParked`] where the bill is not parked on `payment_id`;
    /// [`CardRefusal::TerminalNone`] or [`CardRefusal::TerminalUnavailable`] for a look-up or a
    /// cancel the terminal cannot answer; [`CardRefusal::AlreadyCaptured`] for a cancel of an
    /// attempt the terminal settled; [`AppError::Domain`] for a permission not held; or the
    /// refusals of [`Self::take_payment_at`] for a capture.
    pub async fn resolve_card_at(
        &self,
        actor: Actor,
        scope: TillScope,
        (bill_id, payment_id): (BillId, PaymentId),
        resolution: CardResolution,
    ) -> Result<CardOutcome, AppError> {
        self.resolve_card_with(actor, scope, (bill_id, payment_id), resolution, None)
            .await
    }

    /// [`Self::resolve_card_at`], with the manager's `approval` a `CONFIRM` needs where the store's
    /// `billing.card_confirm_approval` is `MANAGER`, the default
    /// ([ADR-0243](../../../../../docs/adr/0243-a-hand-confirmed-card-needs-a-manager.md)). The
    /// approval is checked as a void's is, against `billing.bill.void`, and recorded beside the
    /// capture with the manager's id. A look-up and a cancel need none.
    ///
    /// # Errors
    ///
    /// As [`Self::resolve_card_at`], and [`AppError::ApprovalRequired`] or
    /// [`AppError::ApprovalRefused`] for a `CONFIRM` without a manager who may approve it.
    pub async fn resolve_card_with(
        &self,
        actor: Actor,
        scope: TillScope,
        (bill_id, payment_id): (BillId, PaymentId),
        resolution: CardResolution,
        approval: Option<&crate::app::Approval>,
    ) -> Result<CardOutcome, AppError> {
        let parked = self
            .lock_projection()
            .held_card(bill_id, payment_id)
            .cloned()
            .ok_or(AppError::Card(CardRefusal::NotParked))?;
        self.decision_ctx(actor)?.require(Permission::TakePayment)?;
        let approver = self.confirm_approver(actor, resolution, approval)?;
        let reference = parked.reference.as_deref().map(PaymentReference::new);
        let total = parked
            .amount
            .checked_add(parked.tip)
            .map_err(DomainError::from)?;
        let captured = match resolution {
            CardResolution::Confirm => true,
            CardResolution::LookUp => match self
                .terminal()?
                .0
                .look_up(payment_id, reference.as_ref())
                .await
            {
                Ok(attempt) if captured_exactly(&attempt, total) => true,
                Ok(attempt) if declined(&attempt) => false,
                Ok(_) => return Ok(CardOutcome::Unknown { payment_id }),
                // An attempt the acquirer never saw: the money did not move (the port, `look_up`).
                Err(error) if error.status() == ErrorStatus::NotFound => false,
                Err(error) => return Err(terminal_error(&error)),
            },
            CardResolution::Cancel => {
                match self
                    .terminal()?
                    .0
                    .void(payment_id, reference.as_ref())
                    .await
                {
                    Ok(attempt) if attempt.is_captured() => {
                        return Err(AppError::Card(CardRefusal::AlreadyCaptured));
                    }
                    Ok(attempt) if declined(&attempt) => false,
                    // Only the terminal's word ends the hold (ADR-0353 decision 7).
                    Ok(_) => return Ok(CardOutcome::Unknown { payment_id }),
                    Err(error) if error.status() == ErrorStatus::FailedPrecondition => {
                        return Err(AppError::Card(CardRefusal::AlreadyCaptured));
                    }
                    Err(error) if error.status() == ErrorStatus::NotFound => false,
                    Err(error) => return Err(terminal_error(&error)),
                }
            }
        };
        // The terminal was asked with no turn held, so the park is read again: another till may have
        // resolved it meanwhile (ADR-0346 decision 2).
        let _turn = self.turn_to_record().await;
        if self
            .lock_projection()
            .held_card(bill_id, payment_id)
            .is_none()
        {
            return Err(AppError::Card(CardRefusal::NotParked));
        }
        if captured {
            let mark = CardMark {
                payment_id: Some(payment_id),
                reference: parked.reference.clone(),
                kiosk: false,
                // The manager who agreed, written in the capture's own transaction, as a void
                // records its approver.
                confirmed_by: approver,
            };
            return self
                .record_card_capture(actor, scope, bill_id, (&parked, &mark), None)
                .await;
        }
        self.record_card_attempt(actor, bill_id, &parked, PaymentOutcome::Declined)
            .await?;
        Ok(CardOutcome::Declined { payment_id })
    }

    /// The manager who approves a `CONFIRM` where the store asks for one (ADR-0243), `None` where
    /// it does not or the act is not a `CONFIRM`.
    fn confirm_approver(
        &self,
        actor: Actor,
        resolution: CardResolution,
        approval: Option<&crate::app::Approval>,
    ) -> Result<Option<pos_proto::ids::EmployeeId>, AppError> {
        let manager = self.session().billing.card_confirm_approval()
            == pos_proto::billing::CardConfirmApproval::Manager;
        if resolution != CardResolution::Confirm || !manager {
            return Ok(None);
        }
        self.manager_agrees(actor, approval)
    }

    /// The manager who agrees to money the terminal has not vouched for, as a void's approver does
    /// (ADR-0243); `None` where the actor may agree themself.
    fn manager_agrees(
        &self,
        actor: Actor,
        approval: Option<&crate::app::Approval>,
    ) -> Result<Option<pos_proto::ids::EmployeeId>, AppError> {
        let mut ctx = self.decision_ctx(actor)?;
        let approver = self.resolve_step_up(&mut ctx, Permission::VoidBill, approval)?;
        ctx.require(Permission::VoidBill)?;
        Ok(approver)
    }

    /// What a payment taken at the till carries where one of `payments` is a card recorded by hand beside
    /// a terminal (ADR-0353 decision 10): the manager who agreed to it, if the store asks for one. `None`
    /// with no card among them, and at a store with no terminal.
    ///
    /// # Errors
    ///
    /// [`CardRefusal::ByHandRefused`] where the store takes a card only through its terminal, and the
    /// step-up's refusals where it asks for a manager.
    pub(in crate::app) fn card_by_hand(
        &self,
        actor: Actor,
        payments: &[Payment],
        approval: Option<&crate::app::Approval>,
    ) -> Result<Option<CardMark>, AppError> {
        let by_hand = payments
            .iter()
            .any(|payment| payment.method == PaymentMethod::Card);
        if !by_hand || !self.takes_card_by_terminal() {
            return Ok(None);
        }
        let confirmed_by = match self.session().billing.card_by_hand() {
            CardByHand::Refused => return Err(AppError::Card(CardRefusal::ByHandRefused)),
            CardByHand::Manager | CardByHand::Unspecified => {
                self.manager_agrees(actor, approval)?
            }
            CardByHand::Allowed => None,
        };
        Ok(Some(CardMark {
            payment_id: None,
            reference: None,
            kiosk: false,
            confirmed_by,
        }))
    }

    /// Records a capture as a payment, which ends the hold.
    async fn record_card_capture(
        &self,
        actor: Actor,
        scope: TillScope,
        bill_id: BillId,
        (card, mark): (&ParkedCard, &CardMark),
        split_ways: Option<u8>,
    ) -> Result<CardOutcome, AppError> {
        let _turn = self.turn_to_record().await;
        let payment = card_payment(card)?;
        let taken = self
            .take_tender(
                actor,
                scope,
                bill_id,
                (payment, Some(mark)),
                split_ways,
                None,
            )
            .await?;
        self.lock_projection()
            .close_card(bill_id, card.payment_id, PaymentOutcome::Captured);
        Ok(CardOutcome::Captured {
            payment_id: card.payment_id,
            taken: Box::new(taken),
        })
    }

    /// Records an attempt that moved no money on the bill: `Unknown` holds it, `Declined` ends the
    /// hold.
    async fn record_card_attempt(
        &self,
        actor: Actor,
        bill_id: BillId,
        card: &ParkedCard,
        outcome: PaymentOutcome,
    ) -> Result<(), AppError> {
        self.write_card_attempt(actor, bill_id, card, outcome, None)
            .await
    }

    async fn write_card_attempt(
        &self,
        actor: Actor,
        bill_id: BillId,
        card: &ParkedCard,
        outcome: PaymentOutcome,
        split_ways: Option<u8>,
    ) -> Result<(), AppError> {
        let _turn = self.turn_to_record().await;
        let ctx = self.decision_ctx(actor)?;
        let payment = card_payment(card)?;
        let event = BillingPaymentCaptured {
            bill_id,
            payment_id: card.payment_id,
            method: Open::from_known(PaymentMethod::Card),
            outcome: Open::from_known(outcome),
            tendered: payment.tendered,
            applied_to_bill: card.amount,
            change_given: Money::zero(card.amount.currency_code),
            tip_amount: card.tip,
            split_ways,
            terminal_reference: card.reference.as_deref().map(TerminalReference::new),
        };
        let (envelope, message) = self.prepare_on(&ctx, &event, None)?;
        self.append_and_publish(vec![envelope], vec![message])
            .await?;
        let mut projection = self.lock_projection();
        if outcome == PaymentOutcome::Declined {
            projection.close_card(bill_id, card.payment_id, outcome);
        } else {
            projection.park_card(bill_id, card.clone());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
