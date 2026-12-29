// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A delivery order's recipient, typed at the till
//! ([ADR-0265](../../../../../docs/adr/0265-a-delivery-recipient-typed-at-the-till-stays-on-the-store.md)).
//!
//! A name, a phone and an address: personal data under Decree 13/2023 and the GDPR. Written only
//! where the store's `counter.delivery_recipient` is on, which the cloud sets only with a recorded
//! confirmation of its notice (ADR-0169). It lives in the edge's subject store alone, under a subject
//! whose id is the order's own id, so no event, log, ticket or cloud document ever names it, nor
//! even the subject that holds it. The record carries its own expiry, the store's
//! `delivery_recipient_retention_days` after it was first typed, and the daily sweep masks it then.

use std::collections::BTreeMap;
use std::fmt;

use pos_core::decision::Actor;
use pos_core::permission::Permission;
use pos_ports::TxContext;
use pos_ports::event_store::EventStore;
use pos_ports::subject_store::{SubjectRecord, SubjectStore};
use pos_proto::counter::{
    DeliveryRecipient, RECIPIENT_ADDRESS_MAX_CHARS, RECIPIENT_NAME_MAX_CHARS,
    RECIPIENT_PHONE_MAX_CHARS,
};
use pos_proto::ids::{OrderId, SubjectId};
use pos_proto::time::Timestamp;

use crate::app::{AppError, Edge, MILLISECONDS_PER_DAY};

/// The subject record's fields, one per part of the recipient.
const NAME_FIELD: &str = "recipient_name";
const PHONE_FIELD: &str = "recipient_phone";
const ADDRESS_FIELD: &str = "recipient_address";

/// A recipient staff typed: each part trimmed, optional, within its bound, with no control
/// character.
///
/// Its `Debug` never shows the text, so a recipient cannot reach a log through a formatted value.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Recipient {
    /// The person's name.
    pub name: Option<String>,
    /// Their phone number.
    pub phone: Option<String>,
    /// Where the order goes.
    pub address: Option<String>,
}

impl Recipient {
    /// Reads what was typed: a part of nothing but spaces is absent, and a recipient with no part
    /// at all clears what was kept.
    ///
    /// # Errors
    ///
    /// The sentence a refusal says, for a part too long or with a control character.
    pub fn parse(
        name: Option<&str>,
        phone: Option<&str>,
        address: Option<&str>,
    ) -> Result<Self, &'static str> {
        Ok(Self {
            name: part(
                name,
                RECIPIENT_NAME_MAX_CHARS,
                "a recipient's name has at most 120 characters",
            )?,
            phone: part(
                phone,
                RECIPIENT_PHONE_MAX_CHARS,
                "a recipient's phone has at most 32 characters",
            )?,
            address: part(
                address,
                RECIPIENT_ADDRESS_MAX_CHARS,
                "a recipient's address has at most 500 characters",
            )?,
        })
    }

    /// Whether no part is given.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.name.is_none() && self.phone.is_none() && self.address.is_none()
    }

    fn into_fields(self) -> BTreeMap<String, String> {
        [
            (NAME_FIELD, self.name),
            (PHONE_FIELD, self.phone),
            (ADDRESS_FIELD, self.address),
        ]
        .into_iter()
        .filter_map(|(field, value)| value.map(|value| (field.to_owned(), value)))
        .collect()
    }

    fn from_fields(mut fields: BTreeMap<String, String>) -> Self {
        Self {
            name: fields.remove(NAME_FIELD),
            phone: fields.remove(PHONE_FIELD),
            address: fields.remove(ADDRESS_FIELD),
        }
    }
}

impl fmt::Debug for Recipient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Recipient(..)")
    }
}

/// One part as typed: trimmed, `None` for nothing, refused past `max` characters or with a control
/// character. A line break in an address is a control character too: the till sends one line.
fn part(
    text: Option<&str>,
    max: usize,
    too_long: &'static str,
) -> Result<Option<String>, &'static str> {
    let Some(text) = text.map(str::trim).filter(|text| !text.is_empty()) else {
        return Ok(None);
    };
    if text.chars().count() > max {
        return Err(too_long);
    }
    if text.chars().any(char::is_control) {
        return Err("a recipient has no control character");
    }
    Ok(Some(text.to_owned()))
}

/// The subject a recipient is kept under: the order's own id.
fn recipient_subject(order_id: OrderId) -> SubjectId {
    SubjectId::new(order_id.as_ulid())
}

impl<S: EventStore + SubjectStore> Edge<S> {
    /// Writes, or with an empty recipient clears, an open delivery order's recipient, in the subject
    /// store only.
    ///
    /// # Errors
    ///
    /// [`AppError::Superseded`] on a replaced box, [`AppError::Domain`] without `sales.line.add`,
    /// [`AppError::RecipientOff`] where the store has not turned recipients on,
    /// [`AppError::UnknownOrder`] for an order that is no open delivery order, or
    /// [`AppError::Port`] if the store cannot be written.
    pub async fn set_recipient(
        &self,
        actor: Actor,
        order_id: OrderId,
        recipient: Recipient,
    ) -> Result<(), AppError> {
        let _turn = self.turn().await?;
        self.refuse_if_superseded()?;
        let ctx = self.decision_ctx(actor)?;
        ctx.require(Permission::AddLine)?;
        let session = self.session();
        if session.counter.delivery_recipient() != DeliveryRecipient::On {
            return Err(AppError::RecipientOff);
        }
        if !self.lock_projection().is_open_delivery_order(order_id) {
            return Err(AppError::UnknownOrder);
        }
        let store_id = self.identity.store_id;
        let subject_id = recipient_subject(order_id);
        // An edit keeps the first clock and its expiry, so editing never extends the period.
        let days = i64::from(session.counter.delivery_recipient_retention_days());
        let until = ctx
            .now
            .as_milliseconds_since_epoch()
            .saturating_add(days.saturating_mul(MILLISECONDS_PER_DAY));
        let until = Timestamp::from_milliseconds_since_epoch(until).unwrap_or(ctx.now);
        let kept = self
            .store
            .fetch(store_id, subject_id)
            .await?
            .filter(|record| !record.is_masked())
            .unwrap_or_else(|| SubjectRecord::new(ctx.now, BTreeMap::new()).retained_until(until));
        let record = SubjectRecord {
            fields: recipient.into_fields(),
            ..kept
        };
        let mut tx = self.begin_commit().await?;
        self.store
            .record(&mut tx, store_id, subject_id, &record)
            .await?;
        tx.commit().await?;
        tracing::info!(
            target: "audit",
            action = "sales.order.recipient.write",
            employee_id = %actor.employee_id,
            device_id = %actor.device_id,
            order_id = %order_id,
            "a delivery order's recipient was written"
        );
        Ok(())
    }

    /// The recipient kept for `order_id`, unmasked, where the store's recipients are on; nothing
    /// where they are off, so turning the setting off hides every recipient at once. Each read is
    /// on the audit log, by order and person, never by value.
    ///
    /// # Errors
    ///
    /// [`AppError::Domain`] without `sales.line.add`, or [`AppError::Port`] if the store cannot be
    /// read.
    pub async fn recipient(&self, actor: Actor, order_id: OrderId) -> Result<Recipient, AppError> {
        let ctx = self.decision_ctx(actor)?;
        ctx.require(Permission::AddLine)?;
        if self.session().counter.delivery_recipient() != DeliveryRecipient::On {
            return Ok(Recipient::default());
        }
        let record = self
            .store
            .fetch(self.identity.store_id, recipient_subject(order_id))
            .await?
            .filter(|record| !record.is_masked());
        let Some(record) = record else {
            return Ok(Recipient::default());
        };
        tracing::info!(
            target: "audit",
            action = "sales.order.recipient.read",
            employee_id = %actor.employee_id,
            device_id = %actor.device_id,
            order_id = %order_id,
            "a delivery order's recipient was read"
        );
        Ok(Recipient::from_fields(record.fields))
    }
}
