// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The checks of a chain's pending changes over PostgreSQL
//! ([ADR-0382](../../../../docs/adr/0382-pending-changes-for-a-whole-scope-are-checked-and-applied-by-one-job-in-the-cloud.md)).
//!
//! A check is a row of `releases` whose kind is `CHANGES`. `release_stores` holds the stores it covers,
//! each with when it was checked, so a check goes on where it was after a restart. What it found is a row
//! of `scheduled_publishes` for each node that differs at a store: a digest and a field count, and never
//! the value. Those rows are `CHECKED`, which the activator's reads of `PENDING` rows never return.

use deadpool_postgres::Pool;

use pos_ports::PortError;

use crate::store::{pool_unavailable, unavailable};

/// A check to start.
#[derive(Clone, Debug)]
pub struct NewChangeCheckRow<'a> {
    /// The row id (a ULID string).
    pub id: &'a str,
    /// The tenant id (a ULID string).
    pub tenant_id: &'a str,
    /// The brand it was asked for, if any.
    pub brand_id: Option<&'a str>,
    /// The country it was asked for, if any.
    pub country_code: Option<&'a str>,
    /// The store group it was asked for, if any.
    pub group_id: Option<&'a str>,
    /// The one store it was asked for, if any.
    pub store_id: Option<&'a str>,
    /// The nodes it covers.
    pub nodes: &'a [String],
    /// The stores it covers, as the scope stood when it started.
    pub stores: &'a [String],
    /// The admin who started it.
    pub created_by: &'a str,
}

/// A stored check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeCheckRow {
    /// The row id.
    pub id: String,
    /// The tenant id.
    pub tenant_id: String,
    /// The status token.
    pub status: String,
    /// The brand it was asked for, if any.
    pub brand_id: Option<String>,
    /// The country it was asked for, if any.
    pub country_code: Option<String>,
    /// The store group it was asked for, if any.
    pub group_id: Option<String>,
    /// The one store it was asked for, if any.
    pub store_id: Option<String>,
    /// The nodes it covers.
    pub nodes: Vec<String>,
    /// The admin who started it.
    pub created_by: String,
    /// When it started, Unix milliseconds.
    pub created_at_ms: i64,
    /// When it last changed state, Unix milliseconds.
    pub updated_at_ms: i64,
}

/// A store a check has not reached yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UncheckedStoreRow {
    /// The store id.
    pub store_id: String,
    /// Whether the registry holds it as active now.
    pub active: bool,
}

/// What a check found at one store for one node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundChangeRow {
    /// The row id (a ULID string).
    pub id: String,
    /// The node.
    pub node: String,
    /// The digest of the compiled value and how many fields it changes, or `None` when refused.
    pub change: Option<(String, i32)>,
    /// Why the node's publish would refuse it, or `None`.
    pub refusal: Option<String>,
}

/// How far a check has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CheckProgressRow {
    /// The stores it covers.
    pub stores: i64,
    /// The stores checked so far.
    pub checked: i64,
    /// The stores it could not check as a whole.
    pub refused: i64,
    /// The stores where at least one node differs.
    pub changed: i64,
}

/// What a check found for one node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeCountRow {
    /// The node.
    pub node: String,
    /// The stores where it differs.
    pub changed: i64,
    /// The stores where its publish would refuse it.
    pub refused: i64,
}

/// One store under a node, or one a check could not check as a whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedStoreRow {
    /// The store id.
    pub store_id: String,
    /// How many fields the node changes there, or `None` when refused.
    pub fields: Option<i32>,
    /// Why it is refused, or `None`.
    pub refusal: Option<String>,
}

/// The change checks over a shared pool. Built by
/// [`PostgresStore::change_checks`](crate::PostgresStore::change_checks).
#[derive(Clone, Debug)]
pub struct PostgresChangeChecks {
    pool: Pool,
}

const COLUMNS: &str = "id, tenant_id, status, target_brand_id, target_group_id, target_store_id, \
     checked_nodes, created_by, (extract(epoch from created_at) * 1000)::bigint, \
     (extract(epoch from updated_at) * 1000)::bigint, target_country_code";

fn row_from(row: &tokio_postgres::Row) -> ChangeCheckRow {
    ChangeCheckRow {
        id: row.get(0),
        tenant_id: row.get(1),
        status: row.get(2),
        brand_id: row.get(3),
        group_id: row.get(4),
        store_id: row.get(5),
        nodes: row.get::<_, Option<Vec<String>>>(6).unwrap_or_default(),
        created_by: row.get(7),
        created_at_ms: row.get(8),
        updated_at_ms: row.get(9),
        country_code: row.get(10),
    }
}

impl PostgresChangeChecks {
    pub(crate) fn new(pool: Pool) -> Self {
        Self { pool }
    }

    /// Starts a check, replacing the tenant's one that waits at `READY`. Answers `false`, and
    /// changes nothing, when one is at work.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the write fails.
    pub async fn start(&self, check: &NewChangeCheckRow<'_>) -> Result<bool, PortError> {
        let mut connection = self.pool.get().await.map_err(pool_unavailable)?;
        let transaction = connection.transaction().await.map_err(unavailable)?;
        // The index holds the rule, so two starts at once cannot both win: the second waits here for
        // the first to commit, and then finds it at work.
        let started = transaction
            .execute(
                "INSERT INTO releases (id, tenant_id, name, status, kind, target_brand_id, \
                 target_group_id, target_store_id, checked_nodes, created_by, target_country_code) \
                 VALUES ($1, $2, '', 'CHECKING', 'CHANGES', $3, $4, $5, $6, $7, $8) \
                 ON CONFLICT (tenant_id) WHERE kind = 'CHANGES' \
                 AND status = ANY (ARRAY['CHECKING', 'APPLYING']) DO NOTHING",
                &[
                    &check.id,
                    &check.tenant_id,
                    &check.brand_id,
                    &check.group_id,
                    &check.store_id,
                    &check.nodes,
                    &check.created_by,
                    &check.country_code,
                ],
            )
            .await
            .map_err(unavailable)?;
        if started == 0 {
            return Ok(false);
        }
        for table in ["scheduled_publishes", "release_stores"] {
            let replace = format!(
                "DELETE FROM {table} WHERE tenant_id = $1 AND release_id IN (SELECT id FROM \
                 releases WHERE tenant_id = $1 AND kind = 'CHANGES' AND status = 'READY')"
            );
            transaction
                .execute(&replace, &[&check.tenant_id])
                .await
                .map_err(unavailable)?;
        }
        transaction
            .execute(
                "DELETE FROM releases \
                 WHERE tenant_id = $1 AND kind = 'CHANGES' AND status = 'READY'",
                &[&check.tenant_id],
            )
            .await
            .map_err(unavailable)?;
        transaction
            .execute(
                "INSERT INTO release_stores (tenant_id, release_id, store_id) \
                 SELECT DISTINCT $1, $2, store_id FROM unnest($3::text[]) AS store_id",
                &[&check.tenant_id, &check.id, &check.stores],
            )
            .await
            .map_err(unavailable)?;
        transaction.commit().await.map_err(unavailable)?;
        Ok(true)
    }

    /// The tenant's newest check, or `None`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn newest(&self, tenant_id: &str) -> Result<Option<ChangeCheckRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let query = format!(
            "SELECT {COLUMNS} FROM releases WHERE tenant_id = $1 AND kind = 'CHANGES' \
             ORDER BY created_at DESC, id DESC LIMIT 1"
        );
        let row = connection
            .query_opt(&query, &[&tenant_id])
            .await
            .map_err(unavailable)?;
        Ok(row.as_ref().map(row_from))
    }

    /// The checks at work in every tenant, the oldest first.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn at_work(&self) -> Result<Vec<ChangeCheckRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        // The states as the partial index names them, so this read, made every second, is of an
        // index that is empty while no check runs.
        let query = format!(
            "SELECT {COLUMNS} FROM releases WHERE kind = 'CHANGES' \
             AND status = ANY (ARRAY['CHECKING', 'APPLYING']) AND status = 'CHECKING' \
             ORDER BY created_at, id"
        );
        let rows = connection.query(&query, &[]).await.map_err(unavailable)?;
        Ok(rows.iter().map(row_from).collect())
    }

    /// At most `limit` stores the check has not reached.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn unchecked(
        &self,
        tenant_id: &str,
        id: &str,
        limit: i64,
    ) -> Result<Vec<UncheckedStoreRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT covered.store_id, COALESCE(stores.status = 'active', false) \
                 FROM release_stores covered LEFT JOIN stores \
                 ON stores.store_id = covered.store_id AND stores.tenant_id = covered.tenant_id \
                 WHERE covered.tenant_id = $1 AND covered.release_id = $2 \
                 AND covered.checked_at IS NULL ORDER BY covered.store_id LIMIT $3",
                &[&tenant_id, &id, &limit],
            )
            .await
            .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| UncheckedStoreRow {
                store_id: row.get(0),
                active: row.get(1),
            })
            .collect())
    }

    /// Records what a check found at one store, all of it or nothing. A store already recorded is
    /// left as it is.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached or the write fails.
    pub async fn record(
        &self,
        (tenant_id, id, store_id): (&str, &str, &str),
        refusal: Option<&str>,
        found: &[FoundChangeRow],
    ) -> Result<(), PortError> {
        let mut connection = self.pool.get().await.map_err(pool_unavailable)?;
        let transaction = connection.transaction().await.map_err(unavailable)?;
        let marked = transaction
            .execute(
                "UPDATE release_stores SET checked_at = now(), refusal = $4 WHERE tenant_id = $1 \
                 AND release_id = $2 AND store_id = $3 AND checked_at IS NULL",
                &[&tenant_id, &id, &store_id, &refusal],
            )
            .await
            .map_err(unavailable)?;
        if marked == 0 {
            return Ok(());
        }
        for row in found {
            let (digest, fields) = row
                .change
                .as_ref()
                .map_or((None, None), |(digest, fields)| {
                    (Some(digest.as_str()), Some(*fields))
                });
            transaction
                .execute(
                    "INSERT INTO scheduled_publishes (id, tenant_id, store_id, node_key, \
                     effective_at, status, created_by, release_id, value_digest, field_count, failure) \
                     SELECT $1, $2, $3, $4, now(), 'CHECKED', created_by, id, $6, $7, $8 \
                     FROM releases WHERE tenant_id = $2 AND id = $5",
                    &[
                        &row.id,
                        &tenant_id,
                        &store_id,
                        &row.node,
                        &id,
                        &digest,
                        &fields,
                        &row.refusal,
                    ],
                )
                .await
                .map_err(unavailable)?;
        }
        transaction.commit().await.map_err(unavailable)?;
        Ok(())
    }

    /// Moves a check whose every store is checked from `CHECKING` to `READY`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn finish(&self, tenant_id: &str, id: &str) -> Result<bool, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let changed = connection
            .execute(
                "UPDATE releases SET status = 'READY', updated_at = now() WHERE tenant_id = $1 \
                 AND id = $2 AND kind = 'CHANGES' AND status = 'CHECKING' AND NOT EXISTS (SELECT 1 \
                 FROM release_stores WHERE tenant_id = $1 AND release_id = $2 AND checked_at IS NULL)",
                &[&tenant_id, &id],
            )
            .await
            .map_err(unavailable)?;
        Ok(changed > 0)
    }

    /// How far the check has come and what it found for each node, `withheld` nodes left out of
    /// both.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn counts(
        &self,
        tenant_id: &str,
        id: &str,
        withheld: &[&str],
    ) -> Result<(CheckProgressRow, Vec<ChangeCountRow>), PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let progress = connection
            .query_one(
                "SELECT count(*), count(checked_at), count(refusal), (SELECT count(DISTINCT store_id) \
                 FROM scheduled_publishes WHERE tenant_id = $1 AND release_id = $2 \
                 AND value_digest IS NOT NULL AND node_key <> ALL ($3)) \
                 FROM release_stores WHERE tenant_id = $1 AND release_id = $2",
                &[&tenant_id, &id, &withheld],
            )
            .await
            .map_err(unavailable)?;
        let nodes = connection
            .query(
                "SELECT node_key, count(value_digest), count(failure) FROM scheduled_publishes \
                 WHERE tenant_id = $1 AND release_id = $2 AND node_key <> ALL ($3) \
                 GROUP BY node_key ORDER BY node_key",
                &[&tenant_id, &id, &withheld],
            )
            .await
            .map_err(unavailable)?;
        Ok((
            CheckProgressRow {
                stores: progress.get(0),
                checked: progress.get(1),
                refused: progress.get(2),
                changed: progress.get(3),
            },
            nodes
                .iter()
                .map(|row| ChangeCountRow {
                    node: row.get(0),
                    changed: row.get(1),
                    refused: row.get(2),
                })
                .collect(),
        ))
    }

    /// At most `limit` stores under `node` whose id comes after `after`, or, without a node, the
    /// stores the check could not check as a whole.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn stores(
        &self,
        (tenant_id, id): (&str, &str),
        node: Option<&str>,
        after: &str,
        limit: i64,
    ) -> Result<Vec<ChangedStoreRow>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = match node {
            Some(node) => {
                connection
                    .query(
                        "SELECT store_id, field_count, failure FROM scheduled_publishes \
                         WHERE tenant_id = $1 AND release_id = $2 AND node_key = $3 \
                         AND store_id > $4 ORDER BY store_id LIMIT $5",
                        &[&tenant_id, &id, &node, &after, &limit],
                    )
                    .await
            }
            None => {
                connection
                    .query(
                        "SELECT store_id, NULL::integer, refusal FROM release_stores \
                         WHERE tenant_id = $1 AND release_id = $2 AND refusal IS NOT NULL \
                         AND store_id > $3 ORDER BY store_id LIMIT $4",
                        &[&tenant_id, &id, &after, &limit],
                    )
                    .await
            }
        }
        .map_err(unavailable)?;
        Ok(rows
            .iter()
            .map(|row| ChangedStoreRow {
                store_id: row.get(0),
                fields: row.get(1),
                refusal: row.get(2),
            })
            .collect())
    }
}
