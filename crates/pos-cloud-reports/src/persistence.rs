// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The rollup store over PostgreSQL: the one-blob table, read once to migrate a store, and the
//! rows by day and by bill every pass reads and writes (ADR-0305).

use std::collections::BTreeMap;

use store_postgres::{
    PostgresRollups, RollupDayColumn, RollupDayText, RollupKeptText, RollupRowsWrite,
    RollupWriteError,
};

use pos_ports::event_store::LogPosition;
use pos_proto::ids::{EventId, StoreId, TenantId};

use crate::dashboard::projection::{RollupError, RollupStore, StoredRollups};
use crate::dashboard::rollup::RollupWindow;
use crate::dashboard::rows::store::{DayColumn, HeadCursor, KeptRows, RowChanges, Select};
use crate::dashboard::rows::{BillRow, DayRow, OrderRow, RollupHead, order_business_date};

impl RollupStore for PostgresRollups {
    async fn load(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> Result<StoredRollups, RollupError> {
        match self
            .load_state(tenant, store_id)
            .await
            .map_err(|error| RollupError::store(error.to_string()))?
        {
            Some(json) => serde_json::from_str(&json).map_err(|error| {
                RollupError::store(format!("decoding the stored rollup state failed: {error}"))
            }),
            // A store with no row yet reads as an empty, cursor-less rollup — the same default the
            // projector starts from, so a first read and a first projection agree.
            None => Ok(StoredRollups::default()),
        }
    }

    async fn save(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        rollups: &StoredRollups,
    ) -> Result<(), RollupError> {
        let json = serde_json::to_string(rollups).map_err(|error| {
            RollupError::store(format!("encoding the rollup state failed: {error}"))
        })?;
        self.save_state(tenant, store_id, &json)
            .await
            .map_err(|error| RollupError::store(error.to_string()))
    }

    async fn head_cursor(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> Result<HeadCursor, RollupError> {
        let cursor = PostgresRollups::head_cursor(self, tenant, store_id)
            .await
            .map_err(store_error)?;
        match cursor {
            None => Ok(HeadCursor::NoRows),
            Some(cursor) => Ok(HeadCursor::At(cursor.as_deref().map(event_id).transpose()?)),
        }
    }

    async fn load_head(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> Result<RollupHead, RollupError> {
        match PostgresRollups::load_head(self, tenant, store_id)
            .await
            .map_err(store_error)?
        {
            Some((_, head)) => decode(&head),
            None => Ok(RollupHead::default()),
        }
    }

    async fn load_kept(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        select: Select<'_>,
    ) -> Result<KeptRows, RollupError> {
        let keys: Option<Vec<(String, String)>> = match select {
            Select::Keys(ids) => Some(
                ids.iter()
                    .flat_map(|id| {
                        [
                            (BILL.to_owned(), id.clone()),
                            (ORDER.to_owned(), id.clone()),
                        ]
                    })
                    .collect(),
            ),
            Select::All => None,
        };
        let rows = PostgresRollups::load_kept(self, tenant, store_id, keys.as_deref())
            .await
            .map_err(store_error)?;
        let (mut bills, mut orders) = (BTreeMap::new(), BTreeMap::new());
        for row in rows {
            if row.kind == BILL {
                bills.insert(row.kept_id, decode(&row.value)?);
            } else {
                orders.insert(row.kept_id, decode(&row.value)?);
            }
        }
        Ok((bills, orders))
    }

    async fn load_days(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        select: Select<'_>,
    ) -> Result<BTreeMap<String, DayRow>, RollupError> {
        let dates: Option<Vec<String>> = match select {
            Select::Keys(dates) => Some(dates.iter().cloned().collect()),
            Select::All => None,
        };
        let rows = PostgresRollups::load_days(self, tenant, store_id, dates.as_deref())
            .await
            .map_err(store_error)?;
        rows.into_iter()
            .map(|row| Ok((row.business_date.clone(), day_row(&row)?)))
            .collect()
    }

    async fn write_rows(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        changes: &RowChanges,
    ) -> Result<(), RollupError> {
        let write = rows_write(changes)?;
        PostgresRollups::write_rows(self, tenant, store_id, &write)
            .await
            .map_err(|error| match error {
                RollupWriteError::Conflict(reason) => RollupError::Conflict(reason.to_owned()),
                RollupWriteError::Port(error) => store_error(error),
            })
    }

    async fn read_days(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        column: DayColumn,
        window: &RollupWindow,
    ) -> Result<Vec<(String, DayRow)>, RollupError> {
        let (from, to, limit) = window.bounds();
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = PostgresRollups::read_days(
            self,
            tenant,
            store_id,
            day_column(column),
            (from, to),
            limit,
        )
        .await
        .map_err(store_error)?;
        rows.into_iter()
            .map(|(date, json)| {
                let mut day = DayRow::default();
                match column {
                    DayColumn::Activity => day.activity = Some(decode(&json)?),
                    DayColumn::Revenue => day.revenue = Some(decode(&json)?),
                    DayColumn::Cash => day.cash = Some(decode(&json)?),
                    DayColumn::Vendors => day.vendors = Some(decode(&json)?),
                }
                Ok((date, day))
            })
            .collect()
    }

    async fn newest_day(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        column: DayColumn,
    ) -> Result<Option<String>, RollupError> {
        PostgresRollups::newest_day(self, tenant, store_id, day_column(column))
            .await
            .map_err(store_error)
    }

    async fn reset(&self, tenant: TenantId, store_id: StoreId) -> Result<(), RollupError> {
        if PostgresRollups::reset(self, tenant, store_id)
            .await
            .map_err(store_error)?
        {
            Ok(())
        } else {
            Err(RollupError::MonthOutOfLog)
        }
    }

    async fn prune_kept(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        keep_days: u32,
    ) -> Result<u64, RollupError> {
        PostgresRollups::prune_kept(self, tenant, store_id, keep_days)
            .await
            .map_err(store_error)
    }
}

/// `rollup_kept.kind` of a settled bill.
const BILL: &str = "BILL";
/// `rollup_kept.kind` of an order's lines.
const ORDER: &str = "ORDER";

#[expect(
    clippy::needless_pass_by_value,
    reason = "used as a `map_err` function"
)]
fn store_error(error: pos_ports::PortError) -> RollupError {
    RollupError::store(error.to_string())
}

fn event_id(text: &str) -> Result<EventId, RollupError> {
    text.parse()
        .map_err(|_| RollupError::store("a stored rollup cursor is not an event id"))
}

fn decode<T: serde::de::DeserializeOwned>(json: &str) -> Result<T, RollupError> {
    serde_json::from_str(json).map_err(|error| {
        RollupError::store(format!("decoding a stored rollup row failed: {error}"))
    })
}

fn encode<T: serde::Serialize>(value: &T) -> Result<String, RollupError> {
    serde_json::to_string(value)
        .map_err(|error| RollupError::store(format!("encoding a rollup row failed: {error}")))
}

fn encode_opt<T: serde::Serialize>(value: Option<&T>) -> Result<Option<String>, RollupError> {
    value.map(encode).transpose()
}

const fn day_column(column: DayColumn) -> RollupDayColumn {
    match column {
        DayColumn::Activity => RollupDayColumn::Activity,
        DayColumn::Revenue => RollupDayColumn::Revenue,
        DayColumn::Cash => RollupDayColumn::Cash,
        DayColumn::Vendors => RollupDayColumn::Vendors,
    }
}

fn day_row(row: &RollupDayText) -> Result<DayRow, RollupError> {
    Ok(DayRow {
        activity: row.activity.as_deref().map(decode).transpose()?,
        revenue: row.revenue.as_deref().map(decode).transpose()?,
        cash: row.cash.as_deref().map(decode).transpose()?,
        vendors: row.vendors.as_deref().map(decode).transpose()?,
    })
}

fn day_text(date: &str, day: &DayRow) -> Result<RollupDayText, RollupError> {
    Ok(RollupDayText {
        business_date: date.to_owned(),
        activity: encode_opt(day.activity.as_ref())?,
        revenue: encode_opt(day.revenue.as_ref())?,
        cash: encode_opt(day.cash.as_ref())?,
        vendors: encode_opt(day.vendors.as_ref())?,
    })
}

/// One pass's changes as the tables' write. A day the pass let go is written with no figures; a
/// kept row is dated by its newest day, or the pass's where it has none (an order with no line).
fn rows_write(changes: &RowChanges) -> Result<RollupRowsWrite, RollupError> {
    let days = |rows: &BTreeMap<String, DayRow>| {
        rows.iter()
            .map(|(date, day)| day_text(date, day))
            .collect::<Result<Vec<_>, _>>()
    };
    let newest = changes.newest_date.as_str();
    let bill = |(id, row): (&String, &BillRow)| {
        Ok::<_, RollupError>(kept_text(
            BILL,
            id,
            row.business_date().unwrap_or(newest),
            encode(row)?,
        ))
    };
    let order = |(id, row): (&String, &OrderRow)| {
        Ok::<_, RollupError>(kept_text(
            ORDER,
            id,
            order_business_date(row).unwrap_or(newest),
            encode(row)?,
        ))
    };
    let mut days_updated = days(&changes.days.updated)?;
    days_updated.extend(changes.days.deleted.iter().map(|date| RollupDayText {
        business_date: date.clone(),
        ..RollupDayText::default()
    }));
    let mut kept_inserted: Vec<_> = changes
        .bills
        .inserted
        .iter()
        .map(bill)
        .collect::<Result<_, _>>()?;
    kept_inserted.extend(
        changes
            .orders
            .inserted
            .iter()
            .map(order)
            .collect::<Result<Vec<_>, _>>()?,
    );
    let mut kept_updated: Vec<_> = changes
        .bills
        .updated
        .iter()
        .map(bill)
        .collect::<Result<_, _>>()?;
    kept_updated.extend(
        changes
            .orders
            .updated
            .iter()
            .map(order)
            .collect::<Result<Vec<_>, _>>()?,
    );
    let deleted = |kind: &str, ids: &std::collections::BTreeSet<String>| {
        ids.iter()
            .map(|id| (kind.to_owned(), id.clone()))
            .collect::<Vec<_>>()
    };
    let mut kept_deleted = deleted(BILL, &changes.bills.deleted);
    kept_deleted.extend(deleted(ORDER, &changes.orders.deleted));
    Ok(RollupRowsWrite {
        loaded_cursor: match changes.loaded_cursor {
            HeadCursor::NoRows => None,
            HeadCursor::At(cursor) => Some(cursor.map(|id| id.to_string())),
        },
        cursor: changes.cursor.map(|id| id.to_string()),
        head: encode(&changes.head)?,
        days_inserted: days(&changes.days.inserted)?,
        days_updated,
        kept_inserted,
        kept_updated,
        kept_deleted,
    })
}

fn kept_text(kind: &str, id: &str, date: &str, value: String) -> RollupKeptText {
    RollupKeptText {
        kind: kind.to_owned(),
        kept_id: id.to_owned(),
        business_date: date.to_owned(),
        value,
    }
}

impl crate::custom_data::CustomValueStore for store_postgres::PostgresCustomValues {
    async fn cursor(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> Result<Option<LogPosition>, pos_ports::PortError> {
        self.cursor(tenant, store_id).await
    }

    async fn apply(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        changes: &[crate::custom_data::CustomValueChange],
        cursor: LogPosition,
    ) -> Result<(), pos_ports::PortError> {
        let writes = changes
            .iter()
            .map(custom_value_write)
            .collect::<Result<Vec<_>, _>>()?;
        self.apply(tenant, store_id, &writes, cursor).await
    }
}

/// One change as the table's write: a row's value as the event's JSON, its object as its kind's
/// token or its object type's id.
fn custom_value_write(
    change: &crate::custom_data::CustomValueChange,
) -> Result<store_postgres::CustomValueWrite, pos_ports::PortError> {
    use crate::custom_data::{CustomObject, CustomValueChange};
    use pos_proto::wire_enum::WireEnum;

    Ok(match change {
        CustomValueChange::Set(row) => {
            let (object, object_type_id) = match &row.object {
                CustomObject::Existing(kind) => (Some(kind.known().as_wire().to_owned()), None),
                CustomObject::Record(object_type) => (None, Some(object_type.to_string())),
            };
            store_postgres::CustomValueWrite::Upsert {
                object_id: row.object_id.to_string(),
                custom_field_id: row.value.custom_field_id.to_string(),
                object,
                object_type_id,
                value_json: serde_json::to_string(&row.value).map_err(|_| {
                    pos_ports::PortError::internal(
                        pos_ports::PortName::EventStore,
                        "a custom value could not be encoded",
                    )
                })?,
                subject_id: row.subject_id.map(|subject| subject.to_string()),
                package_version_id: row.package_version_id.to_string(),
                update_time_ms: row.event_time.as_milliseconds_since_epoch(),
            }
        }
        CustomValueChange::Cleared {
            object_id,
            custom_field_id,
        } => store_postgres::CustomValueWrite::Delete {
            object_id: object_id.to_string(),
            custom_field_id: custom_field_id.to_string(),
        },
        CustomValueChange::Subject {
            subject_id,
            event_time,
        } => store_postgres::CustomValueWrite::Subject {
            subject_id: subject_id.to_string(),
            first_time_ms: event_time.as_milliseconds_since_epoch(),
        },
        CustomValueChange::SubjectMasked {
            subject_id,
            masked_time,
        } => store_postgres::CustomValueWrite::SubjectMasked {
            subject_id: subject_id.to_string(),
            masked_time_ms: masked_time.as_milliseconds_since_epoch(),
        },
    })
}

impl crate::custom_data::CustomValueSummary for store_postgres::PostgresCustomValues {
    async fn summary(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        query: &crate::custom_data::SummaryQuery,
        limit: usize,
    ) -> Result<Vec<crate::custom_data::ValueCount>, pos_ports::PortError> {
        use crate::custom_data::{FilterValue, SummaryObject, ValueCount};
        use pos_proto::wire_enum::WireEnum;

        let (object, object_type_id) = match query.object {
            SummaryObject::Existing(kind) => (Some(kind.as_wire().to_owned()), None),
            SummaryObject::Record(object_type) => (None, Some(object_type.to_string())),
        };
        let (filter_field_id, filter_json) = match query.filter {
            Some((field, value)) => {
                let json = match value {
                    FilterValue::ListEntry(entry) => serde_json::json!({ "list_entry_id": entry }),
                    FilterValue::Boolean(flag) => serde_json::json!({ "boolean": flag }),
                    FilterValue::Integer(number) => serde_json::json!({ "integer": number }),
                };
                (Some(field.to_string()), Some(json.to_string()))
            }
            None => (None, None),
        };
        let scope = store_postgres::SummaryScope {
            custom_field_id: query.custom_field_id.to_string(),
            object,
            object_type_id,
            filter_field_id,
            filter_json,
        };
        let rows = self
            .summary(
                tenant,
                store_id,
                &scope,
                i64::try_from(limit).unwrap_or(i64::MAX),
            )
            .await?;
        rows.into_iter()
            .map(|(value, count)| {
                Ok(ValueCount {
                    value: serde_json::from_str(&value).map_err(|_| {
                        pos_ports::PortError::internal(
                            pos_ports::PortName::EventStore,
                            "a projected custom value could not be decoded",
                        )
                    })?,
                    objects: u64::try_from(count).unwrap_or(0),
                })
            })
            .collect()
    }
}
