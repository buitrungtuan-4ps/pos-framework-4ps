// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The date of an invoice is the store's own
//! ([ADR-0391](../../../../docs/adr/0391-an-invoice-is-dated-by-the-stores-clock-and-the-new-years-symbol-is-there-before-the-year.md)
//! decisions 1 and 2): what the cloud dates, and the year of every symbol it allocates, is read in the
//! timezone published for the store, never in UTC, which is a day behind Vietnam until 07:00.

use pos_core::business_date::{CutoffHour, StoreTimeZone, derive_business_date};
use pos_proto::locale::CountryCode;
use pos_proto::time::{CalendarDate, Timestamp};

use crate::config_tree::ConfigTreeState;

/// Where a store is, as its `locale` node says: whose rule its invoices follow, and whose day it is.
#[derive(Debug, Clone, Default)]
pub struct StorePlace {
    /// The published country.
    pub country: Option<CountryCode>,
    /// The published timezone, or `None` where none that can be read is published.
    pub zone: Option<StoreTimeZone>,
}

/// The place `tree` publishes.
#[must_use]
pub fn store_place(tree: &ConfigTreeState) -> StorePlace {
    let zone = tree
        .effective()
        .pointer("/locale/timezone")
        .and_then(serde_json::Value::as_str)
        .and_then(|name| StoreTimeZone::from_iana_name(name).ok());
    StorePlace {
        country: crate::http::locale_node::published_country(tree),
        zone,
    }
}

/// The calendar date at `now` in `zone`: midnight to midnight, whatever hour the store's trading day
/// ends. `None` for an instant outside the calendar, which no clock gives.
#[must_use]
pub fn local_date(now: Timestamp, zone: &StoreTimeZone) -> Option<CalendarDate> {
    let civil = derive_business_date(now, zone, CutoffHour::new(0).ok()?).ok()?;
    CalendarDate::from_ymd(civil.year(), civil.month(), civil.day()).ok()
}

/// `date` as the submissions keep it, `YYYY-MM-DD`.
#[must_use]
pub fn written(date: CalendarDate) -> String {
    format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())
}

#[cfg(test)]
mod tests {
    use super::{local_date, written};
    use pos_core::business_date::StoreTimeZone;
    use pos_proto::time::Timestamp;

    #[test]
    fn a_date_changes_at_the_stores_own_midnight() {
        let at = |millis: i64, zone: &str| {
            let now = Timestamp::from_milliseconds_since_epoch(millis).expect("an instant");
            let zone = StoreTimeZone::from_iana_name(zone).expect("a zone");
            written(local_date(now, &zone).expect("a date"))
        };
        // 2027-01-01T00:00 in each country, as Unix milliseconds: UTC less its offset.
        let utc_new_year = 1_798_761_600_000_i64;
        for (zone, minutes_ahead) in [
            ("Asia/Ho_Chi_Minh", 420),
            ("Asia/Tokyo", 540),
            ("Asia/Kolkata", 330),
        ] {
            let midnight = utc_new_year - minutes_ahead * 60_000;
            assert_eq!(at(midnight - 1, zone), "2026-12-31", "{zone}");
            assert_eq!(at(midnight, zone), "2027-01-01", "{zone}");
        }
    }
}
