// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! Checks of a chain's pending changes
//! ([ADR-0382](../../../docs/adr/0382-pending-changes-for-a-whole-scope-are-checked-and-applied-by-one-job-in-the-cloud.md)):
//! what the console's pending bar asks one store at a time, asked of a whole scope by one job.
//!
//! A check is a release of its own kind, kept beside the timed ones. A request starts it, the
//! scheduled-publish loop makes it ([`crate::scheduling::Activator`]), and it ends at
//! [`CheckStatus::Ready`]. It writes no configuration: what it keeps for each node that differs at a
//! store is a digest of what a publish would write and how many fields that changes.
//!
//! [`ChangeChecks`] is where a check is kept, and [`ChainReader`] is how a store is compared.

use core::future::Future;
use core::pin::Pin;

use pos_proto::ids::{StoreId, TenantId};
use pos_proto::locale::CountryCode;

/// The refusal of a store that was archived after the check listed it.
pub const STORE_ARCHIVED: &str = "STORE_ARCHIVED";
/// The refusal of a store whose configuration could not be read, tried three times.
pub const STORE_NOT_READ: &str = "STORE_NOT_READ";

/// Where a check stands.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    /// Its stores are being compared.
    Checking,
    /// Every store is compared, and what was found waits for a person.
    Ready,
}

/// Which of the chain's stores a check was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckScope {
    /// Every active store.
    Chain,
    /// The active stores of one brand, by its id.
    Brand(String),
    /// The active stores that published one country, by its code.
    Country(CountryCode),
    /// The active stores of one store group, by its id.
    Group(String),
    /// One store.
    Store(StoreId),
}

/// A check to start.
#[derive(Debug, Clone)]
pub struct NewChangeCheck {
    /// The id (a ULID string), server-minted.
    pub id: String,
    /// The tenant.
    pub tenant_id: TenantId,
    /// What it was asked for.
    pub scope: CheckScope,
    /// The stores the scope held when it was asked.
    pub stores: Vec<StoreId>,
    /// The nodes to compare: those the person may read.
    pub nodes: Vec<String>,
    /// The admin who started it.
    pub created_by: String,
}

/// A stored check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeCheck {
    /// The id.
    pub id: String,
    /// The tenant.
    pub tenant_id: TenantId,
    /// Where it stands.
    pub status: CheckStatus,
    /// What it was asked for.
    pub scope: CheckScope,
    /// The nodes it compares.
    pub nodes: Vec<String>,
    /// The admin who started it.
    pub created_by: String,
    /// When it started, Unix milliseconds.
    pub created_at_ms: i64,
    /// When it last changed state, Unix milliseconds.
    pub updated_at_ms: i64,
}

/// A store a check has not reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreToCheck {
    /// The store.
    pub store_id: StoreId,
    /// Whether it is active now.
    pub active: bool,
}

/// What comparing one node at one store found, when it is not simply unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// A publish would change the store.
    Change {
        /// The digest of what the publish would write.
        digest: String,
        /// How many top-level fields of the store's document it changes.
        fields: usize,
    },
    /// The publish would be refused, in its own words.
    Refused(String),
}

/// What a check found for one node at one store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundChange {
    /// The node.
    pub node: String,
    /// What was found.
    pub found: Found,
}

/// How far a check has come and what it found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckCounts {
    /// The stores it covers.
    pub stores: u64,
    /// The stores compared so far.
    pub checked: u64,
    /// The stores it could not compare as a whole.
    pub refused: u64,
    /// The stores where at least one node differs.
    pub changed: u64,
    /// What it found for each node, in no promised order.
    pub nodes: Vec<NodeCounts>,
}

/// What a check found for one node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeCounts {
    /// The node.
    pub node: String,
    /// The stores where it differs.
    pub changed: u64,
    /// The stores where its publish would be refused.
    pub refused: u64,
}

/// One store under a node, or one the check could not compare as a whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedStore {
    /// The store.
    pub store_id: StoreId,
    /// How many fields the node changes there, or `None` when refused.
    pub fields: Option<u64>,
    /// Why it is refused, or `None`.
    pub refusal: Option<String>,
}

/// A failure of the store the checks are kept in.
#[derive(Debug, thiserror::Error)]
#[error("the change-check store failed: {0}")]
pub struct ChangeCheckError(String);

impl ChangeCheckError {
    /// Wraps a message (for the server's log).
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

/// Where checks and what they found are kept.
pub trait ChangeChecks {
    /// Starts a check, replacing the chain's one that waits at [`CheckStatus::Ready`]. Answers
    /// `false`, and changes nothing, when one is at work.
    fn start(
        &self,
        check: &NewChangeCheck,
    ) -> impl Future<Output = Result<bool, ChangeCheckError>> + Send;

    /// The chain's newest check.
    fn newest(
        &self,
        tenant_id: TenantId,
    ) -> impl Future<Output = Result<Option<ChangeCheck>, ChangeCheckError>> + Send;

    /// The checks being made, of every tenant, the oldest first.
    fn at_work(&self) -> impl Future<Output = Result<Vec<ChangeCheck>, ChangeCheckError>> + Send;

    /// At most `limit` stores the check has not reached.
    fn unchecked(
        &self,
        check: &ChangeCheck,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<StoreToCheck>, ChangeCheckError>> + Send;

    /// Records one store's result, all of it or nothing: `Err` holds why the store as a whole could
    /// not be compared. A store already recorded keeps what it has.
    fn record(
        &self,
        check: &ChangeCheck,
        store_id: StoreId,
        result: Result<&[FoundChange], &str>,
    ) -> impl Future<Output = Result<(), ChangeCheckError>> + Send;

    /// Moves a check whose every store is recorded to [`CheckStatus::Ready`].
    fn finish(
        &self,
        check: &ChangeCheck,
    ) -> impl Future<Output = Result<bool, ChangeCheckError>> + Send;

    /// The check's counts, `withheld` nodes left out.
    fn counts(
        &self,
        tenant_id: TenantId,
        id: &str,
        withheld: &[&str],
    ) -> impl Future<Output = Result<CheckCounts, ChangeCheckError>> + Send;

    /// At most `limit` stores under `node` after `after`, by store id; without a node, the stores
    /// the check could not compare as a whole.
    fn stores(
        &self,
        tenant_id: TenantId,
        id: &str,
        node: Option<&str>,
        after: Option<StoreId>,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<ChangedStore>, ChangeCheckError>> + Send;
}

/// A boxed future, because a trait object cannot return `impl Future`.
pub type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Compares stores with their chain's authoring. `Err` of either call is trouble reading, in words for
/// the log, and is tried again; what a publish would refuse is a [`Found::Refused`].
pub trait ChainReader: Send + Sync {
    /// Reads what `nodes` compile from, once for all the chain's stores.
    fn read<'a>(
        &'a self,
        tenant_id: TenantId,
        nodes: &'a [String],
    ) -> Boxed<'a, Result<Box<dyn ChainAuthoring + 'a>, String>>;
}

/// A chain's authoring, read once.
pub trait ChainAuthoring: Send + Sync {
    /// What applying each node would change at `store_id`, leaving out those that change nothing.
    fn compare(&self, store_id: StoreId) -> Boxed<'_, Result<Vec<FoundChange>, String>>;
}
