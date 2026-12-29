// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The order-queue table over PostgreSQL (P7).
//!
//! The cloud's durable inbox of orders bound for a store's POS. Unlike a webhook — a cursor over the
//! event log that holds no backlog — a row here *is* a backlog item: a sales channel offers an order,
//! it is queued idempotently by `(tenant, store, sales_channel, external_reference)`, the store's
//! device pulls the pending orders, and the device reports each one's outcome back. This adapter keeps
//! only the SQL and returns plain types; `pos-cloud` implements its `OrderQueueStore` seam over this
//! type, converting rows to and from its own order and outcome shapes.
//!
//! The store→tenant directory ([`PostgresStoreDirectory`]) rides in the same module: a single read
//! that resolves which tenant a store belongs to, run as the trusted role across tenants — the same
//! posture as the webhook delivery task's fleet-wide load.

use deadpool_postgres::Pool;

use pos_ports::{PortError, PortName};
use pos_proto::{SalesChannel, WireEnum as _};

use crate::store::{pool_unavailable, unavailable};

/// A queued order's current standing — its handle, whether it has been reported, and the outcome once
/// it has. Returned by [`PostgresOrderQueue::enqueue`] and [`PostgresOrderQueue::outcome`].
#[derive(Clone, Debug)]
pub struct OrderQueueRow {
    /// The cloud's handle for the queued order (a ULID string).
    pub queued_id: String,
    /// `'pending'` until the device reports, then `'reported'`.
    pub status: String,
    /// The device's reported outcome, or `None` while the order is still pending.
    pub outcome: Option<serde_json::Value>,
}

/// One pending order for the device to act on — its handle and the order payload.
#[derive(Clone, Debug)]
pub struct PendingOrderRow {
    /// The cloud's handle for the queued order (a ULID string).
    pub queued_id: String,
    /// The order as the sales channel offered it.
    pub payload: serde_json::Value,
    /// The store was handed it before, and its time has passed since: the store makes nothing new of it
    /// (ADR-0348 decision 4).
    pub late: bool,
}

/// The refusal class of an order that expired before its store was handed it (ADR-0348 decision 5).
pub const EXPIRED: &str = "expired";

/// What an expired order's `outcome` holds: a refusal, in the shape the store reports one.
const EXPIRED_OUTCOME: &str = r#"{"outcome":"rejected","status":"expired","message":"the store was not handed the order in time"}"#;

/// The rows a pull or a read may expire: waiting, past their time, and never handed to the store. Every
/// writer tests these same facts under the row's lock, so a row is handed over or expired, never both.
const OVERDUE: &str = "status = 'pending' AND handed_at IS NULL AND expires_at < now()";

/// What every refusal of a vendor's order also writes: that its vendor is yet to be told (ADR-0377 decision 4).
const TELL_VENDOR: &str = "refusal_due_at = CASE WHEN vendor_id IS NOT NULL THEN now() END";

/// The order-queue store over a shared pool. Built by
/// [`PostgresStore::order_queue`](crate::PostgresStore::order_queue).
#[derive(Clone, Debug)]
pub struct PostgresOrderQueue {
    pool: Pool,
}

impl PostgresOrderQueue {
    pub(crate) fn new(pool: Pool) -> Self {
        Self { pool }
    }

    /// Queues an order idempotently and returns its current standing — the row just inserted, or the
    /// one already there when the `(tenant, store, sales_channel, external_reference)` key has been
    /// seen before. The pre-existing row wins; the incoming offer is discarded.
    ///
    /// An order with `expires_after_secs` is refused as [`EXPIRED`] once that long has passed and no pull
    /// has handed it to the store; `None` waits for ever. A guest's offer sent again opens an expired row
    /// afresh, since the store never saw it; for a vendor or a partner expired is final (ADR-0377 decision 6).
    ///
    /// The `$6::text::jsonb` cast pins the bound payload's inference to `text` before jsonb, the same
    /// reason the config-tree and rollup tables cast their bound documents.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached, or [`PortError::internal`] if the
    /// payload cannot be (de)serialised.
    pub async fn enqueue(
        &self,
        tenant_id: &str,
        store_id: &str,
        sales_channel: &str,
        external_reference: &str,
        queued_id: &str,
        payload: &serde_json::Value,
        expires_after_secs: Option<u32>,
    ) -> Result<OrderQueueRow, PortError> {
        let expires_after = expires_after_secs.map(i64::from);
        // A row overdue but not yet marked is marked first, so the insert below finds it expired.
        let _known = self
            .outcome(tenant_id, store_id, sales_channel, external_reference)
            .await?;
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let payload_json = serde_json::to_string(payload).map_err(encode)?;
        connection
            .execute(
                "INSERT INTO order_queue \
                 (tenant_id, store_id, sales_channel, external_reference, queued_id, payload, \
                  expires_at, vendor_id) \
                 VALUES ($1, $2, $3, $4, $5, $6::text::jsonb, \
                         now() + $7::bigint * interval '1 second', $6::text::jsonb ->> 'vendor_id') \
                 ON CONFLICT (tenant_id, store_id, sales_channel, external_reference) \
                 DO UPDATE SET status = 'pending', outcome = NULL, created_at = now(), \
                     payload = EXCLUDED.payload, expires_at = EXCLUDED.expires_at \
                 WHERE order_queue.status = 'reported' AND order_queue.handed_at IS NULL \
                 AND order_queue.outcome ->> 'status' = 'expired' \
                 AND order_queue.sales_channel = $8",
                &[
                    &tenant_id,
                    &store_id,
                    &sales_channel,
                    &external_reference,
                    &queued_id,
                    &payload_json,
                    &expires_after,
                    &SalesChannel::Qr.as_wire(),
                ],
            )
            .await
            .map_err(unavailable)?;
        let row = connection
            .query_one(
                "SELECT queued_id, status, outcome::text FROM order_queue \
                 WHERE tenant_id = $1 AND store_id = $2 AND sales_channel = $3 \
                 AND external_reference = $4",
                &[&tenant_id, &store_id, &sales_channel, &external_reference],
            )
            .await
            .map_err(unavailable)?;
        Ok(OrderQueueRow {
            queued_id: row.get(0),
            status: row.get(1),
            outcome: decode_opt(row.get(2))?,
        })
    }

    /// Loads a queued order's current standing by its full idempotency key, or `None` if the key has
    /// never been queued. An order found overdue is expired first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached, or [`PortError::internal`] if the
    /// stored outcome cannot be deserialised.
    pub async fn outcome(
        &self,
        tenant_id: &str,
        store_id: &str,
        sales_channel: &str,
        external_reference: &str,
    ) -> Result<Option<OrderQueueRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                &format!(
                    "SELECT queued_id, status, outcome::text, ({OVERDUE}) IS TRUE FROM order_queue \
                     WHERE tenant_id = $1 AND store_id = $2 AND sales_channel = $3 \
                     AND external_reference = $4"
                ),
                &[&tenant_id, &store_id, &sales_channel, &external_reference],
            )
            .await
            .map_err(unavailable)?;
        if let Some(row) = &row
            && row.get(3)
        {
            // Lost to a pull at this moment, the update changes nothing and the order is on its way.
            let queued_id: String = row.get(0);
            let expired = connection
                .execute(
                    &format!(
                        "UPDATE order_queue SET status = 'reported', outcome = $3::text::jsonb, \
                         payload = '{{}}'::jsonb, {TELL_VENDOR} \
                         WHERE tenant_id = $1 AND queued_id = $2 AND {OVERDUE}"
                    ),
                    &[&tenant_id, &queued_id, &EXPIRED_OUTCOME],
                )
                .await
                .map_err(unavailable)?;
            if expired > 0 {
                return Ok(Some(OrderQueueRow {
                    queued_id,
                    status: "reported".to_owned(),
                    outcome: Some(decode(EXPIRED_OUTCOME)?),
                }));
            }
        }
        match row {
            Some(row) => Ok(Some(OrderQueueRow {
                queued_id: row.get(0),
                status: row.get(1),
                outcome: decode_opt(row.get(2))?,
            })),
            None => Ok(None),
        }
    }

    /// The store's pending orders, oldest first, up to `limit` — each the device's handle and the
    /// order payload to act on. Each is marked handed over, and an overdue one is expired instead
    /// (ADR-0348 decision 3).
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached, or [`PortError::internal`] if a
    /// stored payload cannot be deserialised.
    pub async fn pull_pending(
        &self,
        tenant_id: &str,
        store_id: &str,
        limit: i64,
    ) -> Result<Vec<PendingOrderRow>, PortError> {
        let mut connection = self.pool.get().await.map_err(pool_unavailable)?;
        let transaction = connection.transaction().await.map_err(unavailable)?;
        transaction
            .execute(
                &format!(
                    "UPDATE order_queue SET status = 'reported', outcome = $3::text::jsonb, \
                         payload = '{{}}'::jsonb, {TELL_VENDOR} \
                     WHERE tenant_id = $1 AND store_id = $2 AND {OVERDUE}"
                ),
                &[&tenant_id, &store_id, &EXPIRED_OUTCOME],
            )
            .await
            .map_err(unavailable)?;
        // Locked in the pull's own order. A row a read expired while this waited for it is `reported` by
        // then, and the lock tests `status` again.
        let rows = transaction
            .query(
                "WITH handed AS ( \
                     SELECT queued_id FROM order_queue \
                     WHERE tenant_id = $1 AND store_id = $2 AND status = 'pending' \
                     ORDER BY created_at ASC LIMIT $3 FOR UPDATE \
                 ), marked AS ( \
                     UPDATE order_queue SET handed_at = COALESCE(handed_at, now()) \
                     WHERE tenant_id = $1 AND queued_id IN (SELECT queued_id FROM handed) \
                     RETURNING queued_id, payload, created_at, expires_at \
                 ) SELECT queued_id, payload::text, (expires_at < now()) IS TRUE FROM marked ORDER BY created_at ASC",
                &[&tenant_id, &store_id, &limit],
            )
            .await
            .map_err(unavailable)?;
        transaction.commit().await.map_err(unavailable)?;
        let mut orders = Vec::with_capacity(rows.len());
        for row in rows {
            orders.push(PendingOrderRow {
                queued_id: row.get(0),
                payload: decode(row.get(1))?,
                late: row.get(2),
            });
        }
        Ok(orders)
    }

    /// Expires up to `limit` overdue orders, across tenants and longest overdue first, and says how many: the
    /// ones nobody reads or pulls while their store is away (ADR-0377 decision 3). A row a pull or a read holds
    /// at this moment is left to it.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn expire_overdue(&self, limit: i64) -> Result<u64, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                &format!(
                    "WITH overdue AS ( \
                         SELECT tenant_id AS of_tenant, queued_id AS of_order FROM order_queue \
                         WHERE {OVERDUE} ORDER BY expires_at LIMIT $1 FOR UPDATE SKIP LOCKED \
                     ) UPDATE order_queue SET status = 'reported', outcome = $2::text::jsonb, \
                         payload = '{{}}'::jsonb, {TELL_VENDOR} \
                     FROM overdue WHERE tenant_id = of_tenant AND queued_id = of_order"
                ),
                &[&limit, &EXPIRED_OUTCOME],
            )
            .await
            .map_err(unavailable)
    }

    /// The reference `store_id` accepted as `order_id` on `sales_channel`, from the outcome it
    /// reported, or `None` when it reported no such order.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn reference_of_order(
        &self,
        tenant_id: &str,
        store_id: &str,
        sales_channel: &str,
        order_id: &str,
    ) -> Result<Option<String>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                "SELECT external_reference FROM order_queue \
                 WHERE tenant_id = $1 AND store_id = $2 AND status = 'reported' \
                 AND (outcome ->> 'order_id') = $3 AND sales_channel = $4 LIMIT 1",
                &[&tenant_id, &store_id, &order_id, &sales_channel],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.map(|row| row.get(0)))
    }

    /// Records the device's outcome for a pending order and marks it reported, returning whether a
    /// pending row matched — a second report for the same order finds nothing pending and returns
    /// `false`. The order's content goes with it: nothing reads it again (ADR-0367 decision 1).
    ///
    /// A store that answers [`EXPIRED`] holds no such order, so the row reads as one never handed over and
    /// a guest may send it again. A refusal of a vendor's order marks its vendor as yet to be told.
    ///
    /// The `$4::text::jsonb` cast pins the bound outcome's inference to `text` before jsonb, the same
    /// reason the config-tree and rollup tables cast their bound documents.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached, or [`PortError::internal`] if the
    /// outcome cannot be serialised.
    pub async fn record_outcome(
        &self,
        tenant_id: &str,
        store_id: &str,
        queued_id: &str,
        outcome: &serde_json::Value,
    ) -> Result<bool, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let outcome_json = serde_json::to_string(outcome).map_err(encode)?;
        let updated = connection
            .execute(
                "UPDATE order_queue SET status = 'reported', outcome = $4::text::jsonb, \
                     payload = '{}'::jsonb, \
                     handed_at = CASE WHEN $4::text::jsonb ->> 'status' = 'expired' \
                                      THEN NULL ELSE handed_at END, \
                     refusal_due_at = CASE WHEN vendor_id IS NOT NULL \
                                           AND $4::text::jsonb ->> 'outcome' = 'rejected' THEN now() END \
                 WHERE tenant_id = $1 AND store_id = $2 AND queued_id = $3 AND status = 'pending'",
                &[&tenant_id, &store_id, &queued_id, &outcome_json],
            )
            .await
            .map_err(unavailable)?;
        Ok(updated > 0)
    }
}

/// A refusal a delivery vendor has yet to be told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefusalDueRow {
    /// The tenant.
    pub tenant_id: String,
    /// The store.
    pub store_id: String,
    /// The vendor, the tenant's delivery connection.
    pub vendor_id: String,
    /// The order's reference, as the store would hold it. A sender chose it: never logged.
    pub external_reference: String,
    /// The cloud's handle for the queued order.
    pub queued_id: String,
    /// Whether the order expired, rather than being refused by the store server.
    pub expired: bool,
    /// How long ago the refusal was recorded, in seconds.
    pub age_secs: i64,
}

impl PostgresOrderQueue {
    /// Up to `limit` refusals recorded in the last `within_secs` that their vendor has yet to be told, across
    /// tenants and oldest first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn refusals_due(
        &self,
        within_secs: i64,
        limit: i64,
    ) -> Result<Vec<RefusalDueRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT tenant_id, store_id, vendor_id, external_reference, queued_id, \
                        (outcome ->> 'status' = 'expired') IS TRUE, \
                        floor(extract(epoch FROM now() - refusal_due_at))::bigint \
                 FROM order_queue \
                 WHERE refusal_due_at > now() - $1::bigint * interval '1 second' \
                 AND vendor_id IS NOT NULL ORDER BY refusal_due_at LIMIT $2",
                &[&within_secs, &limit],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| RefusalDueRow {
                tenant_id: row.get(0),
                store_id: row.get(1),
                vendor_id: row.get(2),
                external_reference: row.get(3),
                queued_id: row.get(4),
                expired: row.get(5),
                age_secs: row.get(6),
            })
            .collect())
    }

    /// Notes that the vendor of a refused order has been told. Twice is once.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn refusal_told(&self, tenant_id: &str, queued_id: &str) -> Result<(), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        connection
            .execute(
                "UPDATE order_queue SET refusal_due_at = NULL \
                 WHERE tenant_id = $1 AND queued_id = $2 AND refusal_due_at IS NOT NULL",
                &[&tenant_id, &queued_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(())
    }
}

/// What a sweep of the queue removed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrunedOrders {
    /// Orders the store had answered, or whose time had passed before the store was handed them.
    pub answered: u64,
    /// Orders that were still waiting: nobody served them.
    pub unserved: u64,
    /// The first hundred of those, by the cloud's own id for each.
    pub unserved_ids: Vec<String>,
}

/// One store whose waiting orders a sweep removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnservedOrdersRow {
    /// The tenant.
    pub tenant_id: String,
    /// The store.
    pub store_id: String,
    /// How many the last such sweep removed.
    pub orders: i64,
    /// When it did, in Unix milliseconds.
    pub last_ms: i64,
}

impl PostgresOrderQueue {
    /// Deletes every order queued before `cutoff_ms`, across tenants, and notes against its store each one
    /// that was still waiting (ADR-0367 decision 2).
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached; nothing is then deleted.
    pub async fn prune(&self, cutoff_ms: i64) -> Result<PrunedOrders, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_one(
                &format!(
                    "WITH gone AS ( \
                         DELETE FROM order_queue \
                         WHERE created_at < to_timestamp($1::bigint::double precision / 1000.0) \
                         RETURNING tenant_id, store_id, queued_id, \
                             (status = 'pending' AND ({OVERDUE}) IS NOT TRUE) AS unserved \
                     ), noted AS ( \
                         INSERT INTO unserved_orders (tenant_id, store_id, orders, last_time) \
                         SELECT tenant_id, store_id, count(*), now() FROM gone WHERE unserved \
                         GROUP BY tenant_id, store_id \
                         ON CONFLICT (tenant_id, store_id) \
                         DO UPDATE SET orders = EXCLUDED.orders, last_time = EXCLUDED.last_time \
                     ) SELECT count(*) FILTER (WHERE NOT unserved), count(*) FILTER (WHERE unserved), \
                           COALESCE((array_agg(queued_id ORDER BY queued_id) \
                               FILTER (WHERE unserved))[1:100], '{{}}') FROM gone"
                ),
                &[&cutoff_ms],
            )
            .await
            .map_err(unavailable)?;
        Ok(PrunedOrders {
            answered: u64::try_from(row.get::<_, i64>(0)).unwrap_or(0),
            unserved: u64::try_from(row.get::<_, i64>(1)).unwrap_or(0),
            unserved_ids: row.get(2),
        })
    }

    /// The stores whose waiting orders a sweep removed at or after `since_ms`, by tenant and store.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn unserved_since(&self, since_ms: i64) -> Result<Vec<UnservedOrdersRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT tenant_id, store_id, orders, \
                        floor(extract(epoch FROM last_time) * 1000)::bigint \
                 FROM unserved_orders \
                 WHERE last_time >= to_timestamp($1::bigint::double precision / 1000.0) \
                 ORDER BY tenant_id, store_id",
                &[&since_ms],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| UnservedOrdersRow {
                tenant_id: row.get(0),
                store_id: row.get(1),
                orders: row.get(2),
                last_ms: row.get(3),
            })
            .collect())
    }
}

/// One store's vendor and partner orders that expired, and the refusals no vendor took.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpiredOrdersRow {
    /// The tenant.
    pub tenant_id: String,
    /// The store.
    pub store_id: String,
    /// How many expired.
    pub expired: i64,
    /// How many refusals, of an expiry or by the store server, their vendor was never told of.
    pub untold: i64,
}

impl PostgresOrderQueue {
    /// The stores with a vendor's or partner's order that expired at or after `since_ms`, or a refusal
    /// recorded since then whose vendor is still not told `tried_secs` later (ADR-0377 decision 8), by tenant
    /// and store. A guest's order is not counted: the guest was told on the spot.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn expired_since(
        &self,
        since_ms: i64,
        tried_secs: i64,
    ) -> Result<Vec<ExpiredOrdersRow>, PortError> {
        const EXPIRED_THEN: &str = "outcome ->> 'status' = 'expired' \
             AND expires_at >= to_timestamp($1::bigint::double precision / 1000.0)";
        const UNTOLD: &str = "refusal_due_at >= to_timestamp($1::bigint::double precision / 1000.0) \
             AND refusal_due_at <= now() - $2::bigint * interval '1 second'";
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                &format!(
                    "SELECT tenant_id, store_id, count(*) FILTER (WHERE {EXPIRED_THEN}), \
                            count(*) FILTER (WHERE {UNTOLD}) \
                     FROM order_queue \
                     WHERE (({EXPIRED_THEN}) OR ({UNTOLD})) AND sales_channel <> $3 \
                     GROUP BY tenant_id, store_id ORDER BY tenant_id, store_id"
                ),
                &[&since_ms, &tried_secs, &SalesChannel::Qr.as_wire()],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| ExpiredOrdersRow {
                tenant_id: row.get(0),
                store_id: row.get(1),
                expired: row.get(2),
                untold: row.get(3),
            })
            .collect())
    }
}

/// The store→tenant directory over a shared pool. Built by
/// [`PostgresStore::store_directory`](crate::PostgresStore::store_directory).
#[derive(Clone, Debug)]
pub struct PostgresStoreDirectory {
    pool: Pool,
}

impl PostgresStoreDirectory {
    pub(crate) fn new(pool: Pool) -> Self {
        Self { pool }
    }

    /// Resolves which tenant a store belongs to, or `None` if the store has no config tree yet.
    ///
    /// Read as the trusted role, so it spans every tenant (RLS bypassed) — the caller is resolving a
    /// store it cannot yet name a tenant for, the same posture as the webhook delivery task's
    /// fleet-wide load.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn tenant_of(&self, store_id: &str) -> Result<Option<String>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                "SELECT tenant_id FROM config_trees WHERE store_id = $1 LIMIT 1",
                &[&store_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.map(|row| row.get(0)))
    }

    /// Resolves which tenant and brand own a store, from the **registry**, or `None` if no store by
    /// that id has been provisioned.
    ///
    /// The registry rather than `config_trees` (which [`Self::tenant_of`] reads): the console creates
    /// the `stores` row when a store is provisioned, before anything is ever published to it, so this
    /// answers for a box that has traded but never been configured. It also carries the brand, which
    /// the config tree does not. Archived stores are included — a reconciliation re-push of a closed
    /// store's history still has to be filed under its owner
    /// ([ADR-0101](../../../../docs/adr/0101-the-cloud-stamps-the-tenant.md)).
    ///
    /// Read as the trusted role, spanning every tenant: the caller is resolving a store it cannot yet
    /// name a tenant for, the same posture as the webhook delivery task's fleet-wide load.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn owner_of(
        &self,
        store_id: &str,
    ) -> Result<Option<(String, Option<String>)>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                "SELECT tenant_id, brand_id FROM stores WHERE store_id = $1 LIMIT 1",
                &[&store_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.map(|row| (row.get(0), row.get(1))))
    }
}

/// Parses a jsonb column read back as text into a [`serde_json::Value`].
fn decode(text: &str) -> Result<serde_json::Value, PortError> {
    serde_json::from_str(text).map_err(encode)
}

/// Parses a nullable jsonb column read back as text into an optional [`serde_json::Value`].
fn decode_opt(text: Option<String>) -> Result<Option<serde_json::Value>, PortError> {
    text.map(|text| decode(&text)).transpose()
}

/// Maps an order payload/outcome (de)serialisation failure to the port's internal status.
fn encode(error: serde_json::Error) -> PortError {
    PortError::internal(
        PortName::EventStore,
        "could not (de)serialise an order-queue payload",
    )
    .with_source(error)
}
