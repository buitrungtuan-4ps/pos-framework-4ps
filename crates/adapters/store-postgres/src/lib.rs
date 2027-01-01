// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The cloud [`EventStore`](pos_ports::event_store::EventStore) over PostgreSQL (P7).
//!
//! `tokio-postgres` behind a `deadpool` pool, hand-written SQL, no build-time database
//! ([ADR-0016](../../../../docs/adr/0016-postgres-access.md)). The event log is range-partitioned
//! monthly on `business_date` and idempotent by `event_id`
//! ([ADR-0022](../../../../docs/adr/0022-events-partition-strategy.md)); tenant isolation is row-level
//! security on `tenant_id` ([ADR-0008](../../../../docs/adr/0008-postgres-partitioning.md)), orthogonal
//! to the partition key, so a query that forgets the tenant sees nothing.
//!
//! Correctness is a test obligation, not a compiler one: `store-postgres` runs the shared port
//! contract suite ([ADR-0026](../../../../docs/adr/0026-port-shapes.md)) and cloud-specific RLS and
//! partition-routing tests **against a real PostgreSQL**. Those tests are gated behind the
//! `integration` Cargo feature (off by default), so the pull-request build neither compiles nor
//! runs them; the merge-to-`main` integration job turns the feature on against a pinned
//! `postgres:16` service, with `DATABASE_URL` pointing at it.

#![forbid(unsafe_code)]

mod activation;
mod admin;
mod alerts;
mod anchors;
mod apikeys;
mod archives;
mod audit;
mod campaigns;
mod catalog;
mod change_checks;
mod claims;
mod config_drafts;
mod config_releases;
mod config_saved;
mod config_tree_versions;
mod config_trees;
mod connections;
mod custom_values;
mod devices;
mod einvoice_correction_requests;
mod einvoice_held_voids;
mod einvoice_hold;
mod einvoice_submissions;
mod einvoice_symbols;
mod event_archive;
mod event_days;
mod fee_rules;
mod fleet;
mod floor;
mod gateway_calls;
mod gateway_endpoints;
mod grants;
mod integration_runs;
mod inventory;
mod job_lease;
mod late_events;
mod liveness_all_sent;
mod liveness_country;
mod liveness_devices;
mod liveness_disk;
mod liveness_store_lan;
mod liveness_wake;
mod log_position;
mod media;
mod operational;
mod order_queue;
mod ota;
mod packages;
mod people;
mod people_republishes;
mod pool;
mod qr_guest;
mod qr_progress;
mod reason_codes;
mod reconcile;
mod registry;
mod reported;
mod rollup_checks;
mod rollup_rows;
mod scheduling;
mod schema;
mod settings;
mod store;
mod store_groups;
mod store_lan_ca;
mod subjects;
mod task_health;
mod tax_rates;
mod tenant_keys;
mod translations;
mod tx;
mod vouchers;
mod webhooks;

pub use activation::{ActivationCodeRow, PostgresActivationCodes};
pub use admin::{
    AdminCredentialRow, AdminInviteRow, AdminLoginRow, AdminSessionRow, AdminUserRow,
    NewSessionRow, PostgresAdmin,
};
pub use alerts::{AlertRow, PostgresAlerts};
pub use anchors::{AnchorRow, ConflictRow, ListedConflict, PostgresAnchors};
pub use apikeys::{
    ApiKeyRow, ApiKeySummaryRow, DeviceCredentialRow, NewApiKeyRow, PostgresApiKeys,
};
pub use archives::{ExpiredArchiveRow, PostgresArchives, StoreArchiveRow};
pub use audit::{AuditLogRow, AuditOrder, PostgresAudit};
pub use campaigns::{CampaignRow, PostgresCampaigns};
pub use catalog::{
    CatalogCourseRow, CatalogGroupAssignmentRow, CatalogGroupOptionRow, CatalogItemRow,
    CatalogLayoutButtonRow, CatalogMenuRow, CatalogMenuSectionRow, CatalogModifierGroupRow,
    CatalogModifierGroupWrite, CatalogPlacementRow, CatalogPriceRuleRow, CatalogTaxClassRow,
    CatalogTaxonomyRow, ComboColumns, ItemOrder, PostgresCatalog,
};
pub use change_checks::{
    ChangeCheckRow, ChangeCountRow, ChangedStoreRow, CheckProgressRow, FoundChangeRow,
    NewChangeCheckRow, PostgresChangeChecks, UncheckedStoreRow,
};
pub use claims::{ClaimBindRow, ClaimCollectRow, ClaimSlotRow, PostgresClaims};
pub use config_drafts::PostgresConfigDrafts;
pub use config_releases::{NewReleaseRow, PostgresConfigReleases, ReleaseRow};
pub use config_saved::ConfigSaved;
pub use config_tree_versions::{KeptVersions, StoredVersion};
pub use config_trees::{
    BumpOutcome, PostgresConfigTrees, StoredBump, StoredRegionAcknowledgement, StoredRegionWrite,
    StoredRetire, StoredSettle,
};
pub use connections::{ConnectionRow, PostgresConnections};
pub use custom_values::{
    CustomValueWrite, PostgresCustomValues, SUBJECT_HOLDERS_MAX, SubjectHolderRow, SummaryScope,
};
pub use devices::{DeviceProposalRow, PostgresDeviceProposals};
pub use einvoice_correction_requests::{CorrectionRequestRow, PostgresCorrectionRequests};
pub use einvoice_held_voids::{HeldVoidRow, PostgresHeldVoids};
pub use einvoice_hold::{CorrectionNumberRow, PostgresEInvoiceHold};
pub use einvoice_submissions::{
    OverdueStore, PostgresEInvoiceSubmissions, RecordOutcome, SubmissionRow,
};
pub use einvoice_symbols::{EInvoiceSymbolRow, PostgresEInvoiceSymbols, SYMBOL_LIST_LIMIT};
pub use event_archive::{
    ArchiveMonth, ArchiveRunRow, MonthTable, PartitionEnsured, PartitionState, RetentionPolicyRow,
    StoredEvent,
};
pub use event_days::{DayGapRow, HeldDayRow, StoreGapsRow, StoreResentRow};
pub use fee_rules::{FeeRuleRow, FeeRuleSlot, FeeRuleWrite, PostgresFeeRules};
pub use fleet::{FleetOrder, FleetStoreRow, PostgresFleet};
pub use floor::{
    AreaFields, AreaLinkRow, AreaRow, AreaWrite, PostgresFloor, RoutingRuleRow, StationRow,
    TableRow,
};
pub use gateway_calls::{GatewayCallRow, PostgresGatewayCalls};
pub use gateway_endpoints::{GatewayEndpointRow, PostgresGatewayEndpoints};
pub use grants::GrantRow;
pub use integration_runs::{IntegrationRunRow, PostgresIntegrationRuns};
pub use inventory::{InventoryRow, PostgresInventory};
pub use job_lease::{BootLock, JobLeaseSession, LeaseSessionTimings, PostgresJobLeases};
pub use late_events::LateEventsRow;
pub use liveness_store_lan::StoreLanDeviceRow;
pub use liveness_wake::ConfigWakeRow;
pub use media::{MediaAssetRow, PostgresMedia};
pub use order_queue::{
    EXPIRED as ORDER_EXPIRED, ExpiredOrdersRow, OrderQueueRow, PendingOrderRow, PostgresOrderQueue,
    PostgresStoreDirectory, PrunedOrders, RefusalDueRow, UnservedOrdersRow,
};
pub use ota::{PostgresArtifacts, ReleaseArtifactRow};
pub use packages::PostgresPackages;
pub use people::{
    AssignmentRow, EmployeeOrder, EmployeeRow, PostgresPeople, RoleTemplateRow, RoleTemplateWrite,
    StaffErasure,
};
pub use people_republishes::{PeopleRepublishRow, PostgresPeopleRepublishes};
pub use pool::PoolSettings;
pub use qr_guest::{PostgresQrGuest, SoldOutMarkRow, TableCountKey, TableCountRow};
pub use qr_progress::{ProgressRow, ProgressStepKind, ProgressStepRow};
pub use reason_codes::{PostgresReasonCodes, ReasonCodeRow};
pub use reconcile::{PostgresReconcile, ReconcileRunRow};
pub use registry::{BrandRow, DeviceRow, PostgresRegistry, StoreOrder, StoreRow, TenantRow};
pub use reported::StoreReportedRow;
pub use rollup_checks::{
    CountedDay, DayToCheck, DifferenceRow, LogReplay, ReplayOrder, StoreDifferencesRow,
};
pub use rollup_rows::{
    HeadPosition, PostgresRollups, RollupDayColumn, RollupDayText, RollupKeptText, RollupRowsWrite,
    RollupWriteError, StoreRevenueRow,
};
pub use scheduling::{
    NewScheduledPublishRow, PostgresScheduledPublishes, ReleasePairRow, ScheduledPublishRow,
};
pub use settings::{PostgresSettings, SettingSlot};
pub use store::{PostgresStore, RowUpdate};
pub use store_groups::{BatchResultRow, ConfigBatchRow, PostgresStoreGroups, StoreGroupRow};
pub use store_lan_ca::{PostgresStoreLanCa, StoreLanIntermediateRow, StoreLanRootRow};
pub use subjects::{PostgresSubjects, StoreSubjectRow, SubjectRow};
pub use task_health::{PostgresTaskHealth, TaskHealthRow};
pub use tax_rates::{PostgresTaxRates, TaxRateRow};
pub use tenant_keys::{PostgresTenantKeys, TenantKeyRow};
pub use translations::PostgresTranslations;
pub use tx::PgTx;
pub use vouchers::{NewVoucherRow, PostgresVouchers, VoucherRow};
pub use webhooks::{PostgresWebhooks, WebhookRow, WebhookSummaryRow};
