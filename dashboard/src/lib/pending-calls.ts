// How the pending-changes bar previews and applies each node at one store (ADR-0262 decisions 1–2,
// ADR-0267). Compiled nodes are previewed with no arguments. A node held in memory (`lib/staged.ts`)
// is previewed with the body its form or a copy holds, and is not pending while nothing holds one.
// The menu is previewed with the menu the store's node names, or the one a copy staged. A store
// whose node names none is left to the Menu screen. Register settings are previewed by the cloud
// (node `settings`, ADR-0323 decision 2) and applied with `POST /admin/settings/publish` for the
// store (ADR-0326 decision 3), which makes live every value saved for it. Settings a copy from
// another store staged (`lib/staged.ts`) are written first, while one differs from what the store
// runs: each such write publishes the store, carrying its saved values the same way.
//
// A node a store can keep a saved draft of in the cloud (ADR-0331) is previewed and applied from that
// draft while memory holds no body for it: `draft: true` on the preview, `POST
// /admin/config/drafts/publish` to apply. A draft the node was published since is refused, and the
// refusal is the bar's to show; the Settings area is where a stale draft is reviewed.
//
// A locale applied either way fills its country's pack settings where the store sets none
// (`applyLocale`, ADR-0183), as Store settings and a draft's Apply do: saved with `publish: false`,
// then one settings publish for the store.
//
// Every other apply is the call the node's own screen makes, with the same body.

import { ApiError } from "../api/client";
import type { EffectiveSetting, SettingPublishReport } from "../api/schemas";
import type { Json, SettingScope } from "../api/types";
import { t } from "../i18n";
import type { KnownSalesChannel } from "./channels";
import { applyLocale, type PackFillApi, type PackOutcome } from "./country-pack";
import type { PendingNode } from "./pending";
import { stagedFor } from "./staged";

/** One store-level setting a copy staged: the key and the value, as the node carries it. */
export type StagedSetting = { readonly setting_key: string; readonly value: Json };

/** The calls the bar makes, handed in so the rules are tested without a cloud. */
export type PendingApi = PackFillApi & {
  previewNode: (tenant: string, store: string, node: string, args?: unknown) => Promise<{ unchanged: boolean; diff: unknown }>;
  previewDraft: (tenant: string, store: string, node: string) => Promise<{ unchanged: boolean; diff: unknown }>;
  publishConfigDraft: (tenant: string, store: string, node: string) => Promise<unknown>;
  listConfigDrafts: (tenant: string, store: string) => Promise<readonly { node: string; body: unknown }[]>;
  configNodes: (tenant: string, store: string) => Promise<{ nodes: readonly { node: string; menu_id?: string }[] }>;
  effectiveSettings: (tenant: string, store: string) => Promise<EffectiveSetting[]>;
  publishLocale: (tenant: string, store: string, body: never) => Promise<unknown>;
  publishStoreProfile: (tenant: string, store: string, body: never) => Promise<unknown>;
  publishCapabilities: (tenant: string, store: string, flags: Record<string, boolean>) => Promise<unknown>;
  publishTax: (tenant: string, store: string) => Promise<unknown>;
  publishMenu: (tenant: string, store: string, menuId: string) => Promise<unknown>;
  publishChannels: (tenant: string, store: string, enabled: KnownSalesChannel[]) => Promise<unknown>;
  publishTender: (tenant: string, store: string, accepted: string[]) => Promise<unknown>;
  publishReasonCodes: (tenant: string, store: string) => Promise<unknown>;
  publishInventory: (tenant: string, store: string) => Promise<unknown>;
  publishFloor: (tenant: string, store: string) => Promise<unknown>;
  publishPermissions: (tenant: string, store: string) => Promise<unknown>;
  publishCampaigns: (tenant: string, store: string) => Promise<unknown>;
  putSetting: (tenant: string, key: string, scope: SettingScope, scopeId: string, value: Json) => Promise<unknown>;
  publishSettings: (tenant: string, store: string) => Promise<SettingPublishReport>;
};

/** The nodes only memory holds a body for: nothing is pending while nothing holds one. */
const HELD: readonly PendingNode[] = ["locale", "store_profile", "capabilities", "channels", "tender", "settings"];

/** The held nodes the cloud can also keep a saved draft of (ADR-0331). */
const DRAFTED: readonly PendingNode[] = ["locale", "store_profile", "capabilities", "channels", "tender"];

/** What a form or a copy holds for `node` at `store`, if anything. */
export function heldArgs(node: PendingNode, store: string): unknown {
  return stagedFor(store).find((row) => row.node === node)?.args;
}

/** The menu to preview and apply at `store`: the one a copy staged, else the one its node names. */
export async function menuOf(api: PendingApi, tenant: string, store: string): Promise<string | null> {
  const staged = heldArgs("menu", store) as { menu_id?: string } | undefined;
  if (staged?.menu_id) {
    return staged.menu_id;
  }
  const read = await api.configNodes(tenant, store);
  return read.nodes.find((row) => row.node === "menu")?.menu_id ?? null;
}

/** The staged settings at `store` that differ from what it runs. */
async function settingsToWrite(api: PendingApi, tenant: string, store: string): Promise<StagedSetting[]> {
  const staged = (heldArgs("settings", store) as { values?: StagedSetting[] } | undefined)?.values ?? [];
  if (staged.length === 0) {
    return [];
  }
  const running = await api.effectiveSettings(tenant, store);
  return staged.filter((wanted) => {
    const now = running.find((row) => row.setting_key === wanted.setting_key);
    return JSON.stringify(now?.value) !== JSON.stringify(wanted.value);
  });
}

const NOTHING = { unchanged: true, diff: null } as const;

/** A settings publish answers `200` per store; a store it failed at is a refusal, not an apply. */
async function publishedOrThrow(report: Promise<SettingPublishReport>): Promise<void> {
  const failed = (await report).stores.find((row) => row.outcome === "SETTING_PUBLISH_FAILED");
  if (failed !== undefined) {
    throw new ApiError(200, t("pending.settingsFailed"), null, [], true);
  }
}

/** Whether applying `node` at `store` would change anything, and what. */
export async function previewPair(
  api: PendingApi,
  tenant: string,
  node: PendingNode,
  store: string,
): Promise<{ unchanged: boolean; diff: unknown }> {
  if (node === "menu") {
    const menuId = await menuOf(api, tenant, store);
    return menuId === null ? NOTHING : api.previewNode(tenant, store, node, { menu_id: menuId });
  }
  if (node === "settings") {
    const write = await settingsToWrite(api, tenant, store);
    return write.length === 0
      ? api.previewNode(tenant, store, node)
      : { unchanged: false, diff: Object.fromEntries(write.map((row) => [row.setting_key, row.value])) };
  }
  if (HELD.includes(node)) {
    const args = heldArgs(node, store);
    if (args !== undefined) {
      return api.previewNode(tenant, store, node, args);
    }
    return DRAFTED.includes(node) ? api.previewDraft(tenant, store, node) : NOTHING;
  }
  return api.previewNode(tenant, store, node);
}

/**
 * Applies `node` at `store` through the call its own screen makes. A locale, from memory or from its
 * draft, fills its country's pack settings as it applies (`applyLocale`); `onPack` hears what that did.
 */
export async function publishPair(
  api: PendingApi,
  tenant: string,
  node: PendingNode,
  store: string,
  onPack: (outcome: PackOutcome) => void = () => undefined,
): Promise<void> {
  const body = heldArgs(node, store) as never;
  if (node === "locale") {
    const drafted = async () => (await api.listConfigDrafts(tenant, store)).find((row) => row.node === "locale")?.body;
    const publish = () => (body === undefined ? api.publishConfigDraft(tenant, store, node) : api.publishLocale(tenant, store, body));
    const outcome = await applyLocale(api, tenant, store, body ?? (await drafted()), publish);
    if (outcome !== null) {
      onPack(outcome);
    }
    return;
  }
  if (body === undefined && DRAFTED.includes(node)) {
    await api.publishConfigDraft(tenant, store, node);
    return;
  }
  const calls: Record<PendingNode, () => Promise<unknown>> = {
    locale: () => Promise.resolve(), // applied above, with its pack
    store_profile: () => api.publishStoreProfile(tenant, store, body),
    capabilities: () => api.publishCapabilities(tenant, store, (body as { flags: Record<string, boolean> }).flags),
    tax: () => api.publishTax(tenant, store),
    menu: async () => {
      const menuId = await menuOf(api, tenant, store);
      if (menuId !== null) {
        await api.publishMenu(tenant, store, menuId);
      }
    },
    channels: () => api.publishChannels(tenant, store, (body as { enabled: KnownSalesChannel[] }).enabled),
    tender: () => api.publishTender(tenant, store, (body as { accepted: string[] }).accepted),
    settings: async () => {
      const staged = await settingsToWrite(api, tenant, store);
      if (staged.length === 0) {
        await publishedOrThrow(api.publishSettings(tenant, store));
      }
      for (const row of staged) {
        await api.putSetting(tenant, row.setting_key, "SETTING_SCOPE_STORE", store, row.value);
      }
    },
    reason_codes: () => api.publishReasonCodes(tenant, store),
    inventory: () => api.publishInventory(tenant, store),
    floor: () => api.publishFloor(tenant, store),
    permissions: () => api.publishPermissions(tenant, store),
    campaigns: () => api.publishCampaigns(tenant, store),
  };
  await calls[node]();
}

/** Whether `store`'s menu node names no menu, so the bar cannot carry its menu (ADR-0267 decision 4). */
export async function menuUnknown(api: PendingApi, tenant: string, store: string): Promise<boolean> {
  try {
    return (await menuOf(api, tenant, store)) === null;
  } catch {
    return false;
  }
}
