// The wire shapes, as the OpenAPI document declares them (ADR-0177 decision 3). Each name here is an
// alias of a schema in the generated `generated/admin.d.ts`, so a field the server adds, renames or
// stops sending changes the type the screens compile against. The hand-mirrored `types.ts` keeps only
// what the document cannot say; T4's `xtask hand-types` counts what is left there.

import type { components } from "./generated/admin";

type Schemas = components["schemas"];

export type ConfigVersion = Schemas["ConfigVersionView"];
export type ConfigNode = Schemas["ConfigNodeView"];
export type ConfigNodes = Schemas["ConfigNodesView"];
export type Enrolment = Schemas["Enrolment"];
export type ApiKeySummary = Schemas["ApiKeySummary"];
export type CreateApiKeyResponse = Schemas["CreateApiKeyResponse"];
export type PublishDevicesResponse = Schemas["DevicesPublished"];
export type DeviceProposalSummary = Schemas["DeviceProposalSummary"];
export type CreateTerminalResponse = Schemas["CreateTerminalResponse"];
export type RegisterWebhookResponse = Schemas["RegisterWebhookResponse"];
export type PublishedConfig = Schemas["PublishedConfig"];
export type RolledBackConfig = Schemas["RolledBackConfig"];
export type DailyRollup = Schemas["DailyRollup"];
export type ItemMix = Schemas["ItemMix"];
export type DailyRevenue = Schemas["DailyRevenue"];
export type TaxComponentTotal = Schemas["TaxComponentTotal"];
export type FeeTotal = Schemas["FeeTotal"];
export type CashTotals = Schemas["CashTotals"];
export type DailyCash = Schemas["DailyCash"];
export type ShiftCash = Schemas["ShiftCash"];
export type TranslationGrid = Schemas["TranslationGrid"];
export type TranslationImportRow = Schemas["ImportRow"];
export type TranslationImportReport = Schemas["ImportReport"];

export type Tenant = Schemas["Versioned_TenantRecord"];
export type Brand = Schemas["Versioned_BrandRecord"];
export type Store = Schemas["Versioned_StoreRecord"];
/** A store as its create answers it: the record and the new-store values it was given (ADR-0266). */
export type CreatedStore = Schemas["Versioned_CreatedStore"];
export type StoreGroup = Schemas["StoreGroupView"];
export type BatchResultRow = Schemas["BatchResultView"];
export type ConfigBatchReport = Schemas["BatchReport"];
export type Device = Schemas["Versioned_DeviceRecord"];
export type Money = Schemas["Money"];
export type TaxClass = Schemas["Versioned_TaxClass"];
export type TaxRate = Schemas["TaxRateView"];
export type TaxComponent = Schemas["TaxComponentView"];
export type ActivationCode = Schemas["IssueActivationResponse"];

export type ScheduledPublish = Schemas["ScheduledPublishView"];
export type ScheduledPublishCreated = Schemas["CampaignsScheduled"];
export type Release = Schemas["ReleaseView"];
export type ReleasePair = Schemas["ReleasePairView"];
export type ReleaseReport = Schemas["ReleaseReport"];
export type NodePreview = Schemas["NodePreview"];
/** A store's saved, unpublished node body, and whether the node was published since (ADR-0331). */
export type ConfigDraft = Schemas["ConfigDraftView"];
export type Country = Schemas["CountryView"];
export type Quantity = Schemas["Quantity"];
export type Ingredient = Schemas["Versioned_PublishedIngredient"];
export type Supplier = Schemas["Versioned_PublishedSupplier"];

export type Employee = Schemas["Versioned_Employee"];
export type RoleTemplate = Schemas["Versioned_RoleTemplate"];
export type Assignment = Schemas["Assignment"];
export type PermissionsPublishResult = Schemas["PermissionsPublishResult"];
export type PermissionsPublishReport = Schemas["StoresPublished_PermissionsPublishResult"];
export type PermissionInfo = Schemas["PermissionInfo"];
export type MissingPermission = Schemas["MissingPermission"];
export type RoleReadiness = Schemas["RoleReadiness"];
export type PermissionsReadiness = Schemas["PermissionsReadiness"];
export type TenantPermissionsReadiness = Schemas["TenantPermissionsReadiness"];
export type CreatedId = Schemas["CreatedId"];
export type CreatedAssignment = Schemas["AssignmentCreated"];
export type Area = Schemas["Versioned_Area"];
export type FloorTable = Schemas["Versioned_Table"];
export type Station = Schemas["Versioned_Station"];
export type RoutingRule = Schemas["FloorRoutingRule"];
export type TableQrToken = Schemas["TableQrEntry"];
export type TableQrSheet = Schemas["TableQrView"];
export type Alert = Schemas["AlertView"];

export type AdminInvite = Schemas["AdminInvite"];
export type AdminSessionView = Schemas["AdminSessionView"];
export type InviteAdminResponse = Schemas["InviteAdminResponse"];
export type RecoveryCodesResponse = Schemas["RecoveryCodesResponse"];
export type RecoveryCodesStatus = Schemas["RecoveryCodesStatus"];
export type FleetPrintAgent = Schemas["FleetPrintAgent"];
export type RegionAcknowledgement = Schemas["RegionAcknowledgementView"];
export type AdmittedDevice = Schemas["AdmittedDevice"];
export type StoreArchive = Schemas["ArchiveView"];
export type FleetStore = Schemas["FleetStoreView"];
export type StoreLease = Schemas["LeaseRead"];
export type HostedArtifact = Schemas["HostedArtifactResponse"];
export type HostedRelease = Schemas["ReleaseArtifacts"];
export type FetchedArtifact = Schemas["FetchedArtifactResponse"];
export type FetchedRelease = Schemas["ReleaseFetched"];
export type ReconcileRun = Schemas["ReconcileRunView"];
export type ChainFinding = Schemas["ChainFindingView"];
export type TaskHealthEntry = Schemas["TaskHealthView"];
export type TaskHealthReport = Schemas["TaskHealthReport"];
export type AuditEntry = Schemas["AuditEntryView"];
export type MediaSummary = Schemas["MediaSummaryView"];
export type SubjectMeta = Schemas["SubjectMetaView"];
export type SubjectExport = Schemas["SubjectExportView"];
export type SubjectErased = Schemas["SubjectErased"];
export type SubjectStores = Schemas["SubjectStoresView"];

export type WebhookSummary = Schemas["WebhookSummary"];
export type XzReport = Schemas["XzReport"];
export type ChannelSales = Schemas["ChannelSales"];
export type ItemCategory = Schemas["Versioned_ItemCategory"];
export type ItemSubcategory = Schemas["Versioned_ItemSubcategory"];
export type DisplayCategory = Schemas["Versioned_CatalogDisplayCategory"];
export type DisplaySubcategory = Schemas["Versioned_CatalogDisplaySubcategory"];
export type GridPosition = Schemas["GridPosition"];
export type LayoutButton = Schemas["Versioned_LayoutButton"];
export type ModifierGroup = Schemas["Versioned_ModifierGroup"];
export type CatalogItem = Schemas["Versioned_CatalogItem"];
/** An item's barcodes, PLU and open price (ADR-0222). */
export type ItemCodesBody = Schemas["ItemCodes"];
export type Menu = Schemas["Versioned_Menu"];
export type MenuSection = Schemas["Versioned_MenuSection"];
export type ChannelPrice = Schemas["ChannelPrice"];
export type ListPrice = Schemas["ListPrice"];
export type MenuPlacement = Schemas["Versioned_MenuPlacement"];
export type AdminIdentity = Schemas["AdminUser"];

export type CapabilityFlag = Schemas["CapabilityFlagView"];
export type CapabilityPreset = Schemas["CapabilityPresetView"];
export type CapabilityRule = Schemas["CapabilityRuleView"];
export type CapabilityCatalogue = Schemas["CapabilityCatalogueView"];
export type ProviderField = Schemas["FieldView"];
export type Provider = Schemas["ProviderView"];
export type ProviderCatalogue = Schemas["CatalogueView"];
export type Connection = Schemas["Versioned_ConnectionView"];
export type ConnectionHealth = Schemas["ConnectionHealth"];
export type IntegrationRun = Schemas["IntegrationRun"];
export type IntegrationsPublished = Schemas["IntegrationsPublished"];
/** A tenant's gateway endpoint (ADR-0198) as read, with the version it was read at. */
export type GatewayEndpoint = Schemas["Versioned_GatewayEndpointView"];
/** What a create or an edit of a gateway endpoint sends. */
export type GatewayEndpointRequest = Schemas["GatewayEndpointRequest"];
/** One request or response field of a gateway endpoint. */
export type GatewayField = Schemas["GatewayField"];
export type SettingDefinition = Schemas["SettingCatalogueEntry"];
export type WrittenSetting = Schemas["StoredSettingValue"];
export type EffectiveSetting = Schemas["EffectiveSetting"];
export type SettingPublishResult = Schemas["SettingPublishResult"];
export type SettingPublishReport = Schemas["StoresPublished_SettingPublishResult"];
export type SettingPresetsReport = Schemas["PresetsApplied"];
/** What seeding a country from its pack answers, or would write on a preview (ADR-0318). */
export type CountryDefaultsReport = Schemas["CountryDefaultsApplied"];
/** One store and the country its published locale names (ADR-0318). */
export type StoreCountry = Schemas["StoreCountry"];

export type FeeFault = Schemas["FeeFaultView"];
export type FeePublishResult = Schemas["FeePublishResult"];
export type FeePublishReport = Schemas["StoresPublished_FeePublishResult"];
export type SampleBill = Schemas["SampleBillView"];
export type PackageRecord = Schemas["PackageRecord"];
export type PackageVersionRecord = Schemas["PackageVersionRecord"];
export type StorePackage = Schemas["StorePackage"];
export type PackageVersionRequest = Schemas["PackageVersionRequest"];
export type PackageVersionDryRun = Schemas["PackageVersionDryRun"];
export type PackageRefusal = Schemas["PackageRefusal"];
export type PackageWarning = Schemas["PackageWarning"];
export type ScreenVariant = Schemas["Variant_Screen"];
export type CustomField = Schemas["CustomField"];
export type CustomList = Schemas["CustomList"];
export type ValueSummary = Schemas["ValueSummary"];
export type ValueCount = Schemas["ValueCount"];
export type CustomFieldValue = Schemas["CustomFieldValue"];
export type PackageContent = Schemas["PackageContent"];

// A package's flows, reactions and data part, as a version carries them (ADR-0192, ADR-0193, ADR-0194).
export type FlowVariant = Schemas["Variant_Flow"];
export type Flow = FlowVariant["body"];
export type FlowStep = Schemas["FlowStep"];
export type ReactionVariant = Schemas["Variant_Reaction"];
export type Reaction = ReactionVariant["body"];
export type PackageData = Schemas["PackageData"];

// Campaigns, vouchers and inventory (ADR-0077, ADR-0079). A write's body is
// the document's request less `tenant_id`, which the client adds.
/** An exact rational rate (`pos-proto` `Ratio`): 10 % is `{ numerator: 10, denominator: 100 }`. */
export type Ratio = Schemas["Ratio"];
export type CampaignKind = Schemas["PublishedCampaignKind"];
export type CampaignAction = Schemas["PublishedAction"];
export type CampaignSchedule = Schemas["PublishedSchedule"];
export type CampaignConditions = Schemas["PublishedConditions"];
export type Campaign = Schemas["Versioned_PublishedCampaign"];
export type CampaignInput = Omit<Schemas["CampaignRequest"], "tenant_id">;
export type VoucherStatus = Schemas["VoucherStatus"];
export type Voucher = Schemas["VoucherView"];
/** A publish dry-run: the merge patch a publish would apply, and the version it diffs against. */
export type ConfigPreview = Schemas["ConfigPreview"];
export type IngredientInput = Omit<Schemas["IngredientRequest"], "tenant_id">;
export type RecipeLine = Schemas["PublishedRecipeLine"];
export type Recipe = Schemas["Versioned_PublishedRecipe"];
export type RecipeInput = Omit<Schemas["RecipeRequest"], "tenant_id">;
export type SupplierInput = Omit<Schemas["SupplierRequest"], "tenant_id">;
export type UploadedMedia = Schemas["UploadedMedia"];
/** Whether a registry entity is in use or retired (ADR-0065). Entities are archived, never deleted. */
export type EntityStatus = Schemas["EntityStatus"];
/** The item master's CSV import report (F15): the translation rail's report, a row per CSV row. */
export type ItemImportReport = Schemas["ImportReport"];

// A store's channel nodes, config releases and the OTA publishes (ADR-0052, ADR-0078, ADR-0080,
// ADR-0125). A publish's body is the document's request less the tenant and store the client adds.
export type PublishedQr = Schemas["PublishedQr"];
export type QrGuardrails = Omit<Schemas["PublishQrRequest"], "tenant_id" | "store_id">;
export type VendorPolicy = Schemas["PublishedVendorPolicy"];
export type VendorPolicies = Schemas["PublishedVendorPolicies"];
export type ReleaseStatus = Schemas["ReleaseStatus"];
export type ScheduledPublishStatus = Schemas["ScheduledPublishStatus"];
/** One node of a release, and the arguments its compiler needs: the pair a batch publish takes. */
export type ReleaseNode = Schemas["ReleaseNodeRequest"];
/** What a batch did at one member (ADR-0122 §6). Three outcomes, never two. */
export type BatchOutcome = Schemas["BatchOutcome"];
export type PublishRolloutRequest = Schemas["PublishRolloutRequest"];
export type PublishPlacementRequest = Schemas["PublishPlacementRequest"];

// Console admins and paged lists (ADR-0067, ADR-0094, ADR-0098).
/** A console admin's least-privilege tier (ADR-0067). `owner` manages other admins; `viewer` is read-only. */
export type AdminRole = Schemas["AdminRole"];
/** Whether a console admin can sign in (ADR-0067). A suspended admin keeps its history but cannot. */
export type AdminStatus = Schemas["AdminStatus"];
/**
 * The version a record was read at (ADR-0094). Send it back in `If-Match` to write; a write against
 * a version the record no longer holds is refused with `412`. Opaque: never parse, compare or build
 * one.
 */
export type ETag = Schemas["Version"];
/**
 * One page of a list, and the size of the set it came from (ADR-0098): the document's `PagedBody_*`
 * shape, which is the same for every row type. `total` counts everything that matched; `limit` and
 * `offset` are echoed back. A list read without `limit` still answers a bare array.
 */
export type Page<T> = Omit<Schemas["PagedBody_AuditEntryView"], "items"> & {
  readonly items: readonly T[];
};

// Fees (ADR-0159). A rule is written as `FeeRuleBody` and read back as the published fee plus the
// item categories an include or exclude list names, which the cloud compiles into items.
/** Where a fee rule is written: every store of the tenant, every store of one brand, or one store. */
export type FeeScope = Schemas["FeeScope"];
export type FeeRuleFields = Schemas["FeeRuleBody"];
export type FeeRule = Schemas["FeeRuleView"];
export type FeeWritten = Schemas["FeeWritten"];
export type FeePublishOutcome = Schemas["FeePublishOutcome"];
export type EffectiveFee = Schemas["EffectiveFee"];
export type EffectiveFees = Schemas["EffectiveFees"];
export type PreviewFeeRule = Schemas["PreviewFeeRule"];
export type SampleLineInput = Schemas["SampleLineRequest"];

// Integration connections (ADR-0153). A write's body is the document's request less `tenant_id`.
/** Which layer of the config tree a connection serves. */
export type ConnectionScopeLevel = Schemas["ScopeLevel"];
/**
 * A connection write. `secrets` holds only what this write sets: a secret left out keeps the stored
 * value, and `clear_secrets` removes one on purpose.
 */
export type ConnectionInput = Omit<Schemas["ConnectionRequest"], "tenant_id">;
/** A connection setting's value as the operator typed it: the plain JSON the field's kind implies. */
export type SettingValue = Schemas["BTreeMap"][string];

// Reason codes (ADR-0115) and the settings publish outcome (ADR-0323). A write's body is the
// document's request less `tenant_id`.
export type ReasonCode = Schemas["Versioned_PublishedReasonCode"];
export type ReasonCodeInput = Omit<Schemas["ReasonCodeRequest"], "tenant_id">;
export type ReasonCodePublishResult = Schemas["ReasonCodesPublished"];
/**
 * How one store's settings publish went. Three outcomes, never two, and `HELD` when the write
 * saved the value without publishing it (`publish: false`, ADR-0323).
 */
export type SettingPublishOutcome = Schemas["SettingPublishOutcome"];
/**
 * Where a setting is written (ADR-0160 decision 3, ADR-0318): `SETTING_SCOPE_TENANT`, `_BRAND`,
 * `_COUNTRY`, `_STORE_GROUP` or `_STORE`. An open token: the register may name a scope this console
 * does not ship a label for yet, which `lib/setting-scopes.ts` shows raw.
 */
export type SettingScope = Schemas["OpenSettingScope_SettingScope"];
