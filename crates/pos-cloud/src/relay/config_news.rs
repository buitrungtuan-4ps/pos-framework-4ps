// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! What the order request a store holds open says of its configuration
//! ([ADR-0376](../../../../docs/adr/0376-the-configuration-wake-travels-on-the-order-request-a-store-holds-open.md)).
//!
//! The store names the version it was last *told* of, and the held request ends as soon as there is
//! another. Told, not applied: a store that cannot apply a version is told of it once, so it never
//! turns the request into a loop. Only the version's id crosses here; the store then runs the pull it
//! always ran, with its own checks.
//!
//! A store is told at most once per [`NEWS_SPACING`] by this process, however often its configuration
//! changes or whatever it says it was told. An order is never held back by that.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::http::HeaderValue;
use pos_ports::dynamic::BoxFuture;
use pos_proto::ids::{ConfigVersionId, StoreId, TenantId};
use tokio::time::Instant;

use crate::config_tree::ConfigTreeStore;

/// The response header naming a store's newest configuration version, empty when it has none. The store
/// server spells it the same (`pos_edge::held_request`).
pub const CONFIG_VERSION_HEADER: &str = "pos-config-version-id";

/// The shortest gap between two answers given only to say a store's configuration changed.
pub const NEWS_SPACING: Duration = Duration::from_secs(1);

/// The most stores remembered as just told. Each is forgotten after [`NEWS_SPACING`]; past this many
/// at once, a store waits the whole spacing instead of being remembered.
const JUST_TOLD_MAX: usize = 4_096;

/// Reads a store's newest configuration version, without its document.
pub trait NewestVersion: Send + Sync {
    /// The version `store`'s tree ends at, or `None` when nothing was published to it.
    ///
    /// # Errors
    ///
    /// A reason, for the log, when the store of trees could not be read.
    fn newest(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> BoxFuture<'_, Result<Option<ConfigVersionId>, String>>;
}

/// [`NewestVersion`] over the config trees, which read it from the tree's head alone (ADR-0306).
#[derive(Debug, Clone)]
pub struct TreeHeads<T>(pub T);

impl<T: ConfigTreeStore + Send + Sync> NewestVersion for TreeHeads<T> {
    fn newest(
        &self,
        tenant: TenantId,
        store: StoreId,
    ) -> BoxFuture<'_, Result<Option<ConfigVersionId>, String>> {
        Box::pin(async move {
            self.0
                .head(tenant, store)
                .await
                .map(|head| head.and_then(|head| head.version))
                .map_err(|error| error.to_string())
        })
    }
}

/// What the held requests of this process share: where a newest version is read, and who was just told.
#[derive(Clone)]
pub struct ConfigNews {
    newest: Arc<dyn NewestVersion>,
    just_told: Arc<Mutex<HashMap<StoreId, Instant>>>,
}

impl core::fmt::Debug for ConfigNews {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.debug_struct("ConfigNews").finish_non_exhaustive()
    }
}

/// What a store said it was last told of, when it asked to hear of its configuration.
pub(super) type Told = Option<ConfigVersionId>;

/// What one look at a store's newest version found.
pub(super) struct Look {
    /// The answer's [`CONFIG_VERSION_HEADER`]: the version, empty when nothing was published to the
    /// store, or `None` when it could not be read.
    pub(super) named: Option<HeaderValue>,
    /// Whether the store has not been told of it.
    pub(super) news: bool,
}

impl ConfigNews {
    /// News read from `newest`.
    #[must_use]
    pub fn new(newest: Arc<dyn NewestVersion>) -> Self {
        Self {
            newest,
            just_told: Arc::default(),
        }
    }

    /// Looks at the newest version beside what the store was `told`. A version that cannot be read is
    /// no news: the order queue answers without it, and the store has its poll.
    pub(super) async fn look(&self, tenant: TenantId, store: StoreId, told: Told) -> Look {
        match self.newest.newest(tenant, store).await {
            Ok(newest) => Look {
                named: newest
                    .map_or_else(
                        || Ok(HeaderValue::from_static("")),
                        |version| HeaderValue::from_str(&version.to_string()),
                    )
                    .ok(),
                news: newest.is_some() && newest != told,
            },
            Err(error) => {
                tracing::warn!(%store, %error, "a store's newest configuration version could not be read; it has its poll");
                Look {
                    named: None,
                    news: false,
                }
            }
        }
    }

    /// How long until the store may be told again; zero when it may be now, and then it is taken as
    /// told.
    pub(super) fn wait_to_tell(&self, store: StoreId) -> Duration {
        let now = Instant::now();
        let mut just_told = self
            .just_told
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        just_told.retain(|_, at| now.duration_since(*at) < NEWS_SPACING);
        if let Some(at) = just_told.get(&store) {
            return NEWS_SPACING.saturating_sub(now.duration_since(*at));
        }
        if just_told.len() >= JUST_TOLD_MAX {
            return NEWS_SPACING;
        }
        just_told.insert(store, now);
        Duration::ZERO
    }
}
