// A new store's setup from a template (ADR-0262 decision 6): the "Vietnam starter" preset, or what
// another store of the chain runs. Both fill **authoring** — tax classes and rates, reason codes,
// kitchen stations, the floor's areas and tables — and apply nothing: what they wrote shows in the
// pending-changes bar for HQ to review and apply.
//
// What is never copied: people or any personal data, the store's legal entity and tax code, its
// devices and activation codes, its e-invoice symbol, and any payment, e-invoice or integration
// credential. None of the calls below reads or writes any of those, so the rule holds by
// construction.
//
// A copy also carries what would apply at once if published: the source's channels, its accepted
// tenders, the menu it runs and its store-level settings. Those are **saved and not applied**: the
// first two as the new store's drafts (ADR-0331), the settings with `publish: false` (ADR-0323), so
// they outlive the page and a second admin sees them. They show in the pending-changes bar and apply
// only with Áp dụng. The menu waits in the page (`lib/copied-menu.ts`). A setting value that needs a
// recorded confirmation is not copied, nor `permissions.enforced`, which a new store keeps on
// (ADR-0266).

import type {
  Area,
  FloorTable,
  SettingDefinition,
  Station,
  TaxClass,
  TaxRate,
  WrittenSetting,
  ReasonCode,
  ReasonCodeInput,
} from "../api/schemas";
import type { DraftNode } from "../api/config-drafts";
import type { ETag, Json, SettingScope } from "../api/types";
import { type KnownSalesChannel, SALES_CHANNELS } from "./channels";
import type { PendingNode } from "./pending";

/** The calls a template makes, handed in so the rules are tested without a cloud. */
export type TemplateApi = {
  listTaxClasses: (tenant: string) => Promise<TaxClass[]>;
  createTaxClass: (tenant: string, name: string) => Promise<TaxClass>;
  listTaxRates: (tenant: string) => Promise<{ value: TaxRate[]; etag: ETag | null }>;
  setTaxRates: (tenant: string, rates: readonly TaxRate[], version: string | null) => Promise<unknown>;
  listReasonCodes: (tenant: string) => Promise<ReasonCode[]>;
  createReasonCode: (tenant: string, input: ReasonCodeInput) => Promise<unknown>;
  listStations: (tenant: string, store: string) => Promise<Station[]>;
  createStation: (
    tenant: string,
    store: string,
    fields: { name: string; backupStationId: string | null; isDefault: boolean; lateAfterSeconds: number | null; ticketLanguage: string | null },
  ) => Promise<unknown>;
  listAreas: (tenant: string, store: string) => Promise<Area[]>;
  createArea: (tenant: string, store: string, name: string, parent: string | null) => Promise<{ id: string }>;
  listTables: (tenant: string, store: string) => Promise<FloorTable[]>;
  createTable: (
    tenant: string,
    store: string,
    fields: { areaId: string; name: string; seats: number; gridColumn: number | null; gridRow: number | null },
  ) => Promise<unknown>;
};

/** What a template wrote, for the wizard to say. */
export type TemplateReport = {
  taxClasses: number;
  taxRates: number;
  reasonCodes: number;
  stations: number;
  areas: number;
  tables: number;
  /** Nodes a copy saved for the bar to apply: channels, tender, menu, settings. */
  staged: readonly PendingNode[];
};

const EMPTY: TemplateReport = { taxClasses: 0, taxRates: 0, reasonCodes: 0, stations: 0, areas: 0, tables: 0, staged: [] };

/**
 * The preset's values: Vietnam's two VAT rates on every channel, the reason codes a void, a
 * discount and a drawer need, and two stations. Public, generic values, not any store's own.
 */
export const VN_PRESET = {
  /** The country the preset is for (ADR-0269 decision 3): the wizard offers it only there. */
  country: "VN",
  taxClasses: [
    { name: "Thuế GTGT 8%", rateBps: 800 },
    { name: "Thuế GTGT 10%", rateBps: 1000 },
  ],
  reasonCodes: [
    { code: "WRONG_ORDER", display_name: "Gọi nhầm món", applies_to: ["REASON_ACTION_VOID_LINE", "REASON_ACTION_VOID_BILL"] },
    { code: "GUEST_CHANGED", display_name: "Khách đổi ý", applies_to: ["REASON_ACTION_VOID_LINE"] },
    { code: "STAFF_MEAL", display_name: "Bữa ăn nhân viên", applies_to: ["REASON_ACTION_DISCOUNT", "REASON_ACTION_COMP"] },
    { code: "COMPLAINT", display_name: "Khách phàn nàn", applies_to: ["REASON_ACTION_DISCOUNT", "REASON_ACTION_COMP"] },
    { code: "CHANGE_GIVEN", display_name: "Đổi tiền lẻ", applies_to: ["REASON_ACTION_DRAWER_OPEN"] },
  ],
  stations: ["Bếp pizza", "Quầy bar"],
} as const;

/** Applies the "Vietnam starter" preset to `store`, adding only what is not there by name or code. */
export async function applyVnPreset(api: TemplateApi, tenant: string, store: string): Promise<TemplateReport> {
  const report = { ...EMPTY };
  const classes = await api.listTaxClasses(tenant);
  const ids = new Map<string, number>();
  for (const wanted of VN_PRESET.taxClasses) {
    let found = classes.find((row) => row.name === wanted.name && row.status === "active");
    if (!found) {
      found = await api.createTaxClass(tenant, wanted.name);
      report.taxClasses += 1;
    }
    ids.set(found.tax_class_id, wanted.rateBps);
  }
  const rates = await api.listTaxRates(tenant);
  const added: TaxRate[] = [];
  for (const [taxClassId, rateBps] of ids) {
    for (const channel of SALES_CHANNELS) {
      if (!rates.value.some((rate) => rate.tax_class_id === taxClassId && rate.sales_channel === channel)) {
        added.push({ tax_class_id: taxClassId, sales_channel: channel, rate_bps: rateBps, components: [] });
      }
    }
  }
  if (added.length > 0) {
    await api.setTaxRates(tenant, [...rates.value, ...added], rates.etag);
    report.taxRates = added.length;
  }
  const codes = await api.listReasonCodes(tenant);
  for (const wanted of VN_PRESET.reasonCodes) {
    if (!codes.some((row) => row.code === wanted.code)) {
      await api.createReasonCode(tenant, { ...wanted, applies_to: [...wanted.applies_to], active: true });
      report.reasonCodes += 1;
    }
  }
  const stations = await api.listStations(tenant, store);
  for (const [index, name] of VN_PRESET.stations.entries()) {
    if (!stations.some((row) => row.name === name)) {
      await api.createStation(tenant, store, {
        name,
        backupStationId: null,
        isDefault: index === 0 && !stations.some((row) => row.is_default),
        lateAfterSeconds: null,
        ticketLanguage: null,
      });
      report.stations += 1;
    }
  }
  return report;
}

/**
 * Copies `source`'s kitchen stations and floor (areas, nested as they are, and tables with their
 * seats and places) to `target`, skipping archived ones and any name `target` already has.
 * Tax classes and reason codes are the chain's, so a store of the same chain already has them.
 */
export async function copyFromStore(
  api: TemplateApi,
  tenant: string,
  source: string,
  target: string,
): Promise<TemplateReport> {
  const report = { ...EMPTY };
  const [stations, have] = await Promise.all([api.listStations(tenant, source), api.listStations(tenant, target)]);
  for (const station of stations.filter((row) => row.status === "active")) {
    if (!have.some((row) => row.name === station.name)) {
      await api.createStation(tenant, target, {
        name: station.name,
        backupStationId: null,
        isDefault: station.is_default && !have.some((row) => row.is_default),
        lateAfterSeconds: station.late_after_seconds,
        ticketLanguage: station.ticket_language,
      });
      report.stations += 1;
    }
  }
  const [areas, tables, haveAreas] = await Promise.all([
    api.listAreas(tenant, source),
    api.listTables(tenant, source),
    api.listAreas(tenant, target),
  ]);
  if (haveAreas.length > 0) {
    // A floor the store already has is its own: a copy would interleave two plans.
    return report;
  }
  const made = new Map<string, string>();
  const active = areas.filter((row) => row.status === "active");
  // Parents before children: an area is created once the area it sits in exists.
  for (let pass = 0; pass < active.length && made.size < active.length; pass += 1) {
    for (const area of active) {
      const parent = area.parent_area_id;
      if (made.has(area.area_id) || (parent !== null && !made.has(parent) && active.some((row) => row.area_id === parent))) {
        continue;
      }
      const created = await api.createArea(tenant, target, area.name, parent === null ? null : (made.get(parent) ?? null));
      made.set(area.area_id, created.id);
      report.areas += 1;
    }
  }
  for (const table of tables.filter((row) => row.status === "active")) {
    const areaId = made.get(table.area_id);
    if (areaId !== undefined) {
      await api.createTable(tenant, target, {
        areaId,
        name: table.label,
        seats: table.seats,
        gridColumn: table.position?.column ?? null,
        gridRow: table.position?.row ?? null,
      });
      report.tables += 1;
    }
  }
  return report;
}

/** The calls a copy of what a store runs makes, handed in so the rules are tested without a cloud. */
export type CopyApi = {
  readChannels: (tenant: string, store: string) => Promise<{ enabled: KnownSalesChannel[] } | null>;
  readTender: (tenant: string, store: string) => Promise<{ accepted: string[] } | null>;
  configNodes: (tenant: string, store: string) => Promise<{ nodes: readonly { node: string; menu_id?: string }[] }>;
  listSettingValues: (tenant: string) => Promise<WrittenSetting[]>;
  settingsCatalogue: () => Promise<SettingDefinition[]>;
  saveNodeDraft: (tenant: string, store: string, node: DraftNode, body: object) => Promise<unknown>;
  saveSetting: (tenant: string, key: string, scope: SettingScope, scopeId: string, value: Json) => Promise<unknown>;
  copyMenu: (store: string, menuId: string) => void;
};

/** Settings a copy never carries: a new store checks each person's permissions (ADR-0266). */
const NEVER_COPIED_SETTINGS: readonly string[] = ["permissions.enforced"];

/** The source's store-level setting values a copy may carry. */
function copiableSettings(values: readonly WrittenSetting[], catalogue: readonly SettingDefinition[], source: string): WrittenSetting[] {
  return values
    .filter((row) => row.scope === "SETTING_SCOPE_STORE" && row.scope_id === source)
    .filter((row) => !NEVER_COPIED_SETTINGS.includes(row.setting_key))
    .filter((row) => {
      const definition = catalogue.find((entry) => entry.setting_key === row.setting_key);
      // Unknown here (the package pin) or a value, or a lowering, that needs a person's recorded confirmation.
      return definition !== undefined && !definition.confirm?.lowered && definition.confirm?.value !== row.value;
    });
}

/**
 * Saves for `target` what `source` runs and a publish would apply at once: its channels, its accepted
 * tenders, the menu its node names and its store-level settings. Nothing is published. Answers the
 * nodes it saved, in that order, so the wizard can name them. One the cloud refuses does not keep the
 * others from being saved; its refusal is thrown once they are.
 */
export async function copySetup(api: CopyApi, tenant: string, source: string, target: string): Promise<readonly PendingNode[]> {
  const [channels, tender, nodes, values, catalogue] = await Promise.all([
    api.readChannels(tenant, source),
    api.readTender(tenant, source),
    api.configNodes(tenant, source),
    api.listSettingValues(tenant),
    api.settingsCatalogue(),
  ]);
  const menuId = nodes.nodes.find((row) => row.node === "menu")?.menu_id;
  const settings = copiableSettings(values, catalogue, source);
  const saves: (readonly [PendingNode, () => Promise<unknown>])[] = [
    ...(channels === null ? [] : [["channels", () => api.saveNodeDraft(tenant, target, "channels", { enabled: channels.enabled })] as const]),
    ...(tender === null ? [] : [["tender", () => api.saveNodeDraft(tenant, target, "tender", { accepted: tender.accepted })] as const]),
    ...(menuId === undefined ? [] : [["menu", async () => api.copyMenu(target, menuId)] as const]),
    ...settings.map((row) => ["settings", () => api.saveSetting(tenant, row.setting_key, "SETTING_SCOPE_STORE", target, row.value)] as const),
  ];
  const saved = new Set<PendingNode>();
  const refusals: unknown[] = [];
  for (const [node, save] of saves) {
    try {
      await save();
      saved.add(node);
    } catch (caught) {
      refusals.push(caught);
    }
  }
  if (refusals.length > 0) {
    throw refusals[0];
  }
  return [...saved];
}
