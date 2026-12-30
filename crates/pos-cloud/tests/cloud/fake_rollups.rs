// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The in-memory rollup store.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use pos_cloud::dashboard::{RollupError, StoredRollups, WholeRollup};
use pos_cloud_reports::types::StoreRevenue;
use pos_proto::ids::{StoreId, TenantId};

/// The materialised rollup read model, keyed by `(tenant, store)` exactly as the real table.
#[derive(Clone, Default)]
pub(crate) struct FakeRollups {
    rows: Arc<Mutex<HashMap<(TenantId, StoreId), StoredRollups>>>,
}

impl WholeRollup for FakeRollups {
    async fn load(&self, tenant: TenantId, store: StoreId) -> Result<StoredRollups, RollupError> {
        Ok(self
            .rows
            .lock()
            .expect("lock")
            .get(&(tenant, store))
            .cloned()
            .unwrap_or_default())
    }

    async fn save(
        &self,
        tenant: TenantId,
        store: StoreId,
        rollups: &StoredRollups,
    ) -> Result<(), RollupError> {
        self.rows
            .lock()
            .expect("lock")
            .insert((tenant, store), rollups.clone());
        Ok(())
    }

    fn stores_revenue(&self, tenant: TenantId) -> Vec<StoreRevenue> {
        let rows = self.rows.lock().expect("lock");
        rows.iter()
            .filter(|((of, _), _)| *of == tenant)
            .map(|((_, store), rollups)| StoreRevenue {
                store_id: store.to_string(),
                name: store.to_string(),
                currency_code: "VND".to_owned(),
                bills: 1,
                net: rollups.revenue.values().map(|day| day.net).sum(),
            })
            .collect()
    }
}
