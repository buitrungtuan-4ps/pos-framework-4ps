// The nodes a release can carry, and how a "copy" node takes its value from one store.
//
// UX Phase 5 (ux-hq #9): Đợt phát hành is the one way to push configuration to many stores, to a
// store group or a picked list of stores. It carries the thirteen nodes a batch can (ADR-0122 §4).
// Seven are compiled from what the tenant authors, or name a menu; the six `copy` nodes are
// settings an operator types per store, so the release asks which store to take the value from and
// carries that value, read when the release is scheduled. The cloud snapshots what a release carries
// at schedule time (ADR-0125), so the value that fires is the one shown when it was scheduled.
//
// No customer or employee identifier passes through here: node keys, store ids and setting values.

import { api } from "../api/client";
import type { Json, QrGuardrails } from "../api/types";
import type { MessageKey } from "../i18n";

/**
 * How a node kind gets its arguments — the shape of the second question the operator is asked.
 *
 * `authored` nodes are recompiled from what the tenant already holds, so there is nothing to ask.
 * `menu` needs to know *which* menu. The six `copy` nodes are settings an operator types per store,
 * and the console does not re-implement their editors here: it asks which store to take the
 * setting from and publishes that store's current value to the cohort. That is also the honest
 * mental model — "make the rest of the group look like this one".
 */
export type ArgumentSource = "authored" | "menu" | "copy";

/** One batchable node kind (ADR-0122 §4) as the picker offers it. */
export interface NodeKind {
  readonly key: string;
  readonly label: MessageKey;
  readonly source: ArgumentSource;
  /**
   * A sentence shown once this node is chosen, for the two nodes that are batchable *and* carry a
   * value that can be silently wrong at cohort scale.
   *
   * Neither is a reason to exclude the node — the instruction replays verbatim, which is §4's
   * test — but both are the risk the record names in its Consequences: a group makes it one
   * action to be wrong at two hundred shops, where doing it by hand was slow and slowness was
   * doing some of the work of a safeguard.
   */
  readonly caution?: MessageKey;
}

/**
 * The thirteen, in the order an operator reaches for them.
 *
 * `locale` and `store_profile` are absent and stay absent: they are per-store by definition
 * (ADR-0114, ADR-0106), and so is the generic level write, whose `If-Match` only means something
 * for one store. The server refuses them by the same list, so this is not the only guard.
 */
export const MENU_NODE: NodeKind = { key: "menu", label: "storeGroups.node.menu", source: "menu" };

// The two flags of the one rule a switch the console does not offer takes part in.
const PAY_FIRST = "pay_first_enabled";
const TABLES = "tables_enabled";

export const NODE_KINDS: readonly NodeKind[] = [
  MENU_NODE,
  { key: "tax", label: "storeGroups.node.tax", source: "authored" },
  { key: "campaigns", label: "storeGroups.node.campaigns", source: "authored" },
  { key: "inventory", label: "storeGroups.node.inventory", source: "authored" },
  { key: "reason_codes", label: "storeGroups.node.reasonCodes", source: "authored" },
  { key: "permissions", label: "storeGroups.node.permissions", source: "authored" },
  { key: "floor", label: "storeGroups.node.floor", source: "authored" },
  { key: "capabilities", label: "storeGroups.node.capabilities", source: "copy" },
  { key: "channels", label: "storeGroups.node.channels", source: "copy" },
  {
    key: "tender",
    label: "storeGroups.node.tender",
    source: "copy",
    caution: "storeGroups.caution.tender",
  },
  { key: "origins", label: "storeGroups.node.origins", source: "copy" },
  {
    key: "qr",
    label: "storeGroups.node.qr",
    source: "copy",
    caution: "storeGroups.caution.qr",
  },
  { key: "vendor_policies", label: "storeGroups.node.vendorPolicies", source: "copy" },
];

/**
 * Reads one store's current value for a `copy` node and shapes it as that node's batch arguments,
 * or `null` when that store has never published it.
 *
 * `null` rather than a thrown error, because "nothing to copy" is an *answer* the form renders in
 * the operator's own words — and because publishing it anyway would fan an empty document out to
 * the whole cohort, which is never what was meant.
 */
export async function copyArguments(
  node: string,
  tenant: string,
  store: string,
  capabilityKeys: readonly string[],
): Promise<Json | null> {
  if (node === "channels") {
    const read = await api.readChannels(tenant, store);
    if (!read) {
      return null;
    }
    return { enabled: read.enabled };
  }
  if (node === "tender") {
    const read = await api.readTender(tenant, store);
    if (!read) {
      return null;
    }
    return { accepted: read.accepted };
  }
  if (node === "origins") {
    const read = await api.readOrigins(tenant, store);
    if (!read) {
      return null;
    }
    return { allowed: read.allowed };
  }
  if (node === "vendor_policies") {
    const read = await api.readVendorPolicies(tenant, store);
    if (!read) {
      return null;
    }
    return { policies: read.policies } as unknown as Json;
  }
  if (node === "qr") {
    const read: QrGuardrails | null = await api.readQrGuardrails(tenant, store);
    if (!read) {
      return null;
    }
    // The guardrails only. Whether QR ordering is on is the switch (ADR-0160 decision 5), copied
    // with the capability switches; sent here as `enabled`, it would switch every member too.
    return {
      staff_confirmation_required: read.staff_confirmation_required,
      per_table_limit: read.per_table_limit,
      rate_window_secs: read.rate_window_secs,
      ...(read.business_hours ? { business_hours: read.business_hours } : {}),
    } as unknown as Json;
  }
  // `capabilities`: the flags live as top-level booleans on the store's effective document, so the
  // catalogue is what says which of its keys are flags rather than nodes.
  const document = await api.effectiveConfig(tenant, store);
  if (!document || typeof document !== "object" || Array.isArray(document)) {
    return null;
  }
  const flags: Record<string, boolean> = {};
  for (const key of capabilityKeys) {
    const value = (document as Record<string, Json>)[key];
    if (typeof value === "boolean") {
      flags[key] = value;
    }
  }
  if (Object.keys(flags).length === 0) {
    return null;
  }
  // Table service excludes pay-first (§10), and the console no longer offers pay-first (ADR-0160
  // decision 5). A copy that turns tables on therefore carries pay-first off with it, which is the
  // source's own value, since no store holds both: a member with pay-first on would otherwise be
  // refused, and nothing here could clear it. Nothing reads pay-first, so no member behaves
  // differently.
  if (flags[TABLES] === true && flags[PAY_FIRST] === undefined) {
    flags[PAY_FIRST] = false;
  }
  return { flags };
}


/** What a release's content form holds: the chosen node keys, the menu, and the copy source. */
export interface ReleaseContent {
  readonly nodes: readonly string[];
  readonly menuId: string;
  readonly sourceStore: string;
}

/** The chosen node kinds, in the table's order. */
export const chosenKinds = (nodes: readonly string[]): NodeKind[] =>
  NODE_KINDS.filter((kind) => nodes.includes(kind.key));

/**
 * The nodes a release carries, with their arguments, or the message key that says what is missing.
 *
 * A copy node's value is read from the source store here, before anything is written, so a source
 * with nothing to copy is a sentence in the form rather than an empty document sent to every store.
 */
export async function releaseNodes(
  content: ReleaseContent,
  tenant: string,
  capabilityKeys: readonly string[],
): Promise<{ nodes: { node: string; arguments: Json }[] } | { refusal: MessageKey }> {
  const kinds = chosenKinds(content.nodes);
  if (kinds.length === 0) {
    return { refusal: "releases.nodesRequired" };
  }
  if (kinds.some((kind) => kind.source === "menu") && !content.menuId) {
    return { refusal: "releases.menuRequired" };
  }
  if (kinds.some((kind) => kind.source === "copy") && !content.sourceStore) {
    return { refusal: "storeGroups.pickASource" };
  }
  const nodes: { node: string; arguments: Json }[] = [];
  for (const kind of kinds) {
    if (kind.source === "menu") {
      nodes.push({ node: kind.key, arguments: { menu_id: content.menuId } as unknown as Json });
    } else if (kind.source === "copy") {
      const copied = await copyArguments(kind.key, tenant, content.sourceStore, capabilityKeys);
      if (copied === null) {
        return { refusal: "storeGroups.sourceHasNoNode" };
      }
      nodes.push({ node: kind.key, arguments: copied });
    } else {
      nodes.push({ node: kind.key, arguments: {} as unknown as Json });
    }
  }
  return { nodes };
}
