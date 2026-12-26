// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `PostgresConfigDrafts` holds the `ConfigDrafts` contract against a real PostgreSQL (ADR-0331,
//! migration 0132).
//!
//! Gated behind the `integration` feature, off by default, with the database the `store-postgres`
//! suite uses:
//!
//! ```text
//! DATABASE_URL="host=localhost port=5432 user=pos password=pos dbname=poscloud" \
//!     cargo test -p pos-cloud-config --features integration --test config_drafts_postgres
//! ```

#![cfg(feature = "integration")]

mod draft_contract;

use store_postgres::PostgresStore;

#[tokio::test]
async fn postgres_drafts_hold_the_draft_contract() {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL names the test database");
    let store = PostgresStore::connect(&url).expect("connect");
    store.migrate().await.expect("migrate");
    // A fresh high half for this run's ids, so an earlier run's rows are never read.
    let random = pos_cloud_api::console::mint_ulid(1)
        .expect("OS entropy")
        .to_u128();
    let seed = (random & u128::from(u64::MAX)) << 64;
    draft_contract::holds(&store.config_drafts(), seed).await;
}
