// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Business date, and the timezone arithmetic behind it.
//!
//! [ADR-0014](../../../docs/adr/0014-datetime-library.md) and `docs/pos-spec.md` §14.1. A store has
//! a day-cutoff hour (default 04:00 local), so a bill rung at 01:30 belongs to the *previous*
//! evening's [`BusinessDate`]. Getting this wrong — computing the trading day in the server's
//! timezone rather than the store's — is named in `docs/roadmap.md` P3 as *the* classic
//! revenue-skewing bug, so the derivation is one function with the timezone and cutoff as explicit
//! inputs and nothing implicit.
//!
//! # The algorithm, and the trap it avoids
//!
//! [`derive_business_date`] converts the instant to the store's civil wall-clock time first (the
//! safe direction — an instant always maps to exactly one civil time), then subtracts the cutoff as
//! **civil** arithmetic. It never constructs "today's 04:00 local" as an instant and compares,
//! because that local time does not exist on a spring-forward night and exists twice on a fall-back
//! night — the naive version has a latent bug two nights a year in any DST zone. Staying in civil
//! time means there is nothing to disambiguate.
//!
//! # The ambiguous direction, with one documented policy
//!
//! Daypart windows and shift boundaries run the *other* direction — a local civil time back to an
//! instant — which genuinely is ambiguous across a DST transition. [`resolve_local_time`] applies
//! the policy ADR-0014 fixes once, here, for everywhere: a civil time that a transition **skipped**
//! resolves forward, and one that occurs **twice** resolves to the earlier instant. That is
//! [`Disambiguation::Compatible`](jiff::tz::Disambiguation::Compatible), named explicitly at the
//! call site rather than defaulted.
//!
//! # `business_date` is computed once, at capture
//!
//! ADR-0014: the device stamps `business_date` on the event when it happens and it is never
//! recomputed downstream, because the store's timezone and cutoff are configuration and
//! configuration changes — recomputing later would silently rewrite history. This module is the
//! code that stamp runs through.

use jiff::tz::{Disambiguation, TimeZone};

use pos_proto::locale::{DateFormat, DateOrder};
use pos_proto::time::{BusinessDate, TimeError, Timestamp};

/// Why a clock value could not be produced. `Copy`, like the rest of pos-core's small errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ClockError {
    /// The IANA timezone name is not in the bundled database (a typo, or a name that predates the
    /// bundled tzdata). Config validation should have caught it, so reaching here is a bug upstream.
    UnknownTimeZone,
    /// A cutoff hour outside 0–23.
    CutoffHourOutOfRange {
        /// The rejected hour.
        hour: u8,
    },
    /// An instant or derived date fell outside the representable range. Unreachable for a valid
    /// [`Timestamp`], but the types are honest about it rather than panicking.
    OutOfRange,
}

impl core::fmt::Display for ClockError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::UnknownTimeZone => f.write_str("unknown IANA timezone name"),
            Self::CutoffHourOutOfRange { hour } => {
                write!(f, "cutoff hour {hour} is not in 0..=23")
            }
            Self::OutOfRange => f.write_str("instant or date outside the representable range"),
        }
    }
}

impl core::error::Error for ClockError {}

impl From<TimeError> for ClockError {
    fn from(_: TimeError) -> Self {
        Self::OutOfRange
    }
}

/// A store's timezone, resolved once from its IANA name against the bundled database.
///
/// Wraps `jiff`'s `TimeZone` so the dependency does not appear in this crate's public signatures
/// (ADR-0014 keeps `jiff` an implementation detail). Construct it when config loads; a bad name
/// fails there, not on every derivation.
#[derive(Debug, Clone)]
pub struct StoreTimeZone(TimeZone);

impl StoreTimeZone {
    /// The zone itself, for the schedules in this crate that read the wall clock.
    pub(crate) const fn zone(&self) -> &TimeZone {
        &self.0
    }

    /// UTC — the safe default when a store has set no timezone yet.
    #[must_use]
    pub fn utc() -> Self {
        Self(TimeZone::UTC)
    }

    /// Resolves an IANA name (for example `Asia/Ho_Chi_Minh`) against the bundled tzdb.
    ///
    /// # Errors
    ///
    /// [`ClockError::UnknownTimeZone`] if the name is not in the database.
    pub fn from_iana_name(name: &str) -> Result<Self, ClockError> {
        TimeZone::get(name)
            .map(Self)
            .map_err(|_| ClockError::UnknownTimeZone)
    }

    /// The resolved IANA name, when it has one (UTC and fixed offsets may not).
    #[must_use]
    pub fn iana_name(&self) -> Option<&str> {
        self.0.iana_name()
    }
}

/// The store's day-cutoff hour, 0–23. Default 04:00.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CutoffHour(u8);

impl CutoffHour {
    /// The specification's default cutoff, 04:00 local.
    pub const DEFAULT: Self = Self(4);

    /// Builds a cutoff hour.
    ///
    /// # Errors
    ///
    /// [`ClockError::CutoffHourOutOfRange`] if `hour` is not in 0–23.
    pub const fn new(hour: u8) -> Result<Self, ClockError> {
        if hour <= 23 {
            Ok(Self(hour))
        } else {
            Err(ClockError::CutoffHourOutOfRange { hour })
        }
    }

    /// The hour, 0–23.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}

impl Default for CutoffHour {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The trading day an instant belongs to, in the store's timezone with its cutoff applied.
///
/// This is the safe direction (instant → civil), so it needs no disambiguation. The cutoff is
/// subtracted as civil arithmetic per ADR-0014, so a fall-back day being 25 hours long is handled
/// without a special case.
///
/// # Errors
///
/// [`ClockError::OutOfRange`] if the instant or the derived date is outside the representable range
/// — unreachable for a valid [`Timestamp`], surfaced rather than panicked on.
pub fn derive_business_date(
    instant: Timestamp,
    zone: &StoreTimeZone,
    cutoff: CutoffHour,
) -> Result<BusinessDate, ClockError> {
    let jiff_instant = jiff::Timestamp::from_millisecond(instant.as_milliseconds_since_epoch())
        .map_err(|_| ClockError::OutOfRange)?;
    let civil = jiff_instant.to_zoned_datetime(zone.0.clone()).datetime();
    let shifted = civil
        .checked_sub(jiff::Span::new().hours(i64::from(cutoff.get())))
        .map_err(|_| ClockError::OutOfRange)?;
    let date = shifted.date();
    let month = u8::try_from(date.month()).map_err(|_| ClockError::OutOfRange)?;
    let day = u8::try_from(date.day()).map_err(|_| ClockError::OutOfRange)?;
    BusinessDate::from_ymd(date.year(), month, day).map_err(ClockError::from)
}

/// A wall-clock reading in a store's timezone, to the minute: what somebody in the shop reads off
/// the clock on the wall.
///
/// For paper and screens only. Anything that adds or compares stays on [`Timestamp`], which has no
/// daylight-saving gaps. `Display` writes `YYYY-MM-DD HH:MM`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    year: i16,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
}

impl LocalTime {
    /// The minutes since local midnight: 0 at 00:00, 1439 at 23:59 (ADR-0255).
    #[must_use]
    pub const fn minute_of_day(&self) -> u16 {
        // An hour is below 24 and a minute below 60, so this is at most 1439.
        (self.hour as u16) * 60 + self.minute as u16
    }

    /// The reading with its date as `format` writes it and a 24-hour clock: `28/12/2026 19:05`
    /// (ADR-0370).
    #[must_use]
    pub fn written(&self, format: &DateFormat) -> String {
        let (year, month, day) = (self.year, self.month, self.day);
        let separator = format.separator;
        let date = match format.date_order {
            DateOrder::DayMonthYear => {
                format!("{day:02}{separator}{month:02}{separator}{year:04}")
            }
            DateOrder::MonthDayYear => {
                format!("{month:02}{separator}{day:02}{separator}{year:04}")
            }
            DateOrder::Unspecified | DateOrder::YearMonthDay => {
                format!("{year:04}{separator}{month:02}{separator}{day:02}")
            }
        };
        format!("{date} {:02}:{:02}", self.hour, self.minute)
    }
}

impl core::fmt::Display for LocalTime {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "{:04}-{:02}-{:02} {:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute
        )
    }
}

/// The wall-clock time an instant reads in the store's timezone.
///
/// The safe direction (instant → civil), as in [`derive_business_date`]: an instant names exactly
/// one civil time, so nothing needs disambiguating. No cutoff is applied, because this is the clock
/// on the wall and not the trading day.
///
/// # Errors
///
/// [`ClockError::OutOfRange`] if the instant is outside the representable range — unreachable for a
/// valid [`Timestamp`], surfaced rather than panicked on.
pub fn local_time(instant: Timestamp, zone: &StoreTimeZone) -> Result<LocalTime, ClockError> {
    let jiff_instant = jiff::Timestamp::from_millisecond(instant.as_milliseconds_since_epoch())
        .map_err(|_| ClockError::OutOfRange)?;
    let civil = jiff_instant.to_zoned_datetime(zone.0.clone()).datetime();
    let part = |value: i8| u8::try_from(value).map_err(|_| ClockError::OutOfRange);
    Ok(LocalTime {
        year: civil.year(),
        month: part(civil.month())?,
        day: part(civil.day())?,
        hour: part(civil.hour())?,
        minute: part(civil.minute())?,
    })
}

/// The weekday and minute of the day an instant reads in the store's timezone: what a weekly window
/// asks of the clock (a campaign's schedule, a menu item's sale windows, ADR-0292 decision 3).
///
/// # Errors
///
/// [`ClockError::OutOfRange`] if the instant is outside the representable range — unreachable for a
/// valid [`Timestamp`], surfaced rather than panicked on.
pub fn schedule_time(
    instant: Timestamp,
    zone: &StoreTimeZone,
) -> Result<crate::campaign::LocalTime, ClockError> {
    use crate::campaign::Weekday;
    let jiff_instant = jiff::Timestamp::from_millisecond(instant.as_milliseconds_since_epoch())
        .map_err(|_| ClockError::OutOfRange)?;
    let civil = jiff_instant.to_zoned_datetime(zone.0.clone()).datetime();
    let weekday = match civil.weekday() {
        jiff::civil::Weekday::Monday => Weekday::Monday,
        jiff::civil::Weekday::Tuesday => Weekday::Tuesday,
        jiff::civil::Weekday::Wednesday => Weekday::Wednesday,
        jiff::civil::Weekday::Thursday => Weekday::Thursday,
        jiff::civil::Weekday::Friday => Weekday::Friday,
        jiff::civil::Weekday::Saturday => Weekday::Saturday,
        jiff::civil::Weekday::Sunday => Weekday::Sunday,
    };
    let minute = |value: i8| u16::try_from(value).map_err(|_| ClockError::OutOfRange);
    Ok(crate::campaign::LocalTime {
        weekday,
        minute_of_day: minute(civil.hour())? * 60 + minute(civil.minute())?,
    })
}

/// Resolves a local civil time (as its parts) to the instant it names in the store's timezone.
///
/// For daypart windows and shift boundaries — the ambiguous direction. Applies
/// [`Disambiguation::Compatible`], the one policy ADR-0014 fixes: a skipped time resolves forward, a
/// doubled one to the earlier instant.
///
/// # Errors
///
/// [`ClockError::OutOfRange`] if the parts are not a real civil time or the instant is outside the
/// representable range.
pub fn resolve_local_time(
    year: i16,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    zone: &StoreTimeZone,
) -> Result<Timestamp, ClockError> {
    let month = i8::try_from(month).map_err(|_| ClockError::OutOfRange)?;
    let day = i8::try_from(day).map_err(|_| ClockError::OutOfRange)?;
    let hour = i8::try_from(hour).map_err(|_| ClockError::OutOfRange)?;
    let minute = i8::try_from(minute).map_err(|_| ClockError::OutOfRange)?;
    let civil = jiff::civil::DateTime::new(year, month, day, hour, minute, 0, 0)
        .map_err(|_| ClockError::OutOfRange)?;
    let zoned = zone
        .0
        .to_ambiguous_zoned_datetime(civil)
        .disambiguate(Disambiguation::Compatible)
        .map_err(|_| ClockError::OutOfRange)?;
    Timestamp::from_milliseconds_since_epoch(zoned.timestamp().as_millisecond())
        .map_err(ClockError::from)
}

#[cfg(test)]
mod tests {
    use super::{
        ClockError, CutoffHour, DateFormat, DateOrder, StoreTimeZone, derive_business_date,
        local_time, resolve_local_time,
    };
    use pos_proto::time::Timestamp;

    /// Builds an instant from an RFC 3339 string, for readable fixtures.
    fn at(rfc3339: &str) -> Timestamp {
        rfc3339.parse().expect("valid RFC 3339 in a test fixture")
    }

    #[test]
    fn the_wall_clock_is_the_store_s_and_not_the_machine_s() {
        // A store PC keeps UTC; the person reading a printed page in Ho Chi Minh City is seven
        // hours ahead of it.
        let saigon = StoreTimeZone::from_iana_name("Asia/Ho_Chi_Minh").expect("a real zone");
        let reading = local_time(at("2026-09-24T05:40:59Z"), &saigon).expect("in range");
        assert_eq!(
            reading.to_string(),
            "2026-09-24 12:40",
            "to the minute, not rounded"
        );

        // Across midnight the date moves too, and no cutoff is applied: 01:30 is 01:30.
        let late = local_time(at("2026-09-23T18:30:00Z"), &saigon).expect("in range");
        assert_eq!(late.to_string(), "2026-09-24 01:30");
    }

    #[test]
    fn the_wall_clock_follows_daylight_saving() {
        let london = StoreTimeZone::from_iana_name("Europe/London").expect("a real zone");
        let summer = local_time(at("2026-07-01T11:05:00Z"), &london).expect("in range");
        let winter = local_time(at("2026-12-01T11:05:00Z"), &london).expect("in range");
        assert_eq!(summer.to_string(), "2026-07-01 12:05", "BST is UTC+1");
        assert_eq!(winter.to_string(), "2026-12-01 11:05", "GMT is UTC");
    }

    #[test]
    fn a_date_is_written_as_its_country_writes_it() {
        let saigon = StoreTimeZone::from_iana_name("Asia/Ho_Chi_Minh").expect("a real zone");
        let instant = "2026-12-28T12:05:00Z".parse().expect("an instant");
        let at = local_time(instant, &saigon).expect("a local time");
        for (date_order, separator, written) in [
            (DateOrder::DayMonthYear, '/', "28/12/2026 19:05"),
            (DateOrder::YearMonthDay, '/', "2026/12/28 19:05"),
            (DateOrder::MonthDayYear, '.', "12.28.2026 19:05"),
        ] {
            let format = DateFormat {
                date_order,
                separator,
                invoice_confirmed: false,
            };
            assert_eq!(at.written(&format), written);
        }
        assert_eq!(at.written(&DateFormat::ISO), at.to_string());
    }

    #[test]
    fn a_bad_timezone_name_is_rejected_at_construction() {
        assert!(matches!(
            StoreTimeZone::from_iana_name("Mars/Olympus_Mons"),
            Err(ClockError::UnknownTimeZone)
        ));
    }

    #[test]
    fn a_real_timezone_resolves() {
        let zone = StoreTimeZone::from_iana_name("Asia/Ho_Chi_Minh").expect("a real zone");
        assert_eq!(zone.iana_name(), Some("Asia/Ho_Chi_Minh"));
    }

    #[test]
    fn a_cutoff_hour_must_be_a_real_hour() {
        assert!(CutoffHour::new(0).is_ok());
        assert!(CutoffHour::new(23).is_ok());
        assert_eq!(
            CutoffHour::new(24),
            Err(ClockError::CutoffHourOutOfRange { hour: 24 })
        );
        assert_eq!(CutoffHour::DEFAULT.get(), 4);
    }

    #[test]
    fn a_bill_before_the_cutoff_belongs_to_the_previous_day() {
        // 01:30 in Ho Chi Minh (UTC+7) with the 04:00 cutoff → the previous evening's date.
        let zone = StoreTimeZone::from_iana_name("Asia/Ho_Chi_Minh").expect("zone");
        // 2026-08-19T01:30 +07:00 is 2026-08-18T18:30Z.
        let instant = at("2026-08-18T18:30:00Z");
        let date = derive_business_date(instant, &zone, CutoffHour::DEFAULT).expect("derives");
        assert_eq!(
            date.to_string(),
            "2026-08-18",
            "01:30 is still the 18th's trading day"
        );
    }

    #[test]
    fn a_bill_after_the_cutoff_belongs_to_the_same_day() {
        let zone = StoreTimeZone::from_iana_name("Asia/Ho_Chi_Minh").expect("zone");
        // 2026-08-19T09:00 +07:00 is 2026-08-19T02:00Z.
        let instant = at("2026-08-19T02:00:00Z");
        let date = derive_business_date(instant, &zone, CutoffHour::DEFAULT).expect("derives");
        assert_eq!(date.to_string(), "2026-08-19");
    }

    #[test]
    fn exactly_at_the_cutoff_is_the_new_day() {
        let zone = StoreTimeZone::from_iana_name("Asia/Ho_Chi_Minh").expect("zone");
        // 2026-08-19T04:00 +07:00 is 2026-08-18T21:00Z. Subtracting 4h civil lands on 00:00 the 19th.
        let instant = at("2026-08-18T21:00:00Z");
        let date = derive_business_date(instant, &zone, CutoffHour::DEFAULT).expect("derives");
        assert_eq!(
            date.to_string(),
            "2026-08-19",
            "the cutoff instant opens the new day"
        );
    }

    #[test]
    fn the_store_timezone_decides_the_day_not_the_servers() {
        // The same instant is a different business date in Honolulu than in Ho Chi Minh — this is
        // the revenue-skewing bug the store timezone exists to prevent.
        let instant = at("2026-08-19T02:00:00Z");
        let hcm = StoreTimeZone::from_iana_name("Asia/Ho_Chi_Minh").expect("zone");
        let hnl = StoreTimeZone::from_iana_name("Pacific/Honolulu").expect("zone");
        let in_hcm = derive_business_date(instant, &hcm, CutoffHour::DEFAULT).expect("derives");
        let in_hnl = derive_business_date(instant, &hnl, CutoffHour::DEFAULT).expect("derives");
        // 09:00 the 19th in HCM (UTC+7); 16:00 the *18th* in Honolulu (UTC-10).
        assert_eq!(in_hcm.to_string(), "2026-08-19");
        assert_eq!(in_hnl.to_string(), "2026-08-18");
    }

    #[test]
    fn a_skipped_local_time_resolves_forward() {
        // US spring-forward 2026: clocks jump 02:00 → 03:00 on 2026-03-08. 02:30 does not exist;
        // Compatible resolves it forward to 03:30 EDT (= 07:30Z).
        let zone = StoreTimeZone::from_iana_name("America/New_York").expect("zone");
        let instant = resolve_local_time(2026, 3, 8, 2, 30, &zone).expect("resolves forward");
        assert_eq!(instant.to_string(), "2026-03-08T07:30:00Z");
    }

    #[test]
    fn a_doubled_local_time_resolves_to_the_earlier_instant() {
        // US fall-back 2026: clocks fall 02:00 → 01:00 on 2026-11-01. 01:30 occurs twice;
        // Compatible resolves to the earlier one, still EDT (UTC-4) = 05:30Z, not EST 06:30Z.
        let zone = StoreTimeZone::from_iana_name("America/New_York").expect("zone");
        let instant = resolve_local_time(2026, 11, 1, 1, 30, &zone).expect("resolves earlier");
        assert_eq!(instant.to_string(), "2026-11-01T05:30:00Z");
    }

    #[test]
    fn a_schedule_reads_the_weekday_and_minute_on_the_stores_wall() {
        use crate::campaign::Weekday;
        let saigon = StoreTimeZone::from_iana_name("Asia/Ho_Chi_Minh").expect("zone");
        let tokyo = StoreTimeZone::from_iana_name("Asia/Tokyo").expect("zone");
        // Monday 21 December 2026, 07:30 in Saigon, is 09:30 the same Monday in Tokyo.
        let instant = resolve_local_time(2026, 12, 21, 7, 30, &saigon).expect("instant");
        let here = super::schedule_time(instant, &saigon).expect("time");
        assert_eq!(
            (here.weekday, here.minute_of_day),
            (Weekday::Monday, 7 * 60 + 30)
        );
        let there = super::schedule_time(instant, &tokyo).expect("time");
        assert_eq!(
            (there.weekday, there.minute_of_day),
            (Weekday::Monday, 9 * 60 + 30)
        );
        // 23:30 on Sunday in Saigon is already Monday in Tokyo.
        let late = resolve_local_time(2026, 12, 20, 23, 30, &saigon).expect("instant");
        assert_eq!(
            super::schedule_time(late, &saigon).expect("time").weekday,
            Weekday::Sunday
        );
        assert_eq!(
            super::schedule_time(late, &tokyo).expect("time").weekday,
            Weekday::Monday
        );
    }
}
