// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The cloud's projection of custom data
//! ([ADR-0194](../../../docs/adr/0194-custom-data-is-declared-and-personal-fields-are-kept-apart.md)
//! decision 3): one row per object and field, the value it holds now.
//!
//! [`fold_custom_data`] turns one `data.custom_field.set` or `data.custom_record.changed` event into
//! the rows it sets and clears, and [`project_custom_values`] brings one store's rows up to date
//! behind a cursor, as the rollups are ([ADR-0036](../../../docs/adr/0036-materialised-rollups.md)).
//! A row holds only what the event held: typed, non-personal values, and at most the `subject_id` of
//! the object's personal record. No personal value reaches the cloud this way (ADR-0206 decision 3).

use core::future::Future;
use core::num::NonZeroU32;

use pos_ports::PortError;
use pos_ports::event_store::{EventStore, LogPosition};
use pos_proto::envelope::{EventEnvelope, RawPayload};
use pos_proto::erasures::SubjectErasure;
use pos_proto::events::{
    CustomFieldValue, DataCustomFieldSet, DataCustomRecordChanged, DataSubjectErasureRefused,
    DataSubjectMasked, EventType,
};
use pos_proto::ids::{CustomFieldId, ObjectTypeId, PackageVersionId, StoreId, SubjectId, TenantId};
use pos_proto::package::DataObject;
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::Open;

mod summary;

pub use summary::{
    CustomValueSummary, FilterValue, SUMMARY_GROUPS_MAX, SummaryObject, SummaryQuery, ValueCount,
    ValueSummary, summarise, summary_csv,
};

/// How many events one projection page reads.
const PROJECT_PAGE: u32 = 512;

/// What a custom value is on: an existing object, or a record of an object type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CustomObject {
    /// An order, line, bill, table or shift.
    Existing(Open<DataObject>),
    /// A record of a package's object type.
    Record(ObjectTypeId),
}

/// One field's current value on one object or record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomValueRow {
    /// What the value is on.
    pub object: CustomObject,
    /// The object's or record's id.
    pub object_id: Ulid,
    /// The value, with its field's id.
    pub value: CustomFieldValue,
    /// The subject record holding the object's personal values, if it has one.
    pub subject_id: Option<SubjectId>,
    /// The package version whose declarations the value follows.
    pub package_version_id: PackageVersionId,
    /// When the value was set.
    pub event_time: Timestamp,
}

/// What one event does to a store's rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CustomValueChange {
    /// The row for this object and field now holds this value.
    Set(CustomValueRow),
    /// The value of this field on this object was cleared: its row goes.
    Cleared {
        /// The object's or record's id.
        object_id: Ulid,
        /// The field.
        custom_field_id: CustomFieldId,
    },
    /// The store's events name this subject: it holds the subject's personal values (ADR-0206
    /// decision 4).
    Subject {
        /// The subject.
        subject_id: SubjectId,
        /// When the event naming it was recorded.
        event_time: Timestamp,
    },
    /// The store answered a request to erase this subject (`data.subject.masked`,
    /// `data.subject.erasure_refused`).
    SubjectAnswered {
        /// The subject.
        subject_id: SubjectId,
        /// What the store did, as its wire token, or `None` where it did not say.
        answer: Option<String>,
        /// Whether a record is masked at the store. A refusal masks none, and neither does an answer
        /// that nothing was held.
        masked: bool,
        /// When the store answered, or masked the record.
        time: Timestamp,
    },
}

/// What an event does to the rows: nothing for any event but the two custom-data events and
/// `data.subject.masked`, and nothing for a payload that does not decode, as every fold skips one.
#[must_use]
pub fn fold_custom_data(event: &EventEnvelope<RawPayload>) -> Vec<CustomValueChange> {
    if event.event_type.known() == Some(EventType::DataSubjectMasked) {
        return event
            .data
            .decode::<DataSubjectMasked>()
            .map(|masked| {
                let nothing_held =
                    masked.outcome.as_ref().map(Open::known) == Some(SubjectErasure::NothingHeld);
                vec![CustomValueChange::SubjectAnswered {
                    subject_id: masked.subject_id,
                    answer: masked.outcome.map(|outcome| outcome.as_wire().to_owned()),
                    masked: !nothing_held,
                    time: masked.masked_time,
                }]
            })
            .unwrap_or_default();
    }
    if event.event_type.known() == Some(EventType::DataSubjectErasureRefused) {
        return event
            .data
            .decode::<DataSubjectErasureRefused>()
            .map(|refused| {
                vec![CustomValueChange::SubjectAnswered {
                    subject_id: refused.subject_id,
                    answer: Some(refused.reason.as_wire().to_owned()),
                    masked: false,
                    time: refused.refused_time,
                }]
            })
            .unwrap_or_default();
    }
    let (object, object_id, values, subject_id, package_version_id) = match event.event_type.known()
    {
        Some(EventType::DataCustomFieldSet) => {
            let Ok(set) = event.data.decode::<DataCustomFieldSet>() else {
                return Vec::new();
            };
            (
                CustomObject::Existing(set.object),
                set.object_id,
                set.values,
                set.subject_id,
                set.package_version_id,
            )
        }
        Some(EventType::DataCustomRecordChanged) => {
            let Ok(changed) = event.data.decode::<DataCustomRecordChanged>() else {
                return Vec::new();
            };
            (
                CustomObject::Record(changed.object_type_id),
                changed.custom_record_id.as_ulid(),
                changed.values,
                changed.subject_id,
                changed.package_version_id,
            )
        }
        _ => return Vec::new(),
    };
    let named = subject_id.map(|subject_id| CustomValueChange::Subject {
        subject_id,
        event_time: event.event_time,
    });
    values
        .into_iter()
        .map(|value| {
            if holds_nothing(&value) {
                CustomValueChange::Cleared {
                    object_id,
                    custom_field_id: value.custom_field_id,
                }
            } else {
                CustomValueChange::Set(CustomValueRow {
                    object: object.clone(),
                    object_id,
                    value,
                    subject_id,
                    package_version_id,
                    event_time: event.event_time,
                })
            }
        })
        .chain(named)
        .collect()
}

/// Whether a value names no value at all: a cleared one.
const fn holds_nothing(value: &CustomFieldValue) -> bool {
    value.integer.is_none()
        && value.boolean.is_none()
        && value.list_entry_id.is_none()
        && value.calendar_date.is_none()
        && value.quantity.is_none()
}

/// Where a store's custom values are kept, with the cursor of the last event folded into them.
///
/// The seam between the projection and the database, so the fold is tested without one.
pub trait CustomValueStore {
    /// Where the last event folded for the store stands, or `None` before the first.
    fn cursor(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> impl Future<Output = Result<Option<LogPosition>, PortError>> + Send;

    /// Applies `changes` in order and advances the store's cursor to `cursor`, together: either
    /// both land or neither, so an event is folded exactly once.
    fn apply(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        changes: &[CustomValueChange],
        cursor: LogPosition,
    ) -> impl Future<Output = Result<(), PortError>> + Send;
}

/// What one store's projection pass did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CustomPass {
    /// How many events it read.
    pub read: u64,
    /// Whether any was a `data.subject.masked`: the store confirmed an erasure, so the ids it
    /// confirmed can come off its `erasures` node.
    pub answered: bool,
}

/// Brings one store's custom values up to date with its log, a page at a time, in the order the events
/// arrived: the last value to arrive is the one kept (ADR-0349 decision 5).
///
/// # Errors
///
/// [`PortError`] if the log or the value store cannot be read or written. What was applied before
/// the failure stays applied, with its cursor, so the next pass resumes from there.
pub async fn project_custom_values<E, V>(
    events: &E,
    values: &V,
    tenant: TenantId,
    store_id: StoreId,
) -> Result<CustomPass, PortError>
where
    E: EventStore,
    V: CustomValueStore,
{
    let page = NonZeroU32::new(PROJECT_PAGE).unwrap_or(NonZeroU32::MIN);
    let page_len = usize::try_from(PROJECT_PAGE).unwrap_or(usize::MAX);
    let mut cursor = values.cursor(tenant, store_id).await?;
    let mut pass = CustomPass::default();
    loop {
        let batch = events.read_committed(store_id, cursor, page).await?;
        let Some(last) = batch.last().map(|event| event.position) else {
            break;
        };
        let changes: Vec<CustomValueChange> = batch
            .iter()
            .flat_map(|event| fold_custom_data(&event.envelope))
            .collect();
        values.apply(tenant, store_id, &changes, last).await?;
        pass.answered |= changes
            .iter()
            .any(|change| matches!(change, CustomValueChange::SubjectAnswered { .. }));
        pass.read = pass
            .read
            .saturating_add(u64::try_from(batch.len()).unwrap_or(u64::MAX));
        cursor = Some(last);
        if batch.len() < page_len {
            break;
        }
    }
    Ok(pass)
}

#[cfg(test)]
mod tests;
