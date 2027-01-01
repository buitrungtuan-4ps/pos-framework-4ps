// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Wiring pos-cloud-config's persistence seams to their `store-postgres` tables: the
//! `ConfigTreeStore` ([ADR-0033](../../../docs/adr/0033-config-tree.md)), the `RegistryStore`
//! ([ADR-0065](../../../docs/adr/0065-cloud-org-registry.md)), the `SettingsStore` and the
//! `DataMigrations` record.
//!
//! Moved out of `pos-cloud`'s `persistence.rs` with the traits (ADR-0170 decision 4): a trait can be
//! implemented for another crate's type only in the trait's own crate. The SQL stays in
//! `store-postgres`. The registry's id parsers and the two conditional-write translations are `pub`,
//! because `pos-cloud`'s own impls use them too.

mod store_groups;

use store_postgres::{
    BrandRow, DeviceRow, KeptVersions, PostgresConfigTrees, PostgresRegistry, PostgresSettings,
    RowUpdate, SettingSlot, StoreOrder, StoreRow, TenantRow,
};

use pos_cloud_api::paged::ListFilter;
use pos_cloud_api::paging::{Page, PageRequest};
use pos_ports::PortError;

use pos_proto::ids::{ConfigVersionId, DeviceId, EventId, StoreId, TenantId};
use pos_proto::locale::CountryCode;
use pos_proto::settings::SettingScope;
use pos_proto::time::Timestamp;
use pos_proto::ulid::Ulid;
use pos_proto::wire_enum::WireEnum as _;

use std::collections::BTreeMap;

use pos_proto::config_history::PublishedConfigHistory;

use crate::config_tree::{
    ConfigStoreError, ConfigTreeState, ConfigTreeStore, PrintAgentStanding, PublishedVersion,
    TreeHead, VersionLookup, merge::merge_layers, published_country_of, store::field_of,
};
use crate::registry::{
    BrandId, BrandRecord, DeviceRecord, EntityStatus, RegistryStore, RegistryStoreError,
    StoreRecord, StoreSort, TenantRecord,
};
use crate::settings::{SettingValue, SettingsStore, SettingsStoreError};
use crate::version::{CreateOutcome, UpdateOutcome, Version, Versioned};

/// A store failure as the config-tree seam's error.
fn store_error(error: &PortError) -> ConfigStoreError {
    ConfigStoreError::new(error.to_string())
}

/// A stored document, decoded.
fn decode<T: serde::de::DeserializeOwned>(json: &str) -> Result<T, ConfigStoreError> {
    serde_json::from_str(json).map_err(|error| {
        ConfigStoreError::new(format!("decoding the stored config tree failed: {error}"))
    })
}

/// A stored version id, parsed.
fn parse_version_id(text: &str) -> Result<ConfigVersionId, ConfigStoreError> {
    text.parse::<Ulid>()
        .map(ConfigVersionId::new)
        .map_err(|_| ConfigStoreError::new("a stored config version id is not a ULID"))
}

/// A loaded tree row, decoded, with the version it was read at.
fn decode_tree(
    loaded: Option<(String, String)>,
) -> Result<Option<Versioned<ConfigTreeState>>, ConfigStoreError> {
    loaded
        .map(|(json, version)| Ok(Versioned::new(decode(&json)?, Version::new(version))))
        .transpose()
}

/// Which versions a save keeps (ADR-0368 decision 2): the *K* + 1 newest a delta needs, and as many a person
/// published as the store's `config_history.versions_kept` says in the version being saved. `None`, keep
/// everything, for a tree that has published nothing.
fn versions_kept(state: &ConfigTreeState) -> Option<KeptVersions> {
    let head = state.history.last()?;
    Some(KeptVersions {
        newest: u32::try_from(state.k.saturating_add(1)).unwrap_or(u32::MAX),
        by_a_person: PublishedConfigHistory::of(&head.effective).versions_kept(),
    })
}

impl ConfigTreeStore for PostgresConfigTrees {
    async fn published_countries(
        &self,
        tenant: TenantId,
        stores: &[StoreId],
    ) -> Result<Vec<(StoreId, CountryCode)>, ConfigStoreError> {
        let rows: BTreeMap<String, String> = self
            .load_layers(tenant, "locale")
            .await
            .map_err(|error| ConfigStoreError::new(error.to_string()))?
            .into_iter()
            .collect();
        // A row whose layers do not decode names no country, as a tree with no `locale` does: one
        // bad row must not refuse a settings write for every other store.
        Ok(stores
            .iter()
            .filter_map(|store| {
                let layers = rows.get(&store.to_string())?;
                let layers: [serde_json::Value; 4] = serde_json::from_str(layers).ok()?;
                published_country_of(&layers).map(|country| (*store, country))
            })
            .collect())
    }

    async fn running_field(
        &self,
        tenant: TenantId,
        stores: &[StoreId],
        (node, field): (&str, &str),
    ) -> Result<Vec<(StoreId, Option<serde_json::Value>)>, ConfigStoreError> {
        let rows: BTreeMap<String, String> = self
            .load_layers(tenant, node)
            .await
            .map_err(|error| store_error(&error))?
            .into_iter()
            .collect();
        let mut running = Vec::with_capacity(stores.len());
        for store in stores {
            if let Some(layers) = rows.get(&store.to_string()) {
                let [tenant, brand, own, device]: [serde_json::Value; 4] = decode(layers)?;
                let runs = merge_layers(&[&tenant, &brand, &own, &device]);
                running.push((*store, field_of(&runs, node, field)));
            }
        }
        Ok(running)
    }

    async fn load(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> Result<Option<Versioned<ConfigTreeState>>, ConfigStoreError> {
        decode_tree(
            self.load_state(tenant, store)
                .await
                .map_err(|error| store_error(&error))?,
        )
    }

    async fn load_for_sync(
        &self,
        tenant: TenantId,
        store: StoreId,
        held: Option<ConfigVersionId>,
    ) -> Result<Option<Versioned<ConfigTreeState>>, ConfigStoreError> {
        let held = held.map(|version| version.to_string());
        let loaded = self
            .load_state_for_sync(tenant, store, held.as_deref())
            .await
            .map_err(|error| store_error(&error))?;
        decode_tree(loaded)
    }

    async fn head(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> Result<Option<TreeHead>, ConfigStoreError> {
        let Some(head) = self
            .head_version(tenant, store)
            .await
            .map_err(|error| store_error(&error))?
        else {
            return Ok(None);
        };
        Ok(Some(TreeHead {
            version: head.as_deref().map(parse_version_id).transpose()?,
        }))
    }

    async fn version_ids(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> Result<Option<Vec<ConfigVersionId>>, ConfigStoreError> {
        self.stored_version_ids(tenant, store)
            .await
            .map_err(|error| store_error(&error))?
            .map(|ids| ids.iter().map(|id| parse_version_id(id)).collect())
            .transpose()
    }

    async fn version(
        &self,
        tenant: TenantId,
        store: StoreId,
        version_id: ConfigVersionId,
    ) -> Result<VersionLookup, ConfigStoreError> {
        let id = version_id.to_string();
        Ok(
            match self
                .stored_version(tenant, store, &id)
                .await
                .map_err(|error| store_error(&error))?
            {
                None => VersionLookup::NoTree,
                Some(None) => VersionLookup::Missing,
                Some(Some(stored)) => VersionLookup::Found(PublishedVersion {
                    id: version_id,
                    effective: decode(&stored.effective_json)?,
                    nodes: decode(&stored.nodes_json)?,
                    automatic: false,
                }),
            },
        )
    }

    async fn node_versions(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> Result<Option<BTreeMap<String, ConfigVersionId>>, ConfigStoreError> {
        let Some(json) = self
            .stored_node_versions(tenant, store)
            .await
            .map_err(|error| store_error(&error))?
        else {
            return Ok(None);
        };
        let named: BTreeMap<String, String> = decode(&json)?;
        named
            .into_iter()
            .map(|(node, id)| Ok((node, parse_version_id(&id)?)))
            .collect::<Result<_, ConfigStoreError>>()
            .map(Some)
    }

    async fn save(
        &self,
        tenant: TenantId,
        store: StoreId,
        state: &ConfigTreeState,
        expected: Option<&Version>,
    ) -> Result<UpdateOutcome, ConfigStoreError> {
        let json = serde_json::to_string(state).map_err(|error| {
            ConfigStoreError::new(format!("encoding the config tree failed: {error}"))
        })?;
        let kept = versions_kept(state);
        let outcome = self
            .save_state_keeping(tenant, store, &json, expected.map(Version::as_str), kept)
            .await
            .map(update_outcome)
            .map_err(|error| ConfigStoreError::new(error.to_string()))?;
        // Committed: `save_state_keeping` commits its one transaction before it returns. A lost race
        // wrote nothing and tells nothing (ADR-0195).
        if let (UpdateOutcome::Updated(_), Some(saved), Some(head)) =
            (&outcome, self.saved(), state.history.last())
        {
            saved.notify(tenant, store, head.id);
        }
        Ok(outcome)
    }

    async fn record_store_seen(
        &self,
        tenant: TenantId,
        store: StoreId,
        held_version: Option<ConfigVersionId>,
        seen_at: Timestamp,
    ) -> Result<(), ConfigStoreError> {
        let held = held_version.map(|version| version.to_string());
        self.record_seen(
            tenant,
            store,
            held.as_deref(),
            seen_at.as_milliseconds_since_epoch(),
        )
        .await
        .map_err(|error| ConfigStoreError::new(error.to_string()))
    }

    async fn record_package_beat(
        &self,
        tenant: TenantId,
        store: StoreId,
        seen_at: Timestamp,
        beat: &crate::config_tree::PackageBeat,
    ) -> Result<(), ConfigStoreError> {
        let refused = beat.refused.as_ref().map(|refused| {
            (
                refused.config_version_id.as_str(),
                refused.package_version_id.as_deref(),
                refused.reason.as_str(),
            )
        });
        PostgresConfigTrees::record_package_beat(
            self,
            tenant,
            store,
            seen_at.as_milliseconds_since_epoch(),
            beat.package_version_id.as_deref(),
            refused,
        )
        .await
        .map_err(|error| ConfigStoreError::new(error.to_string()))
    }

    async fn record_config_wake_beat(
        &self,
        tenant: TenantId,
        store: StoreId,
        seen_at: Timestamp,
        beat: &crate::config_tree::ConfigWakeBeat,
    ) -> Result<(), ConfigStoreError> {
        let ms = |ms: Option<u64>| ms.map(|ms| i64::try_from(ms).unwrap_or(i64::MAX));
        let row = store_postgres::ConfigWakeRow {
            delivery: &beat.delivery,
            samples: i32::try_from(beat.samples).unwrap_or(i32::MAX),
            p95_ms: ms(beat.p95_ms),
            max_ms: ms(beat.max_ms),
        };
        let seen_at_ms = seen_at.as_milliseconds_since_epoch();
        PostgresConfigTrees::record_config_wake_beat(self, tenant, store, seen_at_ms, row)
            .await
            .map_err(|error| ConfigStoreError::new(error.to_string()))
    }

    async fn record_device_reads_beat(
        &self,
        tenant: TenantId,
        store: StoreId,
        seen_at: Timestamp,
        reads: &[crate::config_tree::DeviceReadBeat],
    ) -> Result<(), ConfigStoreError> {
        let json = serde_json::to_string(reads)
            .map_err(|error| ConfigStoreError::new(error.to_string()))?;
        let seen_at_ms = seen_at.as_milliseconds_since_epoch();
        PostgresConfigTrees::record_device_reads_beat(self, tenant, store, seen_at_ms, &json)
            .await
            .map_err(|error| ConfigStoreError::new(error.to_string()))
    }

    async fn record_country_beat(
        &self,
        tenant: TenantId,
        store: StoreId,
        seen_at: Timestamp,
        beat: &crate::config_tree::CountryBeat,
    ) -> Result<(), ConfigStoreError> {
        let json = serde_json::to_string(beat)
            .map_err(|error| ConfigStoreError::new(error.to_string()))?;
        let seen_at_ms = seen_at.as_milliseconds_since_epoch();
        PostgresConfigTrees::record_country_beat(self, (tenant, store), seen_at_ms, &json)
            .await
            .map_err(|error| ConfigStoreError::new(error.to_string()))
    }

    async fn country_beat(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> Result<Option<crate::config_tree::CountryBeat>, ConfigStoreError> {
        let json = PostgresConfigTrees::country_report(self, (tenant, store))
            .await
            .map_err(|error| ConfigStoreError::new(error.to_string()))?;
        // A report that no longer parses is one nobody made: it says nothing.
        Ok(json.and_then(|json| serde_json::from_str(&json).ok()))
    }

    async fn record_disk_beat(
        &self,
        tenant: TenantId,
        store: StoreId,
        seen_at: Timestamp,
        beat: &crate::config_tree::DiskBeat,
    ) -> Result<(), ConfigStoreError> {
        // `DiskBeat::is_bounded` was checked at the route, so both fit a `bigint`.
        let bytes = |value: u64| i64::try_from(value).unwrap_or(i64::MAX);
        PostgresConfigTrees::record_disk_beat(
            self,
            (tenant, store),
            seen_at.as_milliseconds_since_epoch(),
            (bytes(beat.free_bytes), bytes(beat.total_bytes)),
        )
        .await
        .map_err(|error| ConfigStoreError::new(error.to_string()))
    }

    async fn record_all_sent(
        &self,
        tenant: TenantId,
        store: StoreId,
        sent_until: Timestamp,
        last_event_id: Option<EventId>,
    ) -> Result<(), ConfigStoreError> {
        let until = sent_until.as_milliseconds_since_epoch();
        PostgresConfigTrees::record_all_sent(self, (tenant, store), until, last_event_id)
            .await
            .map_err(|error| ConfigStoreError::new(error.to_string()))
    }

    async fn record_store_lan_beat(
        &self,
        tenant: TenantId,
        store: StoreId,
        seen_at: Timestamp,
        beat: &crate::config_tree::StoreLanBeat,
    ) -> Result<(), ConfigStoreError> {
        // `StoreLanBeat::is_bounded` was checked at the route, so both fit an `integer`.
        let count = |value: u32| i32::try_from(value).unwrap_or(i32::MAX);
        PostgresConfigTrees::record_store_lan_beat(
            self,
            (tenant, store),
            seen_at.as_milliseconds_since_epoch(),
            (count(beat.http), count(beat.https)),
        )
        .await
        .map_err(|error| ConfigStoreError::new(error.to_string()))
    }

    async fn record_store_heartbeat(
        &self,
        tenant: TenantId,
        store: StoreId,
        seen_at: Timestamp,
        outbox_depth: Option<u64>,
        lease_generation: Option<u64>,
        print_agents: Option<Vec<PrintAgentStanding>>,
    ) -> Result<(), ConfigStoreError> {
        // A depth past `i64::MAX` is not reachable from a store's log, but saturating beats a panic
        // and beats dropping the heartbeat: the column is `bigint`, so this is the widest it holds.
        let depth = outbox_depth.map(|depth| i64::try_from(depth).unwrap_or(i64::MAX));
        // Same rule for the generation, and just as unreachable: a store issues a handful of leases
        // in its life, and `LeaseGeneration::next` saturates rather than wrapping (ADR-0049).
        let generation = lease_generation.map(|value| i64::try_from(value).unwrap_or(i64::MAX));
        // Encoded here rather than in the adapter, so `store-postgres` keeps knowing nothing about
        // what the JSON it moves means. An encode that fails cannot happen for two strings and a
        // number, but it is reported rather than silently dropping the standings: a beat that
        // silently omitted them would read as "did not look" and leave a stale list on the console.
        let print_agents = print_agents
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(|error| ConfigStoreError::new(error.to_string()))?;
        self.record_heartbeat(
            tenant,
            store,
            seen_at.as_milliseconds_since_epoch(),
            depth,
            generation,
            print_agents,
        )
        .await
        .map_err(|error| ConfigStoreError::new(error.to_string()))
    }
}

// --- The org registry (ADR-0065) ---------------------------------------------------------------

/// Parses a tenant id the registry stored.
///
/// # Errors
///
/// [`RegistryStoreError`] if a stored tenant id is not a ULID.
pub fn parse_registry_tenant(text: &str) -> Result<TenantId, RegistryStoreError> {
    text.parse::<Ulid>().map(TenantId::new).map_err(|_ignored| {
        RegistryStoreError::new(format!("a registry tenant id is not a ULID: {text}"))
    })
}

fn parse_registry_brand(text: &str) -> Result<BrandId, RegistryStoreError> {
    text.parse::<Ulid>().map(BrandId::new).map_err(|_ignored| {
        RegistryStoreError::new(format!("a registry brand id is not a ULID: {text}"))
    })
}

/// Parses a store id the registry stored.
///
/// # Errors
///
/// [`RegistryStoreError`] if a stored store id is not a ULID.
pub fn parse_registry_store(text: &str) -> Result<StoreId, RegistryStoreError> {
    text.parse::<Ulid>().map(StoreId::new).map_err(|_ignored| {
        RegistryStoreError::new(format!("a registry store id is not a ULID: {text}"))
    })
}

fn parse_registry_device(text: &str) -> Result<DeviceId, RegistryStoreError> {
    text.parse::<Ulid>().map(DeviceId::new).map_err(|_ignored| {
        RegistryStoreError::new(format!("a registry device id is not a ULID: {text}"))
    })
}

fn tenant_record(row: TenantRow) -> Result<Versioned<TenantRecord>, RegistryStoreError> {
    let version = Version::new(row.version);
    Ok(Versioned::new(
        TenantRecord {
            tenant_id: parse_registry_tenant(&row.tenant_id)?,
            name: row.name,
            status: EntityStatus::from_db(&row.status),
        },
        version,
    ))
}

fn brand_record(row: BrandRow) -> Result<Versioned<BrandRecord>, RegistryStoreError> {
    let version = Version::new(row.version);
    Ok(Versioned::new(
        BrandRecord {
            brand_id: parse_registry_brand(&row.brand_id)?,
            tenant_id: parse_registry_tenant(&row.tenant_id)?,
            name: row.name,
            status: EntityStatus::from_db(&row.status),
        },
        version,
    ))
}

fn store_record(row: StoreRow) -> Result<Versioned<StoreRecord>, RegistryStoreError> {
    let brand_id = match row.brand_id {
        Some(text) => Some(parse_registry_brand(&text)?),
        None => None,
    };
    let version = Version::new(row.version);
    Ok(Versioned::new(
        StoreRecord {
            store_id: parse_registry_store(&row.store_id)?,
            tenant_id: parse_registry_tenant(&row.tenant_id)?,
            brand_id,
            name: row.name,
            status: EntityStatus::from_db(&row.status),
        },
        version,
    ))
}

fn device_record(row: DeviceRow) -> Result<Versioned<DeviceRecord>, RegistryStoreError> {
    let version = Version::new(row.version);
    Ok(Versioned::new(
        DeviceRecord {
            device_id: parse_registry_device(&row.device_id)?,
            tenant_id: parse_registry_tenant(&row.tenant_id)?,
            store_id: parse_registry_store(&row.store_id)?,
            name: row.name,
            kind: row.kind,
            status: EntityStatus::from_db(&row.status),
        },
        version,
    ))
}

/// Carries the adapter's conditional-write result across the seam
/// ([ADR-0094](../../../docs/adr/0094-console-optimistic-concurrency.md)).
///
/// The two types are deliberately separate rather than one shared enum: `RowUpdate` names a
/// database row and `UpdateOutcome` names a seam's answer, and this crate is the only place that
/// knows both. Collapsing them would put a `store-postgres` type in the seam every fork has to
/// implement. One function serves every seam — the translation does not vary by entity, and a copy
/// per store would be a copy that can drift.
#[must_use]
pub fn update_outcome(update: RowUpdate) -> UpdateOutcome {
    match update {
        RowUpdate::Updated(version) => UpdateOutcome::Updated(Version::new(version)),
        RowUpdate::VersionMismatch => UpdateOutcome::VersionMismatch,
        RowUpdate::NotFound => UpdateOutcome::NotFound,
    }
}

/// Translates an insert's `Option<version>` into the seam's [`CreateOutcome`].
///
/// The `None` comes from `ON CONFLICT DO NOTHING ... RETURNING` writing nothing, which is
/// `store-postgres`'s way of saying the key was taken. Kept beside [`update_outcome`] and for the
/// same reason: this crate is the only place that knows both vocabularies, and one function per
/// seam would be a copy that can drift.
#[must_use]
pub fn create_outcome(inserted: Option<String>) -> CreateOutcome {
    inserted.map_or(CreateOutcome::AlreadyExists, |version| {
        CreateOutcome::Created(Version::new(version))
    })
}

impl RegistryStore for PostgresRegistry {
    async fn create_tenant(&self, tenant: &TenantRecord) -> Result<Version, RegistryStoreError> {
        self.insert_tenant(&tenant.tenant_id.to_string(), &tenant.name)
            .await
            .map(Version::new)
            .map_err(|error| RegistryStoreError::new(error.to_string()))
    }

    async fn list_tenants(&self) -> Result<Vec<Versioned<TenantRecord>>, RegistryStoreError> {
        let rows = self
            .fetch_tenants()
            .await
            .map_err(|error| RegistryStoreError::new(error.to_string()))?;
        rows.into_iter().map(tenant_record).collect()
    }

    async fn update_tenant(
        &self,
        tenant: &TenantRecord,
        expected: &Version,
    ) -> Result<UpdateOutcome, RegistryStoreError> {
        self.set_tenant(
            &tenant.tenant_id.to_string(),
            &tenant.name,
            tenant.status.as_str(),
            expected.as_str(),
        )
        .await
        .map(update_outcome)
        .map_err(|error| RegistryStoreError::new(error.to_string()))
    }

    async fn create_brand(&self, brand: &BrandRecord) -> Result<Version, RegistryStoreError> {
        self.insert_brand(
            &brand.brand_id.to_string(),
            &brand.tenant_id.to_string(),
            &brand.name,
        )
        .await
        .map(Version::new)
        .map_err(|error| RegistryStoreError::new(error.to_string()))
    }

    async fn list_brands(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<Versioned<BrandRecord>>, RegistryStoreError> {
        let rows = self
            .fetch_brands(&tenant_id.to_string())
            .await
            .map_err(|error| RegistryStoreError::new(error.to_string()))?;
        rows.into_iter().map(brand_record).collect()
    }

    async fn update_brand(
        &self,
        brand: &BrandRecord,
        expected: &Version,
    ) -> Result<UpdateOutcome, RegistryStoreError> {
        self.set_brand(
            &brand.tenant_id.to_string(),
            &brand.brand_id.to_string(),
            &brand.name,
            brand.status.as_str(),
            expected.as_str(),
        )
        .await
        .map(update_outcome)
        .map_err(|error| RegistryStoreError::new(error.to_string()))
    }

    async fn create_store(&self, store: &StoreRecord) -> Result<Version, RegistryStoreError> {
        let brand = store.brand_id.map(|brand_id| brand_id.to_string());
        self.insert_store(
            &store.store_id.to_string(),
            &store.tenant_id.to_string(),
            brand.as_deref(),
            &store.name,
        )
        .await
        .map(Version::new)
        .map_err(|error| RegistryStoreError::new(error.to_string()))
    }

    async fn list_stores(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<Versioned<StoreRecord>>, RegistryStoreError> {
        let rows = self
            .fetch_stores(&tenant_id.to_string())
            .await
            .map_err(|error| RegistryStoreError::new(error.to_string()))?;
        rows.into_iter().map(store_record).collect()
    }

    async fn list_stores_page(
        &self,
        tenant_id: TenantId,
        page: PageRequest,
        filter: &ListFilter<StoreSort>,
    ) -> Result<Page<Versioned<StoreRecord>>, RegistryStoreError> {
        let order = match filter.sort {
            StoreSort::Newest => StoreOrder::Newest,
            StoreSort::Name => StoreOrder::Name,
            StoreSort::Brand => StoreOrder::Brand,
            StoreSort::Status => StoreOrder::Status,
        };
        let (rows, total) = self
            .fetch_stores_page(
                &tenant_id.to_string(),
                filter.search.as_deref(),
                (order, filter.descending),
                (i64::from(page.limit()), i64::from(page.offset())),
            )
            .await
            .map_err(|error| RegistryStoreError::new(error.to_string()))?;
        let stores = rows
            .into_iter()
            .map(store_record)
            .collect::<Result<_, _>>()?;
        Ok(Page::new(stores, u32::try_from(total).unwrap_or(u32::MAX)))
    }

    async fn update_store(
        &self,
        store: &StoreRecord,
        expected: &Version,
    ) -> Result<UpdateOutcome, RegistryStoreError> {
        let brand = store.brand_id.map(|brand_id| brand_id.to_string());
        self.set_store(
            &store.tenant_id.to_string(),
            &store.store_id.to_string(),
            brand.as_deref(),
            &store.name,
            store.status.as_str(),
            expected.as_str(),
        )
        .await
        .map(update_outcome)
        .map_err(|error| RegistryStoreError::new(error.to_string()))
    }

    async fn create_device(&self, device: &DeviceRecord) -> Result<Version, RegistryStoreError> {
        self.insert_device(
            &device.device_id.to_string(),
            &device.tenant_id.to_string(),
            &device.store_id.to_string(),
            &device.name,
            &device.kind,
        )
        .await
        .map(Version::new)
        .map_err(|error| RegistryStoreError::new(error.to_string()))
    }

    async fn list_devices(
        &self,
        tenant_id: TenantId,
        store_id: StoreId,
    ) -> Result<Vec<Versioned<DeviceRecord>>, RegistryStoreError> {
        let rows = self
            .fetch_devices(&tenant_id.to_string(), &store_id.to_string())
            .await
            .map_err(|error| RegistryStoreError::new(error.to_string()))?;
        rows.into_iter().map(device_record).collect()
    }

    async fn update_device(
        &self,
        device: &DeviceRecord,
        expected: &Version,
    ) -> Result<UpdateOutcome, RegistryStoreError> {
        self.set_device(
            &device.tenant_id.to_string(),
            &device.device_id.to_string(),
            &device.name,
            &device.kind,
            device.status.as_str(),
            expected.as_str(),
        )
        .await
        .map(update_outcome)
        .map_err(|error| RegistryStoreError::new(error.to_string()))
    }
}

impl SettingsStore for PostgresSettings {
    async fn list(&self, tenant_id: TenantId) -> Result<Vec<SettingValue>, SettingsStoreError> {
        let docs = self
            .fetch(&tenant_id.to_string())
            .await
            .map_err(|error| SettingsStoreError::new(error.to_string()))?;
        docs.iter()
            .map(|doc| {
                serde_json::from_str(doc).map_err(|error| {
                    SettingsStoreError::new(format!(
                        "a stored setting could not be decoded: {error}"
                    ))
                })
            })
            .collect()
    }

    async fn put(
        &self,
        tenant_id: TenantId,
        value: &SettingValue,
    ) -> Result<(), SettingsStoreError> {
        let json = serde_json::to_string(value).map_err(|error| {
            SettingsStoreError::new(format!("could not serialize a setting: {error}"))
        })?;
        let slot = SettingSlot {
            setting_key: &value.setting_key,
            scope: value.scope.as_wire(),
            scope_id: &value.scope_id,
        };
        self.upsert(&tenant_id.to_string(), slot, &json)
            .await
            .map_err(|error| SettingsStoreError::new(error.to_string()))
    }

    async fn delete(
        &self,
        tenant_id: TenantId,
        setting_key: &str,
        scope: SettingScope,
        scope_id: &str,
    ) -> Result<bool, SettingsStoreError> {
        let slot = SettingSlot {
            setting_key,
            scope: scope.as_wire(),
            scope_id,
        };
        PostgresSettings::delete(self, &tenant_id.to_string(), slot)
            .await
            .map_err(|error| SettingsStoreError::new(error.to_string()))
    }
}
