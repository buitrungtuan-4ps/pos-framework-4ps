// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! How a country writes a date on paper
//! ([ADR-0370](../../../../docs/adr/0370-a-country-says-how-a-date-is-written.md)): the country pack's
//! value, and the published form a store reads it back from.

use serde::{Deserialize, Serialize};

use crate::wire_enum;
use crate::wire_enum::Open;

wire_enum! {
    /// The order a date's parts are written in (ADR-0370).
    DateOrder, prefix = "DATE_ORDER";
    /// The year first: `2026-12-28`.
    YearMonthDay = "YMD",
    /// The day first: `28/12/2026`.
    DayMonthYear = "DMY",
    /// The month first: `12/28/2026`.
    MonthDayYear = "MDY",
}

/// How a country writes a date, in the Gregorian calendar with two digits for the day and the month
/// and four for the year ([ADR-0370](../../../../docs/adr/0370-a-country-says-how-a-date-is-written.md)).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub struct DateFormat {
    /// The order of the day, the month and the year.
    #[serde(with = "known_date_order")]
    #[cfg_attr(feature = "openapi", schema(value_type = Open<DateOrder>))]
    pub date_order: DateOrder,
    /// Between them: one of [`DateFormat::SEPARATORS`].
    pub separator: char,
    /// Whether the country's accountant has confirmed the form for a tax invoice. Until then a
    /// receipt and its copy keep `YYYY-MM-DD`, and other paper uses this form (decision 6).
    pub invoice_confirmed: bool,
}

/// [`DateFormat::date_order`] on the wire: its token.
mod known_date_order {
    use super::{DateOrder, Open};
    use serde::{Deserialize as _, Deserializer, Serialize as _, Serializer};

    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde hands a field by reference"
    )]
    pub(super) fn serialize<S: Serializer>(
        order: &DateOrder,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        Open::from_known(*order).serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<DateOrder, D::Error> {
        Open::<DateOrder>::deserialize(deserializer).map(|order| order.known())
    }
}

impl DateFormat {
    /// The characters that may stand between a date's parts.
    pub const SEPARATORS: [char; 3] = ['/', '-', '.'];

    /// `YYYY-MM-DD`, which every date on paper was before a country said otherwise.
    pub const ISO: Self = Self {
        date_order: DateOrder::YearMonthDay,
        separator: '-',
        invoice_confirmed: false,
    };

    /// The form a receipt and its copy, which may be tax invoices, are dated in.
    #[must_use]
    pub const fn for_invoice(self) -> Self {
        if self.invoice_confirmed {
            self
        } else {
            Self::ISO
        }
    }
}

impl Default for DateFormat {
    fn default() -> Self {
        Self::ISO
    }
}

/// A published date format, in the permissive shape the rest of [`PublishedLocale`](super::PublishedLocale) uses.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PublishedDateFormat {
    /// The order of the day, the month and the year, as [`DateFormat::date_order`].
    #[serde(default)]
    pub date_order: Open<DateOrder>,
    /// Between them, as [`DateFormat::separator`].
    #[serde(default)]
    pub separator: String,
    /// Whether a tax invoice may be written so, as [`DateFormat::invoice_confirmed`].
    #[serde(default)]
    pub invoice_confirmed: bool,
}

impl PublishedDateFormat {
    /// The domain form, or `None` when the publish does not describe one: an order this release does
    /// not know, or a separator that is not one of [`DateFormat::SEPARATORS`].
    #[must_use]
    pub fn validate(&self) -> Option<DateFormat> {
        let date_order = match self.date_order.known() {
            DateOrder::Unspecified => return None,
            known @ (DateOrder::YearMonthDay
            | DateOrder::DayMonthYear
            | DateOrder::MonthDayYear) => known,
        };
        let separator = DateFormat::SEPARATORS
            .into_iter()
            .find(|allowed| self.separator == allowed.to_string())?;
        Some(DateFormat {
            date_order,
            separator,
            invoice_confirmed: self.invoice_confirmed,
        })
    }
}
