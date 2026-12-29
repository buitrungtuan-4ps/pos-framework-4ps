// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The few settings a guest's request is judged by, held while the store's published version stands.
//!
//! A guest page reads its menu again every few seconds and follows an order, and each of those reads asks
//! whether the store takes guests now. The answer is in a few small nodes of a document that also holds the
//! whole menu. So a request reads the store's current version alone, one short row
//! ([ADR-0306](../../../docs/adr/0306-config-history-lives-in-its-own-table-and-an-up-to-date-poll-reads-only-the-head.md)
//! decision 4), and takes the nodes from here when it is the version they were read at.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use pos_proto::ids::{ConfigVersionId, StoreId, TenantId};
use serde_json::{Map, Value};

use crate::config_tree::{CapabilityValidator, ConfigTree, ConfigTreeStore};

/// The nodes kept of a store's document. A guest route that asks these settings about another node must add
/// it here; the menu is built from the whole document, read when it is built.
const KEPT: [&str; 5] = [
    pos_cloud_config::qr_ordering::SWITCH,
    pos_proto::qr::PublishedQr::NODE,
    pos_proto::order_relay::PublishedOrderRelay::NODE,
    "locale",
    "reason_codes",
];

/// The most stores held. Each is a few kilobytes, so this is a few megabytes.
const STORES: usize = 4_096;

/// A store's kept nodes, as one document, and the version they were published in.
#[derive(Clone, Debug)]
pub(crate) struct Published {
    pub(crate) version: ConfigVersionId,
    pub(crate) nodes: Arc<Value>,
}

/// The stores held, and their keys oldest first.
type Held = (
    HashMap<(TenantId, StoreId), Published>,
    VecDeque<(TenantId, StoreId)>,
);

/// The kept nodes of each store asked about, at most [`STORES`]; clones share one set.
#[derive(Clone, Debug, Default)]
pub(crate) struct PublishedNodes {
    held: Arc<Mutex<Held>>,
}

impl PublishedNodes {
    /// The store's kept nodes as published now; `None` when it has published nothing or cannot be read.
    pub(crate) async fn read<T: ConfigTreeStore + Sync>(
        &self,
        config_trees: &T,
        tenant: TenantId,
        store: StoreId,
    ) -> Option<Published> {
        let current = config_trees.head(tenant, store).await.ok()??.version?;
        let held = self
            .held
            .lock()
            .ok()
            .and_then(|held| held.0.get(&(tenant, store)).cloned())
            .filter(|held| held.version == current);
        if held.is_some() {
            return held;
        }
        let (version, document) = document(config_trees, tenant, store).await?;
        let nodes: Map<String, Value> = KEPT
            .iter()
            .filter_map(|&key| Some((key.to_owned(), document.get(key)?.clone())))
            .collect();
        let published = Published {
            version,
            nodes: Arc::new(Value::Object(nodes)),
        };
        self.hold((tenant, store), published.clone());
        Some(published)
    }

    fn hold(&self, key: (TenantId, StoreId), published: Published) {
        let Ok(mut held) = self.held.lock() else {
            return;
        };
        let (stores, order) = &mut *held;
        if stores.insert(key, published).is_none() {
            order.push_back(key);
        }
        if stores.len() > STORES
            && let Some(oldest) = order.pop_front()
        {
            stores.remove(&oldest);
        }
    }
}

/// A store's whole effective document and the version it is; `None` when it has published nothing or cannot be
/// read.
pub(crate) async fn document<T: ConfigTreeStore>(
    config_trees: &T,
    tenant: TenantId,
    store: StoreId,
) -> Option<(ConfigVersionId, Value)> {
    let state = config_trees.load(tenant, store).await.ok()??.record;
    let tree = ConfigTree::from_state(store, CapabilityValidator, state);
    Some((tree.current_version()?, tree.current_effective()?.clone()))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use pos_proto::ids::{ConfigVersionId, StoreId, TenantId};
    use pos_proto::ulid::Ulid;
    use serde_json::json;

    use super::{Published, PublishedNodes, STORES};

    #[test]
    fn the_stores_held_are_bounded_and_the_oldest_goes_first() {
        let nodes = PublishedNodes::default();
        let tenant = TenantId::new(Ulid::from_u128(1));
        let key = |n: usize| {
            let n = u128::try_from(n).expect("small");
            (tenant, StoreId::new(Ulid::from_u128(n)))
        };
        let published = Published {
            version: ConfigVersionId::new(Ulid::from_u128(1)),
            nodes: Arc::new(json!({})),
        };
        for n in 0..=STORES {
            nodes.hold(key(n), published.clone());
        }
        nodes.hold(key(STORES), published);
        let held = nodes.held.lock().expect("lock");
        assert_eq!((held.0.len(), held.1.len()), (STORES, STORES));
        assert!(!held.0.contains_key(&key(0)));
        assert!(held.0.contains_key(&key(STORES)));
    }
}
