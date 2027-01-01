// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The e-invoice overdue alert
//! ([ADR-0241](../../../../docs/adr/0241-the-cloud-submits-each-issued-invoice-from-the-log-and-keeps-its-state.md)
//! decision 4).
//!
//! One alert per store while any of its invoices is not with the provider and its deadline is
//! within the warning window or past. The deadline is the end of the day after the invoice's date,
//! on the store's own calendar
//! ([ADR-0391](../../../../docs/adr/0391-an-invoice-is-dated-by-the-stores-clock-and-the-new-years-symbol-is-there-before-the-year.md)
//! decision 2), and the window is six hours: both the recommended reading, **to be confirmed by legal or
//! the accountant**. A rejected invoice counts, because it too is not with the provider.

use std::collections::BTreeMap;

use pos_core::business_date::{StoreTimeZone, resolve_local_time};
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;
use serde_json::json;
use store_postgres::OverdueStore;

use super::model::{AlertKind, FiringAlert};
use crate::einvoice::corrections::{StoreEInvoice, utc_date};
use crate::einvoice::feed::SubmissionStore;
use crate::einvoice::store_date::{local_date, written};

/// How long before its deadline an unsubmitted invoice alerts, in milliseconds.
pub const WARNING_WINDOW_MS: i64 = 6 * 60 * 60 * 1_000;

const DAY_MS: i64 = 24 * 60 * 60 * 1_000;

/// How far ahead of UTC the first zone on Earth to reach a date is: 14 hours.
const FURTHEST_ZONE_MS: i64 = 14 * 60 * 60 * 1_000;

/// The deadline of an invoice dated `issued_on` (`YYYY-MM-DD`): the end of the next day in `zone`.
#[must_use]
pub fn deadline_ms(issued_on: &str, zone: &StoreTimeZone) -> Option<i64> {
    let mut parts = issued_on.split('-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok()?;
    let day = parts.next()?.parse().ok()?;
    let midnight = resolve_local_time(year, month, day, 0, 0, zone).ok()?;
    // Two days on, as dates and not as hours, because a day a clock changes on is not 24 hours long.
    let noon_after_next = midnight
        .as_milliseconds_since_epoch()
        .checked_add(2 * DAY_MS + DAY_MS / 2)?;
    let after_next = local_date(at(noon_after_next)?, zone)?;
    resolve_local_time(
        after_next.year(),
        after_next.month(),
        after_next.day(),
        0,
        0,
        zone,
    )
    .ok()
    .map(Timestamp::as_milliseconds_since_epoch)
}

/// The newest invoice date whose deadline is at or before `by_ms` in `zone`: [`deadline_ms`], turned
/// round. `None` for an instant outside the calendar.
#[must_use]
pub fn due_by(by_ms: i64, zone: &StoreTimeZone) -> Option<String> {
    let today = local_date(at(by_ms)?, zone)?;
    let noon = resolve_local_time(today.year(), today.month(), today.day(), 12, 0, zone).ok()?;
    let two_days_before = noon.as_milliseconds_since_epoch().checked_sub(2 * DAY_MS)?;
    local_date(at(two_days_before)?, zone).map(written)
}

fn at(millis: i64) -> Option<Timestamp> {
    Timestamp::from_milliseconds_since_epoch(millis).ok()
}

/// The alert of one store of `tenant` with invoices near or past their deadline.
fn overdue_alert(tenant: TenantId, store: &OverdueStore, zone: &StoreTimeZone) -> FiringAlert {
    FiringAlert::new(
        AlertKind::EInvoiceOverdue,
        Some(tenant),
        store.store_id.clone(),
        format!(
            "{} e-invoice(s) not with the provider near or past their deadline",
            store.near
        ),
        json!({
            "store_id": store.store_id,
            "invoices": store.near,
            "past_deadline": store.past,
            "earliest_deadline_ms": deadline_ms(&store.earliest_issued_on, zone),
        }),
    )
}

/// The overdue alerts for `tenants`, read from `submissions`, each store on the calendar `places` gives it.
/// A tenant whose submissions cannot be read is logged and skipped.
pub async fn einvoice_alerts(
    submissions: Option<&dyn SubmissionStore>,
    places: Option<&dyn StoreEInvoice>,
    tenants: &[TenantId],
    now_ms: i64,
) -> Vec<FiringAlert> {
    let Some(submissions) = submissions else {
        return Vec::new();
    };
    let mut firing = Vec::new();
    for &tenant in tenants {
        match tenant_alerts(submissions, places, tenant, now_ms).await {
            Ok(alerts) => firing.extend(alerts),
            Err(error) => {
                tracing::warn!(%tenant, %error, "could not read the e-invoice submissions; their alert is not evaluated this pass");
            }
        }
    }
    firing
}

/// The submissions are asked by date, and a date falls due at a different moment in each zone. So the
/// first read takes every store that could be near anywhere on Earth, which is few, and each of those is
/// then judged by its own dates. Stores sharing dates share the read: at one moment there are at most
/// three dates in the world.
async fn tenant_alerts(
    submissions: &dyn SubmissionStore,
    places: Option<&dyn StoreEInvoice>,
    tenant: TenantId,
    now_ms: i64,
) -> Result<Vec<FiringAlert>, String> {
    let window_ends = now_ms.saturating_add(WARNING_WINDOW_MS);
    let anywhere = utc_date(
        window_ends
            .saturating_add(FURTHEST_ZONE_MS)
            .saturating_sub(2 * DAY_MS),
    );
    let mut read: BTreeMap<(String, String), Vec<OverdueStore>> = BTreeMap::new();
    let mut firing = Vec::new();
    for candidate in submissions
        .overdue(tenant, anywhere.clone(), anywhere)
        .await?
    {
        let zone = store_zone(places, tenant, &candidate.store_id).await;
        let (Some(near), Some(past)) = (due_by(window_ends, &zone), due_by(now_ms, &zone)) else {
            continue;
        };
        let dates = (near, past);
        if !read.contains_key(&dates) {
            let stores = submissions
                .overdue(tenant, dates.0.clone(), dates.1.clone())
                .await?;
            read.insert(dates.clone(), stores);
        }
        firing.extend(
            read.get(&dates)
                .into_iter()
                .flatten()
                .filter(|store| store.store_id == candidate.store_id)
                .map(|store| overdue_alert(tenant, store, &zone)),
        );
    }
    Ok(firing)
}

/// The store's published zone. UTC where it cannot be read: the alert must still be raised, and a store
/// that issues invoices has one published.
async fn store_zone(
    places: Option<&dyn StoreEInvoice>,
    tenant: TenantId,
    store_id: &str,
) -> StoreTimeZone {
    let (Some(places), Ok(store)) = (places, store_id.parse::<Ulid>()) else {
        return StoreTimeZone::utc();
    };
    match places.read(tenant, StoreId::new(store)).await {
        Ok((_, place)) => place.zone.unwrap_or_else(StoreTimeZone::utc),
        Err(error) => {
            tracing::warn!(%tenant, store_id, %error, "could not read a store's timezone; its overdue e-invoices are judged in UTC this pass");
            StoreTimeZone::utc()
        }
    }
}

#[cfg(test)]
mod tests {
    use pos_core::business_date::StoreTimeZone;
    use pos_proto::einvoice::PublishedEInvoice;
    use pos_proto::ids::{StoreId, TenantId};
    use pos_proto::ulid::Ulid;
    use store_postgres::SubmissionRow;

    use super::{DAY_MS, FiringAlert, WARNING_WINDOW_MS, deadline_ms, due_by, einvoice_alerts};
    use crate::einvoice::corrections::StoreEInvoice;
    use crate::einvoice::feed::{FeedFuture, InMemorySubmissions, SubmissionStore as _};
    use crate::einvoice::store_date::StorePlace;

    fn tenant() -> TenantId {
        TenantId::new(Ulid::from_u128(1))
    }

    fn row(store: &str, issued_on: &str, state: &str) -> SubmissionRow {
        SubmissionRow {
            tenant_id: tenant().to_string(),
            invoice_id: format!("{store}{issued_on}{state}"),
            store_id: store.to_owned(),
            bill_id: "b".to_owned(),
            invoice_number: format!("{store}{issued_on}{state}"),
            kind: "ORIGINAL".to_owned(),
            issued_on: issued_on.to_owned(),
            total_minor: 100,
            currency: "VND".to_owned(),
            buyer_subject_id: None,
            connection_id: None,
            corrects_invoice_number: None,
            state: state.to_owned(),
            failed_attempts: 0,
            next_attempt_ms: 0,
            authority_reference: None,
            refusal: None,
            recorded_at_ms: 0,
            updated_at_ms: 0,
        }
    }

    fn zone(name: &str) -> StoreTimeZone {
        StoreTimeZone::from_iana_name(name).expect("a zone")
    }

    /// The stores' places: each named store in Vietnam, but for one in Japan.
    #[derive(Debug)]
    struct Places;

    impl StoreEInvoice for Places {
        fn read(
            &self,
            _tenant: TenantId,
            store: StoreId,
        ) -> FeedFuture<'_, (PublishedEInvoice, StorePlace)> {
            let zone = if store.to_string() == store_id(2) {
                zone("Asia/Tokyo")
            } else {
                zone("Asia/Ho_Chi_Minh")
            };
            let place = StorePlace {
                country: None,
                zone: Some(zone),
            };
            Box::pin(async move { Ok((PublishedEInvoice::default(), place)) })
        }
    }

    fn store_id(n: u128) -> String {
        Ulid::from_u128(n).to_string()
    }

    #[test]
    fn the_deadline_is_the_end_of_the_next_day_where_the_store_is() {
        // 2026-11-27T00:00 in Vietnam is seven hours before it in UTC, 1_795_737_600_000.
        let deadline = deadline_ms("2026-11-25", &zone("Asia/Ho_Chi_Minh"));
        assert_eq!(deadline, Some(1_795_737_600_000 - 7 * 3_600_000));
        assert_eq!(
            deadline_ms("2026-11-25", &StoreTimeZone::utc()),
            Some(1_795_737_600_000)
        );
        assert_eq!(deadline_ms("not a date", &StoreTimeZone::utc()), None);
        // A day of 23 hours is still one day: clocks go forward in New York on 14 March 2027.
        let spring = zone("America/New_York");
        let end = deadline_ms("2027-03-13", &spring).expect("a deadline");
        assert_eq!(due_by(end, &spring).as_deref(), Some("2027-03-13"));
        assert_eq!(due_by(end - 1, &spring).as_deref(), Some("2027-03-12"));
    }

    #[test]
    fn the_newest_date_due_by_a_time_is_the_deadline_turned_round() {
        for name in ["Asia/Ho_Chi_Minh", "Asia/Tokyo", "Asia/Kolkata", "UTC"] {
            let zone = zone(name);
            let deadline = deadline_ms("2026-11-25", &zone).expect("a date");
            let due = |ms| due_by(ms, &zone);
            assert_eq!(due(deadline).as_deref(), Some("2026-11-25"), "{name}");
            assert_eq!(due(deadline - 1).as_deref(), Some("2026-11-24"), "{name}");
            assert_eq!(due(deadline + DAY_MS - 1).as_deref(), Some("2026-11-25"));
        }
    }

    #[tokio::test]
    async fn a_store_alerts_inside_its_own_window_and_a_submitted_invoice_never_does() {
        let submissions = InMemorySubmissions::default();
        let (vietnam, japan, sent) = (store_id(1), store_id(2), store_id(3));
        for row in [
            row(&vietnam, "2026-11-25", "PENDING"),
            row(&vietnam, "2026-11-25", "REJECTED"),
            row(&japan, "2026-11-25", "PENDING"),
            row(&sent, "2026-11-25", "SUBMITTED"),
        ] {
            submissions.record(row).await.expect("records");
        }
        let tenants = [tenant()];
        let at = |now_ms| einvoice_alerts(Some(&submissions), Some(&Places), &tenants, now_ms);
        let deadline = |name| deadline_ms("2026-11-25", &zone(name)).expect("a date");
        let (hanoi, tokyo) = (deadline("Asia/Ho_Chi_Minh"), deadline("Asia/Tokyo"));
        assert_eq!(hanoi - tokyo, 2 * 3_600_000, "Tokyo's day ends first");

        assert!(at(tokyo - WARNING_WINDOW_MS - 1).await.is_empty());
        let first = at(hanoi - WARNING_WINDOW_MS - 1).await;
        assert_eq!(first.len(), 1, "only Japan's window is open");
        assert_eq!(first[0].dedup_key, japan);

        let near = at(hanoi - 1).await;
        let of = |alerts: &[FiringAlert], store: &str| {
            let found = alerts.iter().find(|alert| alert.dedup_key == store);
            found.expect("an alert").detail.clone()
        };
        assert_eq!(of(&near, &vietnam)["invoices"], 2);
        assert_eq!(of(&near, &vietnam)["past_deadline"], 0);
        assert_eq!(of(&near, &japan)["past_deadline"], 1);
        let past = at(hanoi).await;
        assert_eq!(of(&past, &vietnam)["past_deadline"], 2);
        assert_eq!(of(&past, &vietnam)["earliest_deadline_ms"], hanoi);
        assert_eq!(past.len(), 2, "the submitted one never alerts");
    }
}
