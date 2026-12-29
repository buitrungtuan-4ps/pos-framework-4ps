// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! `PostgresPeopleRepublishes` holds the
//! [`PeopleRepublishStore`](pos_cloud::people_republish::PeopleRepublishStore) contract against a
//! real PostgreSQL: the same rules `tests/cloud.rs` holds the in-memory queue to, run through the
//! cloud's own conversion of the adapter's rows.
//!
//! Gated behind the `integration` feature, off by default, with the database the `store-postgres`
//! suite uses:
//!
//! ```text
//! DATABASE_URL="host=localhost port=5432 user=pos password=pos dbname=poscloud" \
//!     cargo test -p pos-cloud --features integration --test people_republish_store_postgres
//! ```
//!
//! The run truncates nothing: every id it writes is fresh, tenant ids included, so it reads only its
//! own rows from a database that keeps an earlier run's, and it clears the rows it queued.

#![cfg(feature = "integration")]

mod people_republish_contract;

use std::sync::Arc;

use pos_cloud::audit::{AuditRecorder, NoopAuditRecorder};
use pos_cloud::clock::SystemClock;
use pos_cloud::config_tree::{ConfigLevel, ConfigTreeStore};
use pos_cloud::people::{
    AssignmentId, AssignmentScope, AssignmentStore, EmployeeId, EmployeeStore, NewAssignment,
    NewEmployee, NewRoleTemplate, RoleTemplateId, RoleTemplateStore,
};
use pos_cloud::people_republish::drain;
use pos_cloud::registry::{EntityStatus, RegistryStore, StoreRecord};
use pos_cloud_api::version::UpdateOutcome;
use pos_cloud_config::publish::publish_config_nodes;
use pos_cloud_people::routes::{
    StorePeople, StorePeoplePublisher, permissions_nodes, store_locale,
};
use pos_proto::ids::{StoreId, TenantId};
use pos_proto::ulid::Ulid;
use store_postgres::{PostgresPeople, PostgresStore};

#[tokio::test]
async fn the_postgres_queue_holds_the_people_republish_contract() {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL names the test database");
    let store = PostgresStore::connect(&url).expect("connect");
    // The schema, idempotently, as a boot applies it.
    store.migrate().await.expect("migrate");
    let mut entropy = [0_u8; 8];
    getrandom::fill(&mut entropy).expect("OS entropy");
    // A fresh high half for this run's ids; the low half is the contract's own small numbers.
    let seed = u128::from(u64::from_be_bytes(entropy)) << 64;
    people_republish_contract::holds(&store.people_republishes(), seed).await;
}

/// A role that grants one thing.
async fn a_role(people: &PostgresPeople, tenant_id: TenantId, id: Ulid) -> RoleTemplateId {
    let role_template_id = RoleTemplateId::new(id);
    let template = NewRoleTemplate {
        role_template_id,
        tenant_id,
        name: "Test role".to_owned(),
        permissions: vec!["sales.order.create".to_owned()],
        permissions_with_approval: Vec::new(),
        discount_ceiling_minor: None,
        discount_ceilings: Vec::new(),
    };
    RoleTemplateStore::create(people, &template)
        .await
        .expect("a role");
    role_template_id
}

/// ADR-0362, amendment 1, over the real tables: an archived store's configuration names nobody, whoever
/// publishes to it, and a restored one names whoever is assigned there now, even when only the queue is
/// left to publish it.
#[tokio::test]
async fn an_archived_store_names_no_staff_and_a_restored_one_names_the_live_ones() {
    let url = std::env::var("DATABASE_URL").expect("DATABASE_URL names the test database");
    let database = PostgresStore::connect(&url).expect("connect");
    database.migrate().await.expect("migrate");
    let id = || pos_cloud_api::console::mint_ulid(1_800_000_000_000).expect("OS entropy");
    let (tenant, store) = (TenantId::new(id()), StoreId::new(id()));
    let (registry, people, trees) = (
        database.registry(),
        database.people(),
        database.config_trees(),
    );
    let audit: Arc<dyn AuditRecorder> = Arc::new(NoopAuditRecorder);

    let mut record = StoreRecord {
        store_id: store,
        tenant_id: tenant,
        brand_id: None,
        name: "Test store".to_owned(),
        status: EntityStatus::Active,
    };
    let mut at = registry.create_store(&record).await.expect("a store");
    let role = a_role(&people, tenant, id()).await;
    // Assigned to every store, so nothing would tell an archived one when they leave.
    let hire = async |code: &str| {
        let employee_id = EmployeeId::new(id());
        let new = NewEmployee {
            employee_id,
            tenant_id: tenant,
            code: code.to_owned(),
            name: format!("Fake {code}"),
        };
        EmployeeStore::create(&people, &new)
            .await
            .expect("a person");
        EmployeeStore::set_pin(&people, tenant, employee_id, "$argon2id$fake")
            .await
            .expect("a PIN");
        let assignment = NewAssignment {
            assignment_id: AssignmentId::new(id()),
            tenant_id: tenant,
            employee_id,
            scope: AssignmentScope::Tenant,
            role_template_id: role,
        };
        AssignmentStore::assign(&people, &assignment)
            .await
            .expect("assigned");
    };
    let publish = async || {
        let locale = store_locale(&trees, tenant, store).await.expect("a locale");
        let (nodes, _) = permissions_nodes(&people, tenant, store, locale)
            .await
            .expect("compiles");
        publish_config_nodes(
            &trees,
            &SystemClock,
            tenant,
            store,
            ConfigLevel::Store,
            nodes,
        )
        .await
        .expect("publishes");
    };
    let staff = async || {
        let tree = trees.load(tenant, store).await.expect("load");
        let tree = tree.expect("a tree").record;
        // What is stored, layers and version alike, and not only what the store is sent.
        let all = serde_json::to_string(&tree).expect("json");
        let codes = |text: &str| ["T01", "T02"].map(|code| text.contains(code));
        (codes(&all), all.contains("argon2id"))
    };
    hire("T01").await;
    publish().await;
    assert_eq!(staff().await, ([true, false], true));

    let mut set = async |status| {
        record.status = status;
        let set = registry.update_store(&record, &at).await.expect("answers");
        let UpdateOutcome::Updated(version) = set else {
            panic!("the write applies: {set:?}");
        };
        at = version;
    };
    set(EntityStatus::Archived).await;
    let publisher = StorePeoplePublisher {
        people: people.clone(),
        config_trees: trees.clone(),
        clock: SystemClock,
        audit: Arc::clone(&audit),
    };
    assert!(publisher.settle(tenant, store).await);
    assert_eq!(staff().await, ([false, false], false));
    hire("T02").await;
    publish().await;
    assert_eq!(staff().await, ([false, false], false), "whoever publishes");

    // Restored, and the request's own publish never ran: the queue the write left does it.
    set(EntityStatus::Active).await;
    let queue = database.people_republishes();
    let drained = drain(&queue, &people, &trees, &audit, &SystemClock).await;
    assert_eq!(drained.expect("drains").failed, 0);
    assert_eq!(staff().await, ([true, true], true));
}
