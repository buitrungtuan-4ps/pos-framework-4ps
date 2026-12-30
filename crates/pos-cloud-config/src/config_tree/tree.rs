// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The four-level configuration tree: compose, version, validate, and decide what to send a store.
//!
//! [`ConfigTree`] holds one store's four layers (Tenant → Brand → Store → Device) and the history of
//! effective documents it has published. Publishing a change composes the layers, validates the
//! result, and — only if it validates — appends a new version; a rejected version changes nothing,
//! so the last good version stays current ([ADR-0004](../../../../docs/adr/0004-cloud-owned-configuration.md),
//! [ADR-0033](../../../../docs/adr/0033-config-tree.md)). [`ConfigTree::update_for`] then answers a
//! store's sync: a delta when the store is close behind, a full snapshot when it is more than *K*
//! versions behind or holding a version the cloud no longer has.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use pos_ports::config_store::{ConfigDelta, ConfigDocument, ConfigSnapshot, ConfigUpdate};
use pos_proto::ids::{ConfigVersionId, StoreId};
use pos_proto::locale::CountryCode;

use super::merge::{diff, merge_layers};
use super::validate::ConfigValidator;

/// How many versions a store may be behind before it gets a full snapshot rather than a delta
/// ([ADR-0033](../../../../docs/adr/0033-config-tree.md)). The cloud keeps at least this much history to
/// diff against; a store older than it cannot be patched and is resynced whole.
pub const DEFAULT_K: usize = 20;

/// The four configuration levels, least specific first. A more-specific level overrides a
/// less-specific one ([ADR-0033](../../../../docs/adr/0033-config-tree.md)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigLevel {
    /// The whole tenant.
    Tenant,
    /// A brand within the tenant.
    Brand,
    /// A store within the brand.
    Store,
    /// A single device within the store.
    Device,
}

impl ConfigLevel {
    /// The levels in override order, least specific first.
    pub const ORDER: [Self; 4] = [Self::Tenant, Self::Brand, Self::Store, Self::Device];

    /// The token this level carries in a path and on the wire. The HTTP parser and the refusal that
    /// lists what `level` accepts are both derived from this and [`Self::ORDER`].
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tenant => "tenant",
            Self::Brand => "brand",
            Self::Store => "store",
            Self::Device => "device",
        }
    }

    /// This level's index into the layer array.
    const fn index(self) -> usize {
        match self {
            Self::Tenant => 0,
            Self::Brand => 1,
            Self::Store => 2,
            Self::Device => 3,
        }
    }
}

/// Why a publish was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    /// The composed document failed validation; the listed violations must be fixed. Nothing was
    /// published, so the last good version is still current.
    #[error("the configuration is invalid: {}", .0.join("; "))]
    Invalid(Vec<String>),
}

/// What a store should be sent to reach the current version.
#[derive(Debug, Clone, PartialEq)]
pub enum SyncOutcome {
    /// The store already holds the current version; send nothing.
    UpToDate,
    /// The store should apply this update.
    Deliver(ConfigUpdate),
}

/// One published version: its id, the effective document it resolves to, and the nodes it set.
#[derive(Debug, Clone)]
struct Version {
    id: ConfigVersionId,
    effective: Value,
    nodes: Vec<String>,
    automatic: bool,
}

/// A published version in serializable form: a version id, the effective document it resolves to,
/// and the top-level node keys that version wrote, as persisted in a [`ConfigTreeState`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PublishedVersion {
    /// The version id (a ULID).
    pub id: ConfigVersionId,
    /// The composed, validated effective document this version resolves to.
    pub effective: Value,
    /// The top-level node keys this version wrote — `locale`, `tax`, `menu`, and so on.
    ///
    /// The console's question is per node, not per version: "is the menu this store is running the
    /// menu I last edited?" A version id alone cannot answer it, because every publish moves the id
    /// and there is one id for thirteen nodes, so a tax publish made the menu look freshly
    /// published too (finding F6).
    ///
    /// Empty means *unknown*, not *nothing*: a version published before this field existed
    /// deserialises with an empty list, and so does a whole-layer replace that names no nodes. A
    /// reader must treat an empty list as "this version says nothing about any node" rather than as
    /// "this version touched none", which is why the per-node read walks the history backwards and
    /// stops at the newest version that *names* the node.
    #[serde(default)]
    pub nodes: Vec<String>,
    /// The cloud published it with no person's act behind it
    /// ([ADR-0368](../../../../docs/adr/0368-a-version-the-cloud-wrote-by-itself-does-not-push-out-one-hq-published.md)):
    /// it is not listed, not rolled back to, and not counted among the versions a store keeps.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub automatic: bool,
}

/// A [`ConfigTree`]'s persistable state: its four authored layers, its published history, and its
/// snapshot-fallback threshold *K*. Everything but the validator, which the binary supplies on
/// rehydration — the state is data, the validator is behaviour.
///
/// This is what a [`ConfigTreeStore`](super::ConfigTreeStore) persists (as one JSON document) and
/// what [`ConfigTree::from_state`] rebuilds a live tree from, so a store's tree survives a restart
/// and the last good version stays current across one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConfigTreeState {
    /// The four authored layers, Tenant → Brand → Store → Device.
    pub layers: [Value; 4],
    /// The published versions, oldest first: every one this state was built with, and, from a
    /// [`ConfigTreeStore::load`](super::ConfigTreeStore::load), at least the newest *K* + 1, which
    /// is every version a delta can be computed from
    /// ([ADR-0306](../../../../docs/adr/0306-config-history-lives-in-its-own-table-and-an-up-to-date-poll-reads-only-the-head.md)
    /// decision 3). The store's whole retained history is read through its own methods.
    pub history: Vec<PublishedVersion>,
    /// The snapshot-fallback threshold ([`DEFAULT_K`]).
    pub k: usize,
}

impl ConfigTreeState {
    /// The authored layer at `level`, so a caller reads a node from the layer that owns it without
    /// hard-coding an index — `ConfigLevel` already knows which slot it is, and a `[2]` written by
    /// hand at a call site is how a Device-level key ends up read from the Store layer.
    #[must_use]
    pub fn layer(&self, level: ConfigLevel) -> &Value {
        &self.layers[level.index()]
    }

    /// The four layers merged as they stand: the composition [`ConfigTree::effective`] makes, read
    /// from the state, and so the document the store runs once it holds the current version.
    ///
    /// A node is read from here rather than from the layer it is written on when the question is
    /// what the store runs: a rollback writes the restored version onto the Tenant layer and empties
    /// the others ([`ConfigTree::restore_with`]), so one layer alone can hold none of it.
    #[must_use]
    pub fn effective(&self) -> Value {
        merge_layers(&[
            &self.layers[0],
            &self.layers[1],
            &self.layers[2],
            &self.layers[3],
        ])
    }

    /// The country the store's composed `locale` node names, or `None` when it names none or one
    /// that is not two ASCII letters
    /// ([ADR-0318](../../../../docs/adr/0318-a-setting-may-be-written-for-a-country-the-stores-published-country.md)
    /// decision 3). Read from the composition for the reason [`Self::effective`] gives.
    #[must_use]
    pub fn published_country(&self) -> Option<CountryCode> {
        published_country_of(&self.layers)
    }
}

/// [`ConfigTreeState::published_country`] for the four layers alone, for a store that reads the
/// layers without the published history.
#[must_use]
pub fn published_country_of(layers: &[Value; 4]) -> Option<CountryCode> {
    merge_layers(&[&layers[0], &layers[1], &layers[2], &layers[3]])
        .get("locale")?
        .get("country_code")?
        .as_str()
        .and_then(|code| CountryCode::parse(code).ok())
}

/// A store's configuration authority: its four layers, its published history, and its validator.
#[derive(Debug)]
pub struct ConfigTree<V> {
    store_id: StoreId,
    layers: [Value; 4],
    history: Vec<Version>,
    validator: V,
    k: usize,
}

impl<V: ConfigValidator> ConfigTree<V> {
    /// A fresh tree for `store_id` with empty layers and no published version.
    #[must_use]
    pub fn new(store_id: StoreId, validator: V) -> Self {
        Self {
            store_id,
            layers: [
                Value::Object(serde_json::Map::new()),
                Value::Object(serde_json::Map::new()),
                Value::Object(serde_json::Map::new()),
                Value::Object(serde_json::Map::new()),
            ],
            history: Vec::new(),
            validator,
            k: DEFAULT_K,
        }
    }

    /// Overrides the snapshot-fallback threshold *K*.
    #[must_use]
    pub fn with_k(mut self, k: usize) -> Self {
        self.k = k;
        self
    }

    /// Rebuilds a tree for `store_id` from a persisted [`ConfigTreeState`] and a fresh `validator`.
    ///
    /// The inverse of [`ConfigTree::state`]: the layers and history come back exactly as stored, so
    /// the current version and effective document are unchanged across a restart. The history is
    /// trusted as already-validated (it was validated when each version was published), so this does
    /// not re-run validation — it rehydrates, it does not re-publish.
    #[must_use]
    pub fn from_state(store_id: StoreId, validator: V, state: ConfigTreeState) -> Self {
        Self {
            store_id,
            layers: state.layers,
            history: state
                .history
                .into_iter()
                .map(|version| Version {
                    id: version.id,
                    effective: version.effective,
                    nodes: version.nodes,
                    automatic: version.automatic,
                })
                .collect(),
            validator,
            k: state.k,
        }
    }

    /// Exports the tree's persistable state — its layers, history, and *K* — for a
    /// [`ConfigTreeStore`](super::ConfigTreeStore) to persist. The validator is behaviour, not state,
    /// so it is not included.
    #[must_use]
    pub fn state(&self) -> ConfigTreeState {
        ConfigTreeState {
            layers: self.layers.clone(),
            history: self
                .history
                .iter()
                .map(|version| PublishedVersion {
                    id: version.id,
                    effective: version.effective.clone(),
                    nodes: version.nodes.clone(),
                    automatic: version.automatic,
                })
                .collect(),
            k: self.k,
        }
    }

    /// Replaces one level's document and publishes the resulting version under `version_id`.
    ///
    /// Composes the four layers with `level` replaced, validates the effective document, and only if
    /// it validates commits the layer and appends the version. A rejected version leaves the tree
    /// exactly as it was — the last good version stays current.
    ///
    /// `nodes` names the top-level keys this publish set, and is recorded on the version so the
    /// console can answer "which node is stale" per node rather than per tree
    /// ([`PublishedVersion::nodes`]). A caller that genuinely does not know — a whole-layer replace
    /// from typed JSON — passes the layer's own keys; a caller that names nothing gets a version
    /// that says nothing about any node, which the per-node read treats as silence, not as absence.
    ///
    /// # Errors
    ///
    /// [`ConfigError::Invalid`] with every violation if the composed document does not validate.
    pub fn publish(
        &mut self,
        level: ConfigLevel,
        document: Value,
        version_id: ConfigVersionId,
        nodes: Vec<String>,
    ) -> Result<ConfigVersionId, ConfigError> {
        let mut refs: [&Value; 4] = [
            &self.layers[0],
            &self.layers[1],
            &self.layers[2],
            &self.layers[3],
        ];
        refs[level.index()] = &document;
        let effective = merge_layers(&refs);

        if let Err(violations) = self.validator.validate(&effective) {
            return Err(ConfigError::Invalid(violations));
        }

        self.layers[level.index()] = document;
        self.history.push(Version {
            id: version_id,
            effective,
            nodes,
            automatic: false,
        });
        Ok(version_id)
    }

    /// Marks the version just published as the cloud's own, with no person's act behind it
    /// ([`PublishedVersion::automatic`]).
    pub fn mark_automatic(&mut self) {
        if let Some(version) = self.history.last_mut() {
            version.automatic = true;
        }
    }

    /// The current (latest published) version id, or `None` before the first publish.
    #[must_use]
    pub fn current_version(&self) -> Option<ConfigVersionId> {
        self.history.last().map(|version| version.id)
    }

    /// The effective document of a published version, for the admin view and for tests.
    #[must_use]
    pub fn effective_at(&self, version_id: ConfigVersionId) -> Option<&Value> {
        self.history
            .iter()
            .find(|version| version.id == version_id)
            .map(|version| &version.effective)
    }

    /// The newest published version that named `node`, or `None` if none ever did.
    ///
    /// Walks backwards and stops at the first version naming the node, which is what makes an empty
    /// `nodes` list mean *silence* rather than *absence*: a version published before the field
    /// existed, or a whole-layer replace that named nothing, is skipped rather than treated as
    /// evidence that the node was not published.
    #[must_use]
    pub fn node_version(&self, node: &str) -> Option<ConfigVersionId> {
        self.history
            .iter()
            .rev()
            .find(|version| version.nodes.iter().any(|name| name == node))
            .map(|version| version.id)
    }

    /// Every node the current effective document carries, each with the version that last published
    /// it — the console's "which node is stale" read (finding F6).
    ///
    /// Keyed on the *effective* document rather than on the history, so a node a store is running
    /// appears even when no recorded version names it (the pre-field case above): its version comes
    /// back `None`, which the console shows as "published, when is not recorded" rather than
    /// inventing a date.
    #[must_use]
    pub fn published_nodes(&self) -> BTreeMap<String, Option<ConfigVersionId>> {
        let Some(effective) = self.current_effective().and_then(Value::as_object) else {
            return BTreeMap::new();
        };
        effective
            .keys()
            .map(|node| (node.clone(), self.node_version(node)))
            .collect()
    }

    /// [`published_nodes`](Self::published_nodes), with each node dated from `dated` — the
    /// store's own record of the newest version that named each node
    /// ([`ConfigTreeStore::node_versions`](super::ConfigTreeStore::node_versions)) — rather than
    /// from the versions this tree was loaded with, which are only the newest (ADR-0306).
    #[must_use]
    pub fn published_nodes_dated(
        &self,
        dated: &BTreeMap<String, ConfigVersionId>,
    ) -> BTreeMap<String, Option<ConfigVersionId>> {
        let Some(effective) = self.current_effective().and_then(Value::as_object) else {
            return BTreeMap::new();
        };
        effective
            .keys()
            .map(|node| (node.clone(), dated.get(node).copied()))
            .collect()
    }

    /// Every published version id, oldest first — the console's version-history read (ADR-0069 G2).
    #[must_use]
    pub fn version_ids(&self) -> Vec<ConfigVersionId> {
        self.history.iter().map(|version| version.id).collect()
    }

    /// Restores a past version as a new current version, append-only: appends a version whose
    /// effective document equals `version_id`'s, under `new_version_id`, and flattens that document
    /// into the base (Tenant) layer so the tree's effective is restored exactly and later authoring
    /// composes on top of it. Returns `None` if there is no such version.
    ///
    /// The restored document is trusted as already-validated — it was validated when first published,
    /// exactly as [`from_state`](Self::from_state) trusts the rehydrated history — so this does not
    /// re-run validation. Layer *attribution* (which level a field came from) is not preserved; the
    /// **effective** config, the only thing a store receives, is.
    pub fn restore(
        &mut self,
        version_id: ConfigVersionId,
        new_version_id: ConfigVersionId,
    ) -> Option<ConfigVersionId> {
        let restored = self
            .history
            .iter()
            .find(|version| version.id == version_id)?;
        let effective = restored.effective.clone();
        Some(self.restore_document(effective, new_version_id, |_document| {}))
    }

    /// [`restore`](Self::restore) for a version read from the store's history rather
    /// than from the versions this tree was loaded with
    /// ([ADR-0306](../../../../docs/adr/0306-config-history-lives-in-its-own-table-and-an-up-to-date-poll-reads-only-the-head.md)
    /// decision 5): a load carries only the newest versions, and a rollback may reach any version
    /// the store still keeps
    /// ([`ConfigTreeStore::version`](super::ConfigTreeStore::version)). Trusted as `restore`
    /// trusts its version: it was validated when first published. `settle` changes the document before
    /// it is appended, and must leave one that validates.
    pub fn restore_version(
        &mut self,
        restored: &PublishedVersion,
        new_version_id: ConfigVersionId,
        settle: impl FnOnce(&mut Value),
    ) -> ConfigVersionId {
        self.restore_document(restored.effective.clone(), new_version_id, settle)
    }

    /// Appends `effective`, settled, as the new current version and flattens it into the base
    /// layer: what both restores share.
    fn restore_document(
        &mut self,
        mut effective: Value,
        new_version_id: ConfigVersionId,
        settle: impl FnOnce(&mut Value),
    ) -> ConfigVersionId {
        settle(&mut effective);
        // A restore replaces the whole effective document, so every node in it is republished —
        // not just whichever nodes the version being restored happened to name. Reading the keys
        // off the document is the honest answer, and it is what keeps a restored store from
        // looking stale on nodes the restore did in fact refresh.
        let nodes = effective
            .as_object()
            .map(|map| map.keys().cloned().collect())
            .unwrap_or_default();
        let empty = || Value::Object(serde_json::Map::new());
        self.layers = [effective.clone(), empty(), empty(), empty()];
        self.history.push(Version {
            id: new_version_id,
            effective,
            nodes,
            automatic: false,
        });
        new_version_id
    }

    /// The current effective document — always a validated one, so it is also the last-known-good.
    #[must_use]
    pub fn current_effective(&self) -> Option<&Value> {
        self.history.last().map(|version| &version.effective)
    }

    /// The four layers merged as they stand — what a store would receive if it synced now.
    ///
    /// The difference from [`current_effective`](Self::current_effective) is where it reads from:
    /// that one returns the document the last *publish* recorded, this one composes the layers
    /// themselves. On a tree built only by publishes the two agree, because every publish records
    /// exactly this merge. They part company on a tree whose layers were set some other way — a
    /// restore flattens into the base layer, and a store seeded by a migration or a fixture has
    /// layers and no history at all — and there the layers are the honest answer: the sync path
    /// composes them, so they are what the shop gets.
    ///
    /// Used by the publish-time prerequisite check
    /// ([ADR-0122](../../../../docs/adr/0122-a-store-group-is-a-delivery-cohort.md) §7), which is
    /// asking what the store *holds*, not what it was last told.
    #[must_use]
    pub fn effective(&self) -> Value {
        merge_layers(&[
            &self.layers[0],
            &self.layers[1],
            &self.layers[2],
            &self.layers[3],
        ])
    }

    /// Decides what to send a store that reports holding `held` (or `None` if it has never synced).
    ///
    /// A snapshot when the store has nothing, holds an unknown version, or is more than *K* versions
    /// behind; a delta otherwise; nothing when it is already current.
    #[must_use]
    pub fn update_for(&self, held: Option<ConfigVersionId>) -> SyncOutcome {
        let Some(current) = self.history.last() else {
            return SyncOutcome::UpToDate; // Nothing published yet.
        };

        let held = match held {
            None => return SyncOutcome::Deliver(self.snapshot(current)),
            Some(held) if held == current.id => return SyncOutcome::UpToDate,
            Some(held) => held,
        };

        // The store is behind. A delta is possible only if we still hold the version it has, and it
        // is within K of current; otherwise resync it whole.
        match self.position(held) {
            Some(index) if self.behind(index) <= self.k => {
                let from_effective = self
                    .history
                    .get(index)
                    .map_or(&Value::Null, |version| &version.effective);
                let patch = diff(from_effective, &current.effective);
                SyncOutcome::Deliver(ConfigUpdate::Delta(ConfigDelta {
                    from_config_version_id: held,
                    to_config_version_id: current.id,
                    store_id: self.store_id,
                    patch: to_document(&patch),
                }))
            }
            _ => SyncOutcome::Deliver(self.snapshot(current)),
        }
    }

    /// A full snapshot of `current`.
    fn snapshot(&self, current: &Version) -> ConfigUpdate {
        ConfigUpdate::Snapshot(ConfigSnapshot {
            config_version_id: current.id,
            store_id: self.store_id,
            document: to_document(&current.effective),
        })
    }

    /// The index of a held version in the history, if still retained.
    fn position(&self, held: ConfigVersionId) -> Option<usize> {
        self.history.iter().position(|version| version.id == held)
    }

    /// How many versions behind current an index sits.
    fn behind(&self, index: usize) -> usize {
        self.history.len().saturating_sub(1).saturating_sub(index)
    }
}

/// Serializes a [`Value`] into a [`ConfigDocument`]. A `Value` always serializes, so the error path
/// is unreachable; it degrades to an empty object rather than panicking.
fn to_document(value: &Value) -> ConfigDocument {
    match serde_json::value::to_raw_value(value) {
        Ok(raw) => ConfigDocument::new(raw),
        Err(_) => ConfigDocument::new(
            serde_json::value::to_raw_value(&Value::Object(serde_json::Map::new()))
                .unwrap_or_else(|_| unreachable!("an empty object always serializes")),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ConfigError, ConfigLevel, ConfigTree, ConfigTreeState, PublishedVersion, SyncOutcome,
    };

    use serde_json::{Value, json};

    use pos_ports::config_store::ConfigUpdate;
    use pos_proto::ids::{ConfigVersionId, StoreId};
    use pos_proto::ulid::Ulid;

    use crate::config_tree::merge::apply_merge_patch;
    use crate::config_tree::validate::{CapabilityValidator, StructuralValidator};

    fn store_id() -> StoreId {
        StoreId::new(Ulid::from_u128(0x5709))
    }

    fn version(n: u128) -> ConfigVersionId {
        ConfigVersionId::new(Ulid::from_u128(n))
    }

    /// The node keys a publish names, spelled the way a route spells them.
    fn keys<const N: usize>(names: [&str; N]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    fn document(update: &ConfigUpdate) -> Value {
        let raw = match update {
            ConfigUpdate::Snapshot(snapshot) => snapshot.document.as_json(),
            ConfigUpdate::Delta(delta) => delta.patch.as_json(),
        };
        serde_json::from_str(raw).expect("valid json document")
    }

    #[test]
    fn publishing_composes_the_layers_into_the_effective_document() {
        let mut tree = ConfigTree::new(store_id(), StructuralValidator);
        tree.publish(
            ConfigLevel::Tenant,
            json!({"currency": "VND", "tips_enabled": false}),
            version(1),
            keys(["currency", "tips_enabled"]),
        )
        .expect("tenant publishes");
        tree.publish(
            ConfigLevel::Store,
            json!({"tips_enabled": true}),
            version(2),
            keys(["tips_enabled"]),
        )
        .expect("store publishes");

        assert_eq!(
            tree.current_effective(),
            Some(&json!({"currency": "VND", "tips_enabled": true})),
            "the store level overrode the tenant level"
        );
        assert_eq!(tree.current_version(), Some(version(2)));
    }

    #[test]
    fn an_invalid_version_is_rejected_and_the_last_good_stays_current() {
        let mut tree = ConfigTree::new(store_id(), CapabilityValidator);
        tree.publish(
            ConfigLevel::Store,
            json!({"pay_first_enabled": true, "tables_enabled": false}),
            version(1),
            keys(["pay_first_enabled", "tables_enabled"]),
        )
        .expect("a coherent version publishes");

        // Now try to turn on an incompatible pair.
        let rejected = tree.publish(
            ConfigLevel::Store,
            json!({"pay_first_enabled": true, "tables_enabled": true}),
            version(2),
            keys(["pay_first_enabled", "tables_enabled"]),
        );
        assert!(matches!(rejected, Err(ConfigError::Invalid(_))));
        assert_eq!(
            tree.current_version(),
            Some(version(1)),
            "the rejected version did not become current; the last good one stayed"
        );
    }

    #[test]
    fn a_node_is_dated_by_the_version_that_last_wrote_it_not_by_the_newest_one() {
        // The finding, as a property (F6). Publishing tax must not make the menu look fresh.
        let mut tree = ConfigTree::new(store_id(), StructuralValidator);
        tree.publish(
            ConfigLevel::Store,
            json!({"menu": {"items": []}}),
            version(1),
            keys(["menu"]),
        )
        .expect("the menu publishes");
        tree.publish(
            ConfigLevel::Store,
            json!({"menu": {"items": []}, "tax": {"rates": []}}),
            version(2),
            keys(["tax"]),
        )
        .expect("the tax table publishes");

        assert_eq!(tree.current_version(), Some(version(2)));
        assert_eq!(
            tree.node_version("menu"),
            Some(version(1)),
            "the menu is still the menu published first"
        );
        assert_eq!(tree.node_version("tax"), Some(version(2)));
        assert_eq!(tree.node_version("locale"), None, "never published");
    }

    #[test]
    fn a_node_no_version_names_is_listed_with_no_version_rather_than_left_out() {
        // The pre-field case: a version deserialised from a state written before `nodes` existed
        // names nothing, and the node it published is in the effective document all the same.
        let state = ConfigTreeState {
            layers: [
                json!({}),
                json!({}),
                json!({"locale": {"currency": "VND"}}),
                json!({}),
            ],
            history: vec![PublishedVersion {
                id: version(1),
                effective: json!({"locale": {"currency": "VND"}}),
                nodes: Vec::new(),
                automatic: false,
            }],
            k: 8,
        };
        let tree = ConfigTree::from_state(store_id(), StructuralValidator, state);

        let nodes = tree.published_nodes();
        assert_eq!(
            nodes.get("locale"),
            Some(&None),
            "the node is listed, and says it does not know when — it does not claim never"
        );
        assert_eq!(nodes.len(), 1);
    }

    #[test]
    fn an_empty_node_list_deserialises_from_a_state_written_before_the_field_existed() {
        // Forward compatibility in the direction that actually happens: every config_trees row in
        // production predates this field, and a deploy that could not read them would take the
        // whole fleet's configuration with it.
        let older = r#"{"layers":[{},{},{},{}],"history":[{"id":"01ARZ3NDEKTSV4RRFFQ69G5FAV","effective":{"a":1}}],"k":8}"#;
        let state: ConfigTreeState =
            serde_json::from_str(older).expect("an older state still reads");
        assert_eq!(state.history.len(), 1);
        assert!(state.history[0].nodes.is_empty());
    }

    #[test]
    fn a_restore_names_every_node_in_the_document_it_restores() {
        let mut tree = ConfigTree::new(store_id(), StructuralValidator);
        tree.publish(
            ConfigLevel::Store,
            json!({"locale": {"currency": "VND"}, "tax": {"rates": []}}),
            version(1),
            keys(["locale", "tax"]),
        )
        .expect("publishes");
        tree.publish(
            ConfigLevel::Store,
            json!({"locale": {"currency": "JPY"}, "tax": {"rates": []}}),
            version(2),
            keys(["locale"]),
        )
        .expect("publishes");

        tree.restore(version(1), version(3)).expect("restores");

        // Both nodes are back to what version 1 held, so both are dated by the restore — a restored
        // store that still read "tax last published at version 1" would be telling the operator its
        // tax node had not moved when it had.
        assert_eq!(tree.node_version("locale"), Some(version(3)));
        assert_eq!(tree.node_version("tax"), Some(version(3)));
    }

    #[test]
    fn a_version_read_from_the_store_restores_as_a_new_current_version() {
        // A load carries only the newest versions (ADR-0306), so a rollback restores a version the
        // tree was not loaded with.
        let mut tree = ConfigTree::new(store_id(), StructuralValidator);
        tree.publish(
            ConfigLevel::Store,
            json!({"locale": {"currency": "JPY"}}),
            version(5),
            keys(["locale"]),
        )
        .expect("publishes");
        let older = PublishedVersion {
            id: version(1),
            effective: json!({"locale": {"currency": "VND"}, "tax": {"rates": []}}),
            nodes: keys(["locale"]),
            automatic: false,
        };

        let restored = tree.restore_version(&older, version(6), |_| {});

        assert_eq!(restored, version(6));
        assert_eq!(tree.current_version(), Some(version(6)));
        assert_eq!(tree.current_effective(), Some(&older.effective));
        assert_eq!(
            tree.effective(),
            older.effective,
            "flattened into the base layer"
        );
        assert_eq!(
            tree.node_version("tax"),
            Some(version(6)),
            "every node is republished"
        );
    }

    #[test]
    fn nodes_are_dated_from_the_stores_record_and_an_undated_node_says_so() {
        let mut tree = ConfigTree::new(store_id(), StructuralValidator);
        tree.publish(
            ConfigLevel::Store,
            json!({"menu": {"items": []}, "tax": {"rates": []}}),
            version(30),
            keys(["tax"]),
        )
        .expect("publishes");
        let dated = std::collections::BTreeMap::from([("menu".to_owned(), version(3))]);

        let nodes = tree.published_nodes_dated(&dated);

        assert_eq!(nodes.get("menu"), Some(&Some(version(3))));
        assert_eq!(
            nodes.get("tax"),
            Some(&None),
            "the record names no version for it"
        );
        assert_eq!(nodes.len(), 2);
    }

    #[test]
    fn a_store_with_nothing_gets_a_snapshot() {
        let mut tree = ConfigTree::new(store_id(), StructuralValidator);
        tree.publish(
            ConfigLevel::Tenant,
            json!({"a": 1}),
            version(1),
            keys(["a"]),
        )
        .expect("publish");
        match tree.update_for(None) {
            SyncOutcome::Deliver(ConfigUpdate::Snapshot(snapshot)) => {
                assert_eq!(snapshot.config_version_id, version(1));
            }
            other => panic!("expected a snapshot, got {other:?}"),
        }
    }

    #[test]
    fn a_current_store_is_told_it_is_up_to_date() {
        let mut tree = ConfigTree::new(store_id(), StructuralValidator);
        tree.publish(
            ConfigLevel::Tenant,
            json!({"a": 1}),
            version(1),
            keys(["a"]),
        )
        .expect("publish");
        assert_eq!(tree.update_for(Some(version(1))), SyncOutcome::UpToDate);
    }

    #[test]
    fn a_store_a_few_versions_behind_gets_a_delta_that_reproduces_current() {
        let mut tree = ConfigTree::new(store_id(), StructuralValidator);
        tree.publish(
            ConfigLevel::Tenant,
            json!({"a": 1, "b": 2}),
            version(1),
            keys(["a", "b"]),
        )
        .expect("v1");
        tree.publish(
            ConfigLevel::Store,
            json!({"b": 20}),
            version(2),
            keys(["b"]),
        )
        .expect("v2");
        tree.publish(
            ConfigLevel::Store,
            json!({"b": 20, "c": 3}),
            version(3),
            keys(["b", "c"]),
        )
        .expect("v3");

        match tree.update_for(Some(version(1))) {
            SyncOutcome::Deliver(update @ ConfigUpdate::Delta(_)) => {
                let ConfigUpdate::Delta(ref delta) = update else {
                    unreachable!()
                };
                assert_eq!(delta.from_config_version_id, version(1));
                assert_eq!(delta.to_config_version_id, version(3));
                // Applying the delta to v1's effective document must reproduce v3's exactly.
                let mut held = tree.effective_at(version(1)).expect("v1 retained").clone();
                apply_merge_patch(&mut held, &document(&update));
                assert_eq!(held, *tree.effective_at(version(3)).expect("v3"));
            }
            other => panic!("expected a delta, got {other:?}"),
        }
    }

    #[test]
    fn a_store_more_than_k_versions_behind_gets_a_snapshot() {
        let mut tree = ConfigTree::new(store_id(), StructuralValidator).with_k(2);
        for n in 1..=5 {
            tree.publish(ConfigLevel::Store, json!({"n": n}), version(n), keys(["n"]))
                .expect("publish");
        }
        // Holding v1 while current is v5 is 4 behind, past K=2.
        match tree.update_for(Some(version(1))) {
            SyncOutcome::Deliver(ConfigUpdate::Snapshot(snapshot)) => {
                assert_eq!(snapshot.config_version_id, version(5));
            }
            other => panic!("expected a snapshot past K, got {other:?}"),
        }
        // But holding v4 is only 1 behind, within K=2, so a delta.
        assert!(matches!(
            tree.update_for(Some(version(4))),
            SyncOutcome::Deliver(ConfigUpdate::Delta(_))
        ));
    }

    #[test]
    fn a_tree_round_trips_through_its_serializable_state() {
        let mut tree = ConfigTree::new(store_id(), StructuralValidator).with_k(7);
        tree.publish(
            ConfigLevel::Tenant,
            json!({"a": 1, "b": 2}),
            version(1),
            keys(["a", "b"]),
        )
        .expect("v1");
        tree.publish(
            ConfigLevel::Store,
            json!({"b": 20}),
            version(2),
            keys(["b"]),
        )
        .expect("v2");

        // Export, serialise, deserialise, and rebuild — as the persistence seam does.
        let state = tree.state();
        let json = serde_json::to_string(&state).expect("state serialises");
        let restored_state = serde_json::from_str(&json).expect("state round-trips");
        let restored = ConfigTree::from_state(store_id(), StructuralValidator, restored_state);

        assert_eq!(
            restored.current_version(),
            Some(version(2)),
            "the current version survives the round-trip"
        );
        assert_eq!(
            restored.current_effective(),
            Some(&json!({"a": 1, "b": 20})),
            "the effective document survives the round-trip"
        );
        // And the history is intact: a store on v1 still gets a delta, not a forced snapshot.
        assert!(matches!(
            restored.update_for(Some(version(1))),
            SyncOutcome::Deliver(ConfigUpdate::Delta(_))
        ));
    }

    #[test]
    fn a_store_holding_an_unknown_version_gets_a_snapshot() {
        let mut tree = ConfigTree::new(store_id(), StructuralValidator);
        tree.publish(
            ConfigLevel::Tenant,
            json!({"a": 1}),
            version(1),
            keys(["a"]),
        )
        .expect("publish");
        // Version 999 was never published (or has been pruned): resync whole.
        assert!(matches!(
            tree.update_for(Some(version(999))),
            SyncOutcome::Deliver(ConfigUpdate::Snapshot(_))
        ));
    }
}

#[cfg(test)]
mod country_tests {
    //! Which country a store's layers name (ADR-0318 decision 3).
    use pos_proto::locale::CountryCode;
    use serde_json::json;

    use super::published_country_of;

    #[test]
    fn the_country_is_read_from_the_layers_composed_and_a_bad_code_is_none() {
        let store_layer = [
            json!({}),
            json!({}),
            json!({ "locale": { "country_code": "vn" } }),
            json!({}),
        ];
        assert_eq!(published_country_of(&store_layer), Some(CountryCode::VN));
        // A rollback restores a version onto the Tenant layer and empties the others.
        let restored = [
            json!({ "locale": { "country_code": "VN" } }),
            json!({}),
            json!({}),
            json!({}),
        ];
        assert_eq!(published_country_of(&restored), Some(CountryCode::VN));
        let unpublished = [json!({}), json!({}), json!({}), json!({})];
        assert_eq!(published_country_of(&unpublished), None);
        let bad = [
            json!({}),
            json!({}),
            json!({ "locale": { "country_code": "VNM" } }),
            json!({}),
        ];
        assert_eq!(published_country_of(&bad), None);
    }
}
