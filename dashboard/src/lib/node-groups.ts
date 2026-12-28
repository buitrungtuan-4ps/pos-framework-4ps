// The Settings area's node groups (UI standard v2, step 4.3;
// [ADR-0331](../../../docs/adr/0331-a-stores-form-driven-config-nodes-keep-a-saved-draft-until-it-is-published.md)):
// the form-driven config nodes of one store, listed beside the register's groups. Each group's
// editor saves its node's body as the store's draft with `publish: false`, and the group shows that
// draft, who saved it and when, whether the node was published since, and Apply and Discard.
//
// A draft the node was published since is *stale*: the cloud refuses to publish it unless the
// request accepts that (decision 5). The console accepts it only after the change it would make has
// been shown, so Apply is held until then (`applyChoice`).
//
// Pure apart from the labels and the addresses, so the rules are tested without a cloud. Nothing here is personal
// data except an admin's name, as the audit trail already shows it.

import type { DraftNode } from "../api/config-drafts";
import type { AdminIdentity, ConfigDraft } from "../api/schemas";
import type { MessageKey } from "../i18n";
import { screenHref, type ScreenId, STORE_PARAM } from "../state/screens";

/** One group: its id, which rides in the URL as `?node=`, and its nodes, in the order shown. */
export type NodeGroup = { readonly id: string; readonly nodes: readonly DraftNode[] };

/** The node groups, in the order the area lists them. */
export const NODE_GROUPS: readonly NodeGroup[] = [
  { id: "store", nodes: ["store_profile", "locale"] },
  { id: "channels", nodes: ["channels", "tender"] },
  // QR ordering's switch is a capability flag (ADR-0160 decision 5), saved into the store's one
  // `capabilities` draft (step 4.9), so the group shows that draft too, above the limits'.
  { id: "qr", nodes: ["capabilities", "qr"] },
  { id: "vendors", nodes: ["vendors"] },
  { id: "capabilities", nodes: ["capabilities"] },
  // The eighth draft node (ADR-0343), from Channels & payments' last card (step 4.9).
  { id: "origins", nodes: ["origins"] },
];

/** Each group's name. */
export const GROUP_LABEL: Record<string, MessageKey> = {
  store: "settings.nodes.group.store",
  channels: "settings.nodes.group.channels",
  qr: "settings.nodes.group.qr",
  vendors: "settings.nodes.group.vendors",
  capabilities: "settings.nodes.group.capabilities",
  origins: "settings.nodes.group.origins",
};

/** Each node's name. */
export const NODE_LABEL: Record<DraftNode, MessageKey> = {
  store_profile: "settings.nodes.node.store_profile",
  locale: "settings.nodes.node.locale",
  channels: "settings.nodes.node.channels",
  tender: "settings.nodes.node.tender",
  qr: "settings.nodes.node.qr",
  vendors: "settings.nodes.node.vendors",
  capabilities: "settings.nodes.node.capabilities",
  origins: "settings.nodes.node.origins",
};

/**
 * The address of node group `group` in the Settings area, for `store` of `tenant`. The area is
 * tenant-scoped, so `screenHref` carries no store; a group is one store's, so this does, and a link
 * from the new-store wizard opens on the store it just made rather than the one in context.
 */
export function nodeGroupHref(group: string, tenant: string, store: string): string {
  const query = new URLSearchParams(store ? { [STORE_PARAM]: store, node: group } : { node: group });
  return `${screenHref("settingsArea", tenant, "")}?${query.toString()}`;
}

/** Where a step is done: its Settings area group when it names one, else its screen. */
export function placeHref(place: { readonly screen: ScreenId; readonly group?: string }, tenant: string, store: string): string {
  return place.group === undefined ? screenHref(place.screen, tenant, store) : nodeGroupHref(place.group, tenant, store);
}

/** The group `id` names, or `null`. */
export function nodeGroupOf(id: string | undefined): NodeGroup | null {
  return NODE_GROUPS.find((group) => group.id === id) ?? null;
}

/** The store's draft of `node`, if it has one. */
export function draftOf(drafts: readonly ConfigDraft[] | null, node: DraftNode): ConfigDraft | undefined {
  return drafts?.find((draft) => draft.node === node);
}

/** How many of `group`'s nodes have a draft. */
export function draftCount(group: NodeGroup, drafts: readonly ConfigDraft[] | null): number {
  return group.nodes.filter((node) => draftOf(drafts, node) !== undefined).length;
}

/**
 * Whether Apply may be pressed, and whether it accepts a stale draft. A draft nobody published over
 * applies as it is; a stale one only once the change it would make has been shown, and then it says
 * so (ADR-0331 decision 5).
 */
export function applyChoice(draft: ConfigDraft, reviewed: boolean): { readonly allowed: boolean; readonly acceptStale: boolean } {
  if (!draft.stale) {
    return { allowed: true, acceptStale: false };
  }
  return { allowed: reviewed, acceptStale: reviewed };
}

/** One line of what applying a draft would change: a dotted path and its new value, or `null` removed. */
export type DiffLine = { readonly path: string; readonly value: string | null };

/** A preview's merge patch as lines, leaves only, in key order. */
export function diffLines(diff: unknown, prefix = ""): DiffLine[] {
  if (diff === null || typeof diff !== "object" || Array.isArray(diff)) {
    return prefix === "" ? [] : [{ path: prefix, value: diff === null ? null : JSON.stringify(diff) }];
  }
  const entries = Object.entries(diff as Record<string, unknown>).sort(([a], [b]) => (a < b ? -1 : 1));
  if (entries.length === 0 && prefix !== "") {
    return [{ path: prefix, value: "{}" }];
  }
  return entries.flatMap(([key, value]) => diffLines(value, prefix === "" ? key : `${prefix}.${key}`));
}

/** Who saved a draft, by name: the admin's name, else their email, else the id the draft carries. */
export function savedByName(adminId: string, admins: readonly AdminIdentity[] | null): string {
  const admin = admins?.find((row) => row.id === adminId);
  return admin?.name || admin?.email || adminId;
}

/** The list a draft's body holds under `field`, its strings only, or `null` when it holds none. */
export function draftList(draft: ConfigDraft | undefined, field: string): string[] | null {
  const value = (draft?.body as Record<string, unknown> | undefined)?.[field];
  return Array.isArray(value) ? value.filter((entry): entry is string => typeof entry === "string") : null;
}
