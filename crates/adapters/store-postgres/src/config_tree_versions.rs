// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! A store's config tree as two tables
//! ([ADR-0306](../../../../docs/adr/0306-config-history-lives-in-its-own-table-and-an-up-to-date-poll-reads-only-the-head.md),
//! migration 0128): `config_trees` holds the four layers, *K* and the head, and
//! `config_tree_versions` one row per published version.
//!
//! The text that crosses this seam is still a `ConfigTreeState` document, as it was when the whole
//! tree was one `jsonb` value: a load assembles one in SQL with the versions the caller needs under
//! `history`, and a save takes one apart, writing the layers to the row and only the versions the
//! table does not hold yet to the versions table. `pos-cloud-config` does the (de)serialisation, so
//! no cloud-domain type leaks into the adapter.

use pos_ports::PortError;
use pos_ports::error::PortName;
use pos_proto::ids::{StoreId, TenantId};
use serde_json::{Map, Value};

use crate::config_trees::PostgresConfigTrees;
use crate::store::{RowUpdate, pool_unavailable, unavailable};

/// The row with a `history` holding the head, and the version named `$3` when it is within *K* of
/// the head. `$3` null names none, which is what a write's load asks for.
const LOAD_STATE: &str = "SELECT (t.state || jsonb_build_object('history', COALESCE(( \
         SELECT jsonb_agg(jsonb_build_object( \
                    'id', v.version_id, 'effective', v.effective, 'nodes', v.nodes, \
                    'automatic', v.automatic) \
                ORDER BY v.seq) \
           FROM config_tree_versions v \
          WHERE v.tenant_id = t.tenant_id AND v.store_id = t.store_id \
            AND (v.seq = t.head_seq \
                 OR (v.version_id = $3 \
                     AND v.seq >= t.head_seq - COALESCE((t.state ->> 'k')::bigint, 0)))), \
         '[]'::jsonb)))::text, \
     t.xmin::text \
     FROM config_trees t WHERE t.tenant_id = $1 AND t.store_id = $2";

/// One published version as this adapter stores it, its documents as JSON text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredVersion {
    /// The version id, a ULID.
    pub version_id: String,
    /// Its effective document.
    pub effective_json: String,
    /// The node keys it wrote, a JSON array.
    pub nodes_json: String,
}

/// One version of a saved document: id, effective document, node keys, and whether the cloud published it by
/// itself (ADR-0368).
type WrittenVersion = (String, Value, Value, bool);

/// Which of a store's versions a save keeps (ADR-0368 decision 2): any other is deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeptVersions {
    /// This many of the newest, whoever published them.
    pub newest: u32,
    /// This many of the newest that a person published.
    pub by_a_person: u32,
}

/// What a save writes, read out of the `ConfigTreeState` document it was given.
struct TreeWrite {
    /// The document without its `history`: the layers and *K*.
    state: String,
    /// Each version in the document, oldest first.
    versions: Vec<WrittenVersion>,
}

impl TreeWrite {
    /// Takes `state_json` apart. A document that is not an object, or a version without a string
    /// `id`, is refused as an invalid argument: the cloud wrote neither.
    fn parse(state_json: &str) -> Result<Self, PortError> {
        let invalid = |what: &str| {
            PortError::invalid_argument(PortName::EventStore, format!("config tree: {what}"))
        };
        let mut state: Map<String, Value> =
            serde_json::from_str(state_json).map_err(|_| invalid("not a JSON object"))?;
        let history = match state.remove("history") {
            Some(Value::Array(history)) => history,
            None | Some(Value::Null) => Vec::new(),
            Some(_) => return Err(invalid("history is not a list")),
        };
        if let Some(Value::Array(layers)) = state.get_mut("layers") {
            drop_overridden_staff(layers);
        }
        let mut versions = Vec::with_capacity(history.len());
        for mut version in history {
            let id = version
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| invalid("a version has no id"))?;
            let effective = version
                .get_mut("effective")
                .map_or(Value::Null, Value::take);
            let nodes = match version.get_mut("nodes").map(Value::take) {
                Some(Value::Array(nodes)) => Value::Array(nodes),
                _ => Value::Array(Vec::new()),
            };
            let automatic = version.get("automatic") == Some(&Value::Bool(true));
            versions.push((id, effective, nodes, automatic));
        }
        let state = serde_json::to_string(&state).map_err(|_| invalid("not serialisable"))?;
        Ok(Self { state, versions })
    }

    /// The versions after the one the table holds as its head, or every version when the head is
    /// not among them (a first save, or a document built rather than loaded): those the table may
    /// not hold yet. A version it does hold is skipped by the insert.
    fn new_since(&self, head: Option<&str>) -> &[WrittenVersion] {
        let after = head.and_then(|head| self.versions.iter().position(|(id, ..)| id == head));
        after.map_or(&self.versions[..], |index| {
            self.versions.get(index + 1..).unwrap_or(&[])
        })
    }
}

/// Takes the staff list out of each layer a more specific one overrides. A rollback writes the live staff
/// on the Tenant layer and the next people publish writes the Store layer over it: no store would ever be
/// sent the first list, and it would keep people who have left (ADR-0362 decision 2).
fn drop_overridden_staff(layers: &mut [Value]) {
    let mut overridden = false;
    for layer in layers.iter_mut().rev() {
        let node = layer.get_mut("permissions").and_then(Value::as_object_mut);
        let Some(node) = node else { continue };
        if overridden {
            node.remove("staff");
        } else {
            overridden = node.get("staff").is_some_and(Value::is_array);
        }
    }
}

/// Leaves each member of staff as their id alone in the versions from `head_seq`, which was the current one,
/// up to but not including `new_head_seq`, which is now (ADR-0362 decision 2). Each save does this to the
/// version it supersedes, so no version before the current one holds a name, a staff code or a PIN's hash.
///
/// An array in a merge patch is carried whole, and a stripped member never equals a real one, so a store
/// that holds one of these versions is sent the current staff list whole.
async fn strip_superseded_staff(
    transaction: &deadpool_postgres::Transaction<'_>,
    (tenant, store): (&str, &str),
    (head_seq, new_head_seq): (i64, i64),
) -> Result<(), PortError> {
    transaction
        .execute(
            "UPDATE config_tree_versions SET effective = jsonb_set(effective, '{permissions,staff}', \
                 (SELECT COALESCE(jsonb_agg(jsonb_build_object('id', m.member -> 'id') ORDER BY m.n), '[]') \
                    FROM jsonb_array_elements(effective #> '{permissions,staff}') \
                         WITH ORDINALITY AS m(member, n))) \
             WHERE tenant_id = $1 AND store_id = $2 AND seq >= $3 AND seq < $4 \
               AND jsonb_typeof(effective #> '{permissions,staff}') = 'array'",
            &[&tenant, &store, &head_seq, &new_head_seq],
        )
        .await
        .map_err(unavailable)?;
    Ok(())
}

/// The versions a save inserts, as the insert's parallel arrays, and the node dates they set.
struct NewRows {
    seqs: Vec<i64>,
    ids: Vec<String>,
    effectives: Vec<String>,
    nodes: Vec<String>,
    automatic: Vec<bool>,
    /// Each node a new version names, with the newest such version.
    dated: Map<String, Value>,
}

impl NewRows {
    /// `new`, numbered after `head_seq`.
    fn after(head_seq: i64, new: &[WrittenVersion]) -> Self {
        let mut rows = Self {
            seqs: Vec::with_capacity(new.len()),
            ids: Vec::with_capacity(new.len()),
            effectives: Vec::with_capacity(new.len()),
            nodes: Vec::with_capacity(new.len()),
            automatic: Vec::with_capacity(new.len()),
            dated: Map::new(),
        };
        for (offset, (id, effective, named, automatic)) in (1_i64..).zip(new) {
            rows.seqs.push(head_seq.saturating_add(offset));
            rows.ids.push(id.clone());
            rows.effectives.push(effective.to_string());
            rows.nodes.push(named.to_string());
            rows.automatic.push(*automatic);
            let named = named.as_array().into_iter().flatten();
            for node in named.filter_map(Value::as_str) {
                rows.dated
                    .insert(node.to_owned(), Value::String(id.clone()));
            }
        }
        rows
    }
}

/// Deletes the versions `kept` does not keep, as the store stands with `head_seq` its newest.
async fn delete_unkept(
    transaction: &deadpool_postgres::Transaction<'_>,
    (tenant, store): (&str, &str),
    head_seq: i64,
    kept: KeptVersions,
) -> Result<(), PortError> {
    let newest = head_seq.saturating_sub(i64::from(kept.newest));
    transaction
        .execute(
            "DELETE FROM config_tree_versions \
             WHERE tenant_id = $1 AND store_id = $2 AND seq <= $3 \
               AND seq NOT IN (SELECT seq FROM config_tree_versions \
                   WHERE tenant_id = $1 AND store_id = $2 AND NOT automatic \
                   ORDER BY seq DESC LIMIT $4)",
            &[&tenant, &store, &newest, &i64::from(kept.by_a_person)],
        )
        .await
        .map_err(unavailable)?;
    Ok(())
}

impl PostgresConfigTrees {
    /// Loads a store's tree as the raw JSON text of a `ConfigTreeState` **and the version the row
    /// was read at**, or `None` if the `(tenant, store)` pair has no row yet. Its `history` holds
    /// the current version alone (ADR-0306 decision 3): every write composes on the layers and
    /// needs no other version.
    ///
    /// The version is `xmin::text`, the same opaque token every other conditional write in this
    /// adapter uses ([ADR-0094](../../../../docs/adr/0094-console-optimistic-concurrency.md)). It is
    /// not the tree's `ConfigVersionId`, which is the caller's concern; this one is the row's and is
    /// what [`Self::save_state`] compares.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn load_state(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> Result<Option<(String, String)>, PortError> {
        self.load_state_for_sync(tenant, store_id, None).await
    }

    /// [`Self::load_state`] for a store poll: the `history` also holds `held`, the version the
    /// store holds, when the table still keeps it and it is within *K* of the head, so the delta is
    /// computed from it; otherwise the store is sent a snapshot (ADR-0306 decision 4).
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn load_state_for_sync(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        held: Option<&str>,
    ) -> Result<Option<(String, String)>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                LOAD_STATE,
                &[&tenant.to_string(), &store_id.to_string(), &held],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.map(|row| (row.get(0), row.get(1))))
    }

    /// The store's current version without reading any document: `None` when the store has no
    /// row, `Some(None)` when it has published nothing yet.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn head_version(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> Result<Option<Option<String>>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                "SELECT head_version_id FROM config_trees WHERE tenant_id = $1 AND store_id = $2",
                &[&tenant.to_string(), &store_id.to_string()],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.map(|row| row.get(0)))
    }

    /// Every version the table keeps for the store that a person published, and the current one, oldest
    /// first, or `None` when it has no row.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn stored_version_ids(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> Result<Option<Vec<String>>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let rows = connection
            .query(
                "SELECT v.version_id FROM config_trees t \
                 LEFT JOIN config_tree_versions v \
                   ON v.tenant_id = t.tenant_id AND v.store_id = t.store_id \
                  AND (NOT v.automatic OR v.seq = t.head_seq) \
                 WHERE t.tenant_id = $1 AND t.store_id = $2 ORDER BY v.seq",
                &[&tenant.to_string(), &store_id.to_string()],
            )
            .await
            .map_err(unavailable)?;
        if rows.is_empty() {
            return Ok(None);
        }
        Ok(Some(
            rows.iter()
                .filter_map(|row| row.get::<_, Option<String>>(0))
                .collect(),
        ))
    }

    /// One version of [`Self::stored_version_ids`]: `None` when the store has no row, `Some(None)` when it
    /// lists no version `version_id`.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn stored_version(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        version_id: &str,
    ) -> Result<Option<Option<StoredVersion>>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                "SELECT v.version_id, v.effective::text, v.nodes::text FROM config_trees t \
                 LEFT JOIN config_tree_versions v \
                   ON v.tenant_id = t.tenant_id AND v.store_id = t.store_id \
                  AND v.version_id = $3 AND (NOT v.automatic OR v.seq = t.head_seq) \
                 WHERE t.tenant_id = $1 AND t.store_id = $2",
                &[&tenant.to_string(), &store_id.to_string(), &version_id],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.map(|row| {
            row.get::<_, Option<String>>(0)
                .map(|version_id| StoredVersion {
                    version_id,
                    effective_json: row.get(1),
                    nodes_json: row.get(2),
                })
        }))
    }

    /// Each node with the newest version that named it, a JSON object, or `None` when the store
    /// has no row.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached.
    pub async fn stored_node_versions(
        &self,
        tenant: TenantId,
        store_id: StoreId,
    ) -> Result<Option<String>, PortError> {
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let row = connection
            .query_opt(
                "SELECT node_versions::text FROM config_trees \
                 WHERE tenant_id = $1 AND store_id = $2",
                &[&tenant.to_string(), &store_id.to_string()],
            )
            .await
            .map_err(unavailable)?;
        Ok(row.map(|row| row.get(0)))
    }

    /// Writes a store's tree (the raw `ConfigTreeState` JSON) **only if the row is still at
    /// `expected`** ([ADR-0095](../../../../docs/adr/0095-conditional-writes-for-collections.md)),
    /// keeping every version. [`Self::save_state_keeping`] is the same write with retention.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached, and
    /// [`PortError::invalid_argument`] for a document that is not a tree.
    pub async fn save_state(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        state_json: &str,
        expected: Option<&str>,
    ) -> Result<RowUpdate, PortError> {
        self.save_state_keeping(tenant, store_id, state_json, expected, None)
            .await
    }

    /// Writes a store's tree **only if the row is still at `expected`**, in one transaction
    /// (ADR-0306 decision 2): the layers and *K* to the row; each version of the document's
    /// `history` the table does not hold yet to `config_tree_versions`, numbered after the row's
    /// `head_seq`; the head and each named node's newest version to the row; when `versions_kept` is
    /// given, the deletion of every version it does not keep; and the names, staff codes and PIN hashes
    /// taken out of the version this one supersedes (ADR-0362 decision 2).
    ///
    /// - `expected = None` — the caller read no row, so this must *create* one; another publish
    ///   that created it first is a [`RowUpdate::VersionMismatch`], never an overwrite.
    /// - `expected = Some(v)` — the row must still be at `v`, compared as `xmin::text` so a garbled
    ///   token is a mismatch rather than a cast error. The row is locked for the transaction, so
    ///   two publishes serialise on it; the loser re-reads the moved `xmin` and is refused. Zero
    ///   rows is then probed to tell a conflict from an absence.
    ///
    /// # Errors
    ///
    /// [`PortError::unavailable`] if the database cannot be reached, and
    /// [`PortError::invalid_argument`] for a document that is not a tree.
    pub async fn save_state_keeping(
        &self,
        tenant: TenantId,
        store_id: StoreId,
        state_json: &str,
        expected: Option<&str>,
        versions_kept: Option<KeptVersions>,
    ) -> Result<RowUpdate, PortError> {
        let write = TreeWrite::parse(state_json)?;
        let (tenant_text, store_text) = (tenant.to_string(), store_id.to_string());
        let mut connection = self.pool.get().await.map_err(pool_unavailable)?;
        let transaction = connection.transaction().await.map_err(unavailable)?;

        let head = match expected {
            None => transaction
                .query_opt(
                    "INSERT INTO config_trees (tenant_id, store_id, state) \
                     VALUES ($1, $2, $3::text::jsonb) \
                     ON CONFLICT (tenant_id, store_id) DO NOTHING \
                     RETURNING head_seq, head_version_id",
                    &[&tenant_text, &store_text, &write.state],
                )
                .await
                .map_err(unavailable)?,
            Some(expected) => transaction
                .query_opt(
                    "SELECT head_seq, head_version_id FROM config_trees \
                     WHERE tenant_id = $1 AND store_id = $2 AND xmin::text = $3 FOR UPDATE",
                    &[&tenant_text, &store_text, &expected],
                )
                .await
                .map_err(unavailable)?,
        };
        let Some(head) = head else {
            drop(transaction);
            return self
                .refusal(expected.is_some(), &tenant_text, &store_text)
                .await;
        };
        let head_seq: i64 = head.get(0);
        let head_version: Option<String> = head.get(1);

        let NewRows {
            seqs,
            ids,
            effectives,
            nodes,
            automatic,
            dated,
        } = NewRows::after(head_seq, write.new_since(head_version.as_deref()));
        let new_head_seq = seqs.last().copied().unwrap_or(head_seq);
        let new_head_version = ids.last().cloned().or(head_version);
        if !ids.is_empty() {
            transaction
                .execute(
                    "INSERT INTO config_tree_versions \
                     (tenant_id, store_id, seq, version_id, effective, nodes, automatic) \
                     SELECT $1, $2, v.seq, v.version_id, v.effective::jsonb, v.nodes::jsonb, v.automatic \
                       FROM unnest($3::bigint[], $4::text[], $5::text[], $6::text[], $7::bool[]) \
                            AS v(seq, version_id, effective, nodes, automatic) \
                     ON CONFLICT DO NOTHING",
                    &[&tenant_text, &store_text, &seqs, &ids, &effectives, &nodes, &automatic],
                )
                .await
                .map_err(unavailable)?;
        }
        if let Some(kept) = versions_kept {
            delete_unkept(
                &transaction,
                (&tenant_text, &store_text),
                new_head_seq,
                kept,
            )
            .await?;
        }
        strip_superseded_staff(
            &transaction,
            (&tenant_text, &store_text),
            (head_seq, new_head_seq),
        )
        .await?;
        let dated = Value::Object(dated).to_string();
        let updated = transaction
            .query_one(
                "UPDATE config_trees SET state = $3::text::jsonb, head_seq = $4, \
                 head_version_id = $5, node_versions = node_versions || $6::text::jsonb, \
                 updated_at = now() \
                 WHERE tenant_id = $1 AND store_id = $2 RETURNING xmin::text",
                &[
                    &tenant_text,
                    &store_text,
                    &write.state,
                    &new_head_seq,
                    &new_head_version,
                    &dated,
                ],
            )
            .await
            .map_err(unavailable)?;
        transaction.commit().await.map_err(unavailable)?;
        Ok(RowUpdate::Updated(updated.get(0)))
    }

    /// Why a save wrote nothing: a create that found a row, or an update whose row moved, is a
    /// mismatch; an update with no row at all is not found.
    async fn refusal(
        &self,
        was_update: bool,
        tenant_text: &str,
        store_text: &str,
    ) -> Result<RowUpdate, PortError> {
        if !was_update {
            return Ok(RowUpdate::VersionMismatch);
        }
        let connection = self.pool.get().await.map_err(pool_unavailable)?;
        let present = connection
            .query_opt(
                "SELECT 1 FROM config_trees WHERE tenant_id = $1 AND store_id = $2",
                &[&tenant_text, &store_text],
            )
            .await
            .map_err(unavailable)?;
        Ok(if present.is_some() {
            RowUpdate::VersionMismatch
        } else {
            RowUpdate::NotFound
        })
    }
}

#[cfg(test)]
mod tests {
    use super::TreeWrite;

    #[test]
    fn a_staff_list_another_layer_overrides_is_not_kept() {
        let write = TreeWrite::parse(
            r#"{"k":20,"layers":[
                {"permissions":{"enforced":true,"staff":[{"id":"1","name":"Left"}]}},
                {},
                {"permissions":{"staff":[{"id":"2","name":"Here"}]}},
                {"permissions":{"enforced":false}}],"history":[]}"#,
        )
        .expect("a tree");
        assert!(!write.state.contains("Left"), "{}", write.state);
        assert!(write.state.contains("Here"), "{}", write.state);
        assert!(
            write.state.contains(r#""enforced":true"#),
            "{}",
            write.state
        );
    }

    #[test]
    fn a_save_takes_the_history_out_of_the_document_and_writes_only_what_follows_the_head() {
        let write = TreeWrite::parse(
            r#"{"k":20,"layers":[{},{},{},{}],"history":[
                {"id":"A","effective":{"a":1},"nodes":["a"]},
                {"id":"B","effective":{"a":2}}]}"#,
        )
        .expect("a tree");
        assert!(!write.state.contains("history"), "{}", write.state);
        assert_eq!(write.versions.len(), 2);
        assert_eq!(
            write.versions.get(1).map(|version| &version.2),
            Some(&serde_json::json!([])),
            "no nodes reads as none named"
        );
        assert_eq!(write.new_since(Some("A")).len(), 1);
        assert!(write.new_since(Some("B")).is_empty());
        assert_eq!(
            write.new_since(None).len(),
            2,
            "a first save writes them all"
        );
        assert_eq!(
            write.new_since(Some("Z")).len(),
            2,
            "a built document writes them all"
        );
    }

    #[test]
    fn a_document_that_is_not_a_tree_is_refused() {
        assert!(TreeWrite::parse("[]").is_err());
        assert!(TreeWrite::parse(r#"{"history":{}}"#).is_err());
        assert!(TreeWrite::parse(r#"{"history":[{"effective":{}}]}"#).is_err());
    }
}
