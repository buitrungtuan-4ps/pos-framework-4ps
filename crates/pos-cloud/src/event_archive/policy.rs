// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What a store's policy is, and whether a month has passed it
//! ([ADR-0308](../../../../docs/adr/0308-events-stay-hot-for-a-configured-time-then-a-month-is-archived.md)
//! decisions 2, 4 and 5). Pure: no database, no clock.

use store_postgres::{ArchiveMonth, RetentionPolicyRow};

/// A store's resolved values. `None` is "no row has a say", which means never.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Resolved {
    /// Months a business month stays in PostgreSQL after it ends.
    pub hot_months: Option<u32>,
    /// Months a month's archive is kept after it ends.
    pub keep_months: Option<u32>,
}

/// The values for a store of `tenant_id` in `country_code`: every row that applies counts, and the
/// longest value wins (decision 2). A row names its tenant, its country, both or neither. A store
/// with no published country is reached by no country row.
#[must_use]
pub fn resolve(
    rows: &[RetentionPolicyRow],
    tenant_id: &str,
    country_code: Option<&str>,
) -> Resolved {
    let applies = |row: &&RetentionPolicyRow| {
        row.tenant_id
            .as_deref()
            .is_none_or(|tenant| tenant == tenant_id)
            && match row.country_code.as_deref() {
                None => true,
                Some(country) => country_code == Some(country),
            }
    };
    let longest = |value: fn(&RetentionPolicyRow) -> Option<i32>| {
        rows.iter()
            .filter(applies)
            .filter_map(|row| value(row).and_then(|months| u32::try_from(months).ok()))
            .max()
    };
    Resolved {
        hot_months: longest(|row| row.hot_months),
        keep_months: longest(|row| row.archive_keep_months),
    }
}

/// Days since 1970-01-01 of a civil date (proleptic Gregorian).
#[must_use]
pub fn days_from_civil(year: i64, month: u8, day: u8) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month = i64::from(month);
    let day_of_year =
        (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The civil date of a day count since 1970-01-01, as `(year, month, day)`.
#[must_use]
pub fn civil_from_days(days: i64) -> (i64, u8, u8) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (
        year,
        u8::try_from(month).unwrap_or(1),
        u8::try_from(day).unwrap_or(1),
    )
}

/// A month as a count of months since year 0, so months add and compare as integers.
#[must_use]
pub fn month_index(month: ArchiveMonth) -> i64 {
    i64::from(month.year()) * 12 + i64::from(month.month()) - 1
}

/// The month at `index`, where it is one [`ArchiveMonth`] accepts.
#[must_use]
pub fn month_at(index: i64) -> Option<ArchiveMonth> {
    let year = u16::try_from(index.div_euclid(12)).ok()?;
    let month = u8::try_from(index.rem_euclid(12) + 1).ok()?;
    ArchiveMonth::new(year, month).ok()
}

/// Days since 1970-01-01 of the first day of the month at `index`.
#[must_use]
pub fn first_day_of(index: i64) -> i64 {
    let month = u8::try_from(index.rem_euclid(12) + 1).unwrap_or(1);
    days_from_civil(index.div_euclid(12), month, 1)
}

/// Whether `month` may leave PostgreSQL for a store, on day `today`: its `hot_months` have passed
/// since the month ended, and so has the store's own edge log window, so a store never re-sends an
/// archived event (decision 4). No `hot_months` is never.
#[must_use]
pub fn may_archive(
    month: ArchiveMonth,
    resolved: Resolved,
    edge_log_days: u32,
    today: i64,
) -> bool {
    let Some(hot) = resolved.hot_months else {
        return false;
    };
    let after = month_index(month) + 1;
    today >= first_day_of(after + i64::from(hot))
        && today >= first_day_of(after) + i64::from(edge_log_days)
}

/// Whether `month`'s archive may be deleted for a store on day `today`: its keep period has passed
/// since the month ended. No keep period is never (decision 5).
#[must_use]
pub fn may_delete(month: ArchiveMonth, resolved: Resolved, today: i64) -> bool {
    resolved
        .keep_months
        .is_some_and(|keep| today >= first_day_of(month_index(month) + 1 + i64::from(keep)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(
        tenant: Option<&str>,
        country: Option<&str>,
        hot: Option<i32>,
        keep: Option<i32>,
    ) -> RetentionPolicyRow {
        RetentionPolicyRow {
            tenant_id: tenant.map(str::to_owned),
            country_code: country.map(str::to_owned),
            hot_months: hot,
            archive_keep_months: keep,
            updated_time_ms: 0,
            updated_by: "operator".to_owned(),
        }
    }

    fn month(year: u16, month: u8) -> ArchiveMonth {
        ArchiveMonth::new(year, month).expect("a month")
    }

    #[test]
    fn with_no_row_nothing_is_archived_or_deleted() {
        let resolved = resolve(&[], "t", Some("VN"));
        assert_eq!(resolved, Resolved::default());
        let far_future = days_from_civil(2100, 1, 1);
        assert!(!may_archive(month(2020, 1), resolved, 30, far_future));
        assert!(!may_delete(month(2020, 1), resolved, far_future));
    }

    #[test]
    fn the_longest_applicable_value_wins_and_a_narrow_scope_never_shortens() {
        let rows = [
            row(None, None, Some(12), None),
            row(None, Some("VN"), Some(24), Some(120)),
            row(Some("t"), None, Some(6), Some(240)),
            row(Some("t"), Some("JP"), Some(60), None),
            row(Some("other"), None, Some(99), Some(999)),
        ];
        assert_eq!(
            resolve(&rows, "t", Some("VN")),
            Resolved {
                hot_months: Some(24),
                keep_months: Some(240)
            },
            "the tenant's 6 cannot shorten Vietnam's 24; its 240 lengthens Vietnam's 120"
        );
        assert_eq!(
            resolve(&rows, "t", Some("JP")),
            Resolved {
                hot_months: Some(60),
                keep_months: Some(240)
            }
        );
        assert_eq!(
            resolve(&rows, "t", None),
            Resolved {
                hot_months: Some(12),
                keep_months: Some(240)
            },
            "a store with no published country is reached by no country row"
        );
        assert_eq!(
            resolve(&rows, "new", Some("IN")),
            Resolved {
                hot_months: Some(12),
                keep_months: None
            },
            "a value nobody set stays unset: the archive is kept forever"
        );
    }

    #[test]
    fn dates_round_trip() {
        for (year, month, day) in [(1970, 1, 1), (2000, 2, 29), (2026, 12, 25), (2400, 3, 1)] {
            let days = days_from_civil(year, month, day);
            assert_eq!(civil_from_days(days), (year, month, day));
        }
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2026, 12, 25), 20_812);
        assert_eq!(
            month_at(month_index(month(2026, 12)) + 1),
            Some(month(2027, 1))
        );
    }

    #[test]
    fn a_month_leaves_once_its_hot_months_and_the_edge_window_have_passed() {
        let hot_one = Resolved {
            hot_months: Some(1),
            keep_months: None,
        };
        let january = month(2031, 1);
        // Ends 2031-02-01; one hot month runs to 2031-03-01.
        assert!(!may_archive(
            january,
            hot_one,
            30,
            days_from_civil(2031, 2, 28)
        ));
        assert!(may_archive(
            january,
            hot_one,
            28,
            days_from_civil(2031, 3, 1)
        ));
        // An edge that keeps 90 days holds the month back to 2031-05-02.
        assert!(!may_archive(
            january,
            hot_one,
            90,
            days_from_civil(2031, 5, 1)
        ));
        assert!(may_archive(
            january,
            hot_one,
            90,
            days_from_civil(2031, 5, 2)
        ));
    }

    #[test]
    fn an_archive_is_deleted_only_after_its_keep_period() {
        let keep = Resolved {
            hot_months: Some(1),
            keep_months: Some(120),
        };
        let january = month(2031, 1);
        assert!(!may_delete(january, keep, days_from_civil(2041, 1, 31)));
        assert!(may_delete(january, keep, days_from_civil(2041, 2, 1)));
    }
}
