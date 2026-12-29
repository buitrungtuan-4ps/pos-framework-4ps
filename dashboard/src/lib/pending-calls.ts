// How the pending-changes bar previews and applies each node at one store (ADR-0262 decisions 1–2,
// ADR-0267). A compiled node is previewed with no arguments. A node a store keeps a saved draft of
// (ADR-0331) is previewed and applied from that draft: `draft: true` on the preview, `POST
// /admin/config/drafts/publish` to apply. A draft the node was published since is refused, and the
// refusal is the bar's to show; the Settings area is where a stale draft is reviewed.
//
// The menu is previewed with the menu the store's node names, or, while it names none, the one a
// copy from another store chose (`lib/copied-menu.ts`). A store with neither is left to the Menu
// screen. Register settings are previewed by the cloud (node `settings`, ADR-0323 decision 2) and
// applied with `POST /admin/settings/publish` for the store (ADR-0326 decision 3), which makes live
// every value saved for it.
//
// A locale fills its country's pack settings where the store sets none as it applies
// (`applyLocale`, ADR-0183): saved with `publish: false`, then one settings publish for the store.

import { ApiError } from "../api/client";
import type { SettingPublishReport } from "../api/schemas";
import { t } from "../i18n";
import { copiedMenu } from "./copied-menu";
import { applyLocale, type PackFillApi, type PackOutcome } from "./country-pack";
import type { PendingNode } from "./pending";

/** The calls the bar makes, handed in so the rules are tested without a cloud. */
export type PendingApi = PackFillApi & {
  previewNode: (tenant: string, store: string, node: string, args?: unknown) => Promise<{ unchanged: boolean; diff: unknown }>;
  previewDraft: (tenant: string, store: string, node: string) => Promise<{ unchanged: boolean; diff: unknown }>;
  publishConfigDraft: (tenant: string, store: string, node: string) => Promise<unknown>;
  listConfigDrafts: (tenant: string, store: string) => Promise<readonly { node: string; body: unknown }[]>;
  configNodes: (tenant: string, store: string) => Promise<{ nodes: readonly { node: string; menu_id?: string }[] }>;
  publishTax: (tenant: string, store: string) => Promise<unknown>;
  publishMenu: (tenant: string, store: string, menuId: string) => Promise<unknown>;
  publishReasonCodes: (tenant: string, store: string) => Promise<unknown>;
  publishInventory: (tenant: string, store: string) => Promise<unknown>;
  publishFloor: (tenant: string, store: string) => Promise<unknown>;
  publishPermissions: (tenant: string, store: string) => Promise<unknown>;
  publishCampaigns: (tenant: string, store: string) => Promise<unknown>;
  publishSettings: (tenant: string, store: string) => Promise<SettingPublishReport>;
};

/** The nodes the cloud keeps a saved draft of (ADR-0331). */
const DRAFTED: readonly PendingNode[] = ["locale", "store_profile", "capabilities", "channels", "tender"];

/** The menu to preview and apply at `store`: the one its node names, else the one a copy chose. */
export async function menuOf(api: PendingApi, tenant: string, store: string): Promise<string | null> {
  const read = await api.configNodes(tenant, store);
  return read.nodes.find((row) => row.node === "menu")?.menu_id ?? copiedMenu(store) ?? null;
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
  return DRAFTED.includes(node) ? api.previewDraft(tenant, store, node) : api.previewNode(tenant, store, node);
}

/**
 * Applies `node` at `store` through the call its own screen makes. A locale fills its country's pack settings as it applies (`applyLocale`); `onPack` hears what that did.
 */
export async function publishPair(
  api: PendingApi,
  tenant: string,
  node: PendingNode,
  store: string,
  onPack: (outcome: PackOutcome) => void = () => undefined,
): Promise<void> {
  if (node === "locale") {
    const drafted = async () => (await api.listConfigDrafts(tenant, store)).find((row) => row.node === "locale")?.body;
    const outcome = await applyLocale(api, tenant, store, await drafted(), () => api.publishConfigDraft(tenant, store, node));
    if (outcome !== null) {
      onPack(outcome);
    }
    return;
  }
  if (DRAFTED.includes(node)) {
    await api.publishConfigDraft(tenant, store, node);
    return;
  }
  const calls: Partial<Record<PendingNode, () => Promise<unknown>>> = {
    tax: () => api.publishTax(tenant, store),
    menu: async () => {
      const menuId = await menuOf(api, tenant, store);
      if (menuId !== null) {
        await api.publishMenu(tenant, store, menuId);
      }
    },
    settings: () => publishedOrThrow(api.publishSettings(tenant, store)),
    reason_codes: () => api.publishReasonCodes(tenant, store),
    inventory: () => api.publishInventory(tenant, store),
    floor: () => api.publishFloor(tenant, store),
    permissions: () => api.publishPermissions(tenant, store),
    campaigns: () => api.publishCampaigns(tenant, store),
  };
  await calls[node]?.();
}

/** Whether `store`'s menu node names no menu, so the bar cannot carry its menu (ADR-0267 decision 4). */
export async function menuUnknown(api: PendingApi, tenant: string, store: string): Promise<boolean> {
  try {
    return (await menuOf(api, tenant, store)) === null;
  } catch {
    return false;
  }
}
