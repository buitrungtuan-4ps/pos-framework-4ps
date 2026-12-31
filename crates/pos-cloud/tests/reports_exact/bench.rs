// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! One store with a log and a rollup in a real PostgreSQL, and a second way into the database for what no
//! route does.

use core::num::NonZeroU32;

use pos_cloud_reports::dashboard::check::{Checked, check_day};
use pos_cloud_reports::dashboard::projection::RollupError;
use pos_cloud_reports::dashboard::rows::pass::{PassSettings, project_rows};
use pos_contract_tests::fixtures;
use pos_ports::event_store::EventStore as _;
use pos_ports::{Transactional as _, TxContext as _};
use pos_proto::BusinessDate;
use pos_proto::envelope::{EventEnvelope, EventTypeRef, RawPayload};
use pos_proto::events::EventType;
use pos_proto::ids::{EventId, StoreId, TenantId};
use pos_proto::ulid::Ulid;
use serde_json::json;
use store_postgres::{DayToCheck, PostgresStore};
use tokio_postgres::NoTls;

pub(crate) type Event = EventEnvelope<RawPayload>;

/// 2026-11-02T10:00:00Z, the instant inside the first id.
const BASE_MS: u64 = 1_793_613_600_000;
/// What every bill comes to.
pub(crate) const TOTAL: i64 = 100_000;

pub(crate) struct Bench {
    pub(crate) pg: PostgresStore,
    raw: tokio_postgres::Client,
    pub(crate) tenant: TenantId,
    pub(crate) store: StoreId,
    /// The year of the business dates, so that a test can take a month of its own out of the log.
    pub(crate) year: i16,
}

/// A day's date, events, bills and what they came to.
pub(crate) type Figures = (String, i64, i64, i64);

pub(crate) fn day(day: u8, events: i64, bills: i64) -> Figures {
    (format!("2026-11-{day:02}"), events, bills, bills * TOTAL)
}

impl Bench {
    pub(crate) async fn new() -> Self {
        let url = std::env::var("DATABASE_URL").expect("DATABASE_URL names the test database");
        let pg = PostgresStore::connect(&url).expect("connect");
        let (raw, connection) = tokio_postgres::connect(&url, NoTls).await.expect("connect");
        tokio::spawn(connection);
        // Tests of one file start together, and one of them builds the schema.
        raw.batch_execute("SELECT pg_advisory_lock(384)")
            .await
            .expect("lock");
        pg.migrate().await.expect("migrate");
        raw.batch_execute("SELECT pg_advisory_unlock(384)")
            .await
            .expect("unlock");
        let mut entropy = [0_u8; 16];
        getrandom::fill(&mut entropy).expect("OS entropy");
        let seed = u128::from_be_bytes(entropy);
        Self {
            pg,
            raw,
            tenant: TenantId::new(Ulid::from_u128(seed)),
            store: StoreId::new(Ulid::from_u128(seed ^ 1)),
            year: 2026,
        }
    }

    /// The `n`th event of `day` November 2026.
    fn event(&self, day: u8, n: u64, kind: EventType, data: &serde_json::Value) -> Event {
        let mut event = fixtures::activations(self.store, 1, 1).remove(0);
        let at = BASE_MS + u64::from(day - 2) * 86_400_000 + n;
        // The store's own bits, so two tests never make one id.
        event.event_id = EventId::new(Ulid::from_parts(at, self.store.as_ulid().to_u128()));
        event.tenant_id = self.tenant;
        event.business_date = BusinessDate::from_ymd(self.year, 11, day).expect("a date");
        event.event_type = EventTypeRef::from_known(kind);
        event.data = RawPayload::encode(data).expect("encode");
        event
    }

    fn bill_id(n: u64) -> String {
        Ulid::from_u128(u128::from(n) + 1).to_string()
    }

    /// Bill `n` settles.
    pub(crate) fn settle(&self, day: u8, n: u64) -> Event {
        let money = |minor: i64| json!({ "currency_code": "VND", "amount_minor": minor });
        let data = json!({
            "bill_id": Self::bill_id(n), "receipt_number": n + 1, "subtotal": money(TOTAL),
            "reduction_total": money(0), "service_charge": money(0), "tax_total": money(0),
            "rounding_adjustment": money(0), "total_due": money(TOTAL), "fee_lines": [],
            "tax_lines": [],
        });
        self.event(day, n, EventType::BillingBillSettled, &data)
    }

    /// Bill `bill` is voided.
    pub(crate) fn void(&self, day: u8, n: u64, bill: u64) -> Event {
        let data = json!({
            "bill_id": Self::bill_id(bill), "reason_code_id": Self::bill_id(77),
        });
        self.event(day, n, EventType::BillingBillVoided, &data)
    }

    pub(crate) async fn send(&self, events: &[Event]) {
        let mut tx = self.pg.begin().await.expect("begin");
        self.pg.append(&mut tx, events).await.expect("append");
        tx.commit().await.expect("commit");
    }

    /// Takes `events` out of the log, as a loss would.
    pub(crate) async fn lose(&self, events: &[Event]) {
        let ids: Vec<String> = events
            .iter()
            .map(|event| event.event_id.to_string())
            .collect();
        let gone = self
            .raw
            .execute("DELETE FROM events WHERE event_id = ANY($1)", &[&ids])
            .await
            .expect("delete");
        assert_eq!(usize::try_from(gone).expect("small"), events.len());
    }

    pub(crate) async fn run(&self, sql: &str) {
        self.raw
            .batch_execute(sql)
            .await
            .expect("the statement runs");
    }

    /// One projector pass: the events counted and the ones left out.
    pub(crate) async fn pass(&self, page: u32) -> Result<(u64, u64), RollupError> {
        let settings = PassSettings {
            page: NonZeroU32::new(page).expect("a page"),
            kept_days: Some(7),
        };
        let key = (self.tenant, self.store);
        project_rows(&self.pg, &self.pg.rollups(), key, &settings)
            .await
            .map(|report| (report.folded, report.repeated))
    }

    pub(crate) async fn reset(&self) {
        let done = self.pg.rollups().reset(self.tenant, self.store).await;
        assert!(done.expect("reset"));
    }

    /// The store's day `day`, as the check is given it.
    pub(crate) async fn check(&self, day: u8) -> Checked {
        let day = DayToCheck {
            tenant: self.tenant,
            store: self.store,
            business_date: format!("{:04}-11-{day:02}", self.year),
        };
        check_day(&self.pg.rollups(), &day, 7, 1_000)
            .await
            .expect("a check")
    }

    /// The store's days that are due on `today`.
    pub(crate) async fn due(&self, today: &str) -> Vec<String> {
        let rollups = self.pg.rollups();
        let due = rollups.days_to_check(today, false, 1_000_000).await;
        due.expect("the days")
            .into_iter()
            .filter(|day| day.store == self.store)
            .map(|day| day.business_date)
            .collect()
    }

    /// How many rows hold the store's counted ids.
    pub(crate) async fn id_rows(&self) -> i64 {
        self.raw
            .query_one(
                "SELECT count(*) FROM rollup_folded WHERE store_id = $1",
                &[&self.store.to_string()],
            )
            .await
            .expect("count")
            .get(0)
    }

    pub(crate) async fn figures(&self) -> Vec<Figures> {
        self.raw
            .query(
                "SELECT business_date::text, (activity->>'total_events')::bigint, \
                    COALESCE((revenue->>'bills')::bigint, 0), COALESCE((revenue->>'net')::bigint, 0) \
                 FROM rollup_days WHERE store_id = $1 ORDER BY business_date",
                &[&self.store.to_string()],
            )
            .await
            .expect("figures")
            .iter()
            .map(|row| (row.get(0), row.get(1), row.get(2), row.get(3)))
            .collect()
    }
}
