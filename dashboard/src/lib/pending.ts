// What HQ changed and has not applied yet, and one Áp dụng that applies it (ADR-0262 decisions 1–3).
//
// A pair (node, store) is pending when the cloud's dry run of that node's publish to that store
// answers `unchanged: false` (`POST /admin/config/preview`). That is derived, not remembered: it
// survives a reload and agrees with each screen's own publish bar. Applying is a console-side batch
// over the same per-node routes the screens' own buttons call, in dependency order, so every write
// is checked and audited as today. Nothing here changes the protocol.
//
// Pure, so the order and the refusal rules are tested without a cloud: the calls are handed in.

import type { DraftNode } from "../api/config-drafts";
import type { ConfigDraft } from "../api/schemas";
import { refusedFor } from "./api-words";

/** A node compiled from the chain's own authoring, previewed with no arguments. */
export type CompiledNode = "tax" | "menu" | "settings" | "reason_codes" | "inventory" | "floor" | "permissions";

/** A node the bar carries: a compiled one, or one a store keeps a saved draft of (ADR-0331). */
export type PendingNode = CompiledNode | DraftNode;

/**
 * Every node, and whether it waits as a draft, in the order they are applied: the store's locale and
 * identity, then tax, then the menu, which is compiled against all three (ADR-0122 §7), then the
 * rest. A record over the type, so a node that gains a draft (`DRAFT_ROUTES`) cannot be left out:
 * three of them were, and their drafts never showed in the bar.
 */
const NODES: Readonly<Record<PendingNode, "draft" | "compiled">> = {
  locale: "draft",
  store_profile: "draft",
  tax: "compiled",
  menu: "compiled",
  channels: "draft",
  tender: "draft",
  qr: "draft",
  vendors: "draft",
  origins: "draft",
  settings: "compiled",
  reason_codes: "compiled",
  inventory: "compiled",
  floor: "compiled",
  permissions: "compiled",
  capabilities: "draft",
};

/** The nodes in the order they are applied. */
export const PENDING_NODES = Object.keys(NODES) as readonly PendingNode[];

/** Whether `node` waits as a store's saved draft. */
export const isDraftNode = (node: PendingNode): node is DraftNode => NODES[node] === "draft";

/** Nodes that must apply before another at the same store (ADR-0122 §7): a menu after its tax and locale. */
const NEEDS: Partial<Record<PendingNode, readonly PendingNode[]>> = { menu: ["locale", "store_profile", "tax"] };

/** The most previews in flight at once, and the most stores one check covers (ADR-0262 decision 1). */
export const PREVIEW_CONCURRENCY = 4;
export const MAX_STORES = 50;

/** One change not applied yet: a node at a store, and what applying it would change there. */
export type PendingPair = {
  readonly node: PendingNode;
  readonly storeId: string;
  /** How many top-level fields it changes. */
  readonly fields: number;
  /** The dry run's merge patch. */
  readonly diff?: unknown;
  /** The saved draft it comes from, for a node that waits as one. */
  readonly draft?: ConfigDraft;
};

/** What applying one pair did. */
export type PairOutcome =
  | { readonly pair: PendingPair; readonly outcome: "applied" }
  | { readonly pair: PendingPair; readonly outcome: "refused"; readonly reason: string }
  | { readonly pair: PendingPair; readonly outcome: "waiting"; readonly waitsFor: PendingNode };

/**
 * Runs `work` over `items`, at most `limit` at a time, keeping their order in the answer. Once
 * `wanted` says no, nothing more starts, and what did not start is absent from the answer.
 */
export async function bounded<T, R>(
  items: readonly T[],
  limit: number,
  work: (item: T) => Promise<R>,
  wanted: () => boolean = () => true,
): Promise<R[]> {
  const results: R[] = new Array<R>(items.length);
  let next = 0;
  const lane = async () => {
    while (next < items.length && wanted()) {
      const at = next++;
      results[at] = await work(items[at] as T);
    }
  };
  await Promise.all(Array.from({ length: Math.min(limit, items.length) }, lane));
  return results;
}

/** The number of top-level fields a merge-patch diff changes; 0 for none. */
export function fieldsChanged(diff: unknown): number {
  return diff !== null && typeof diff === "object" && !Array.isArray(diff) ? Object.keys(diff).length : 0;
}

/** What one check found: the pairs, what could not be told, and the stores it covered. */
export type PendingCheck = {
  readonly pairs: readonly PendingPair[];
  /** The dry runs that failed: whether those nodes are pending is not known. */
  readonly failed: number;
  /** The stores that hold a reason list HQ has since emptied: an empty one is never published (ADR-0115). */
  readonly reasonsHeld: number;
  readonly stores: readonly string[];
};

/**
 * The pairs pending across the first `MAX_STORES` of `stores`. `drafted` reads the drafts a store
 * holds, one request, so only those are previewed beside the compiled ones: a node with
 * no draft has nothing waiting. Previews run a few at a time. A preview that fails is not pending and not applied either: it is counted,
 * so nobody reads "nothing waiting" over a check that did not happen. A refusal of an emptied reason list
 * did answer, and is counted apart. A check that is no longer `wanted` stops asking.
 */
export async function findPending(
  stores: readonly string[],
  drafted: (storeId: string) => Promise<readonly ConfigDraft[]>,
  preview: (node: PendingNode, storeId: string) => Promise<{ unchanged: boolean; diff: unknown }>,
  wanted?: () => boolean,
): Promise<PendingCheck> {
  const covered = stores.slice(0, MAX_STORES);
  let failed = 0;
  let reasonsHeld = 0;
  const perStore = await bounded(covered, PREVIEW_CONCURRENCY, async (storeId) => {
    const held: readonly ConfigDraft[] = await drafted(storeId).catch(() => {
      failed += 1;
      return [];
    });
    return PENDING_NODES.map((node) => ({ node, storeId, draft: held.find((draft) => draft.node === node) })).filter(
      (ask) => ask.draft !== undefined || !isDraftNode(ask.node),
    );
  }, wanted);
  const asks = perStore.flat();
  const answers = await bounded(asks, PREVIEW_CONCURRENCY, async (ask): Promise<PendingPair | null> => {
    try {
      const answer = await preview(ask.node, ask.storeId);
      return answer.unchanged ? null : { ...ask, fields: fieldsChanged(answer.diff), diff: answer.diff };
    } catch (caught) {
      if (ask.node === "reason_codes" && refusedFor(caught, "EMPTY_NOT_ALLOWED")) {
        reasonsHeld += 1;
      } else {
        failed += 1;
      }
      return null;
    }
  }, wanted);
  return { pairs: answers.filter((pair): pair is PendingPair => pair !== null), failed, reasonsHeld, stores: covered };
}

/**
 * Applies `pairs` store by store, each store's in `PENDING_NODES` order. A refused pair stays
 * pending with its reason, nothing is rolled back, and a pair that needs a refused one at the same
 * store is not sent (ADR-0262 decision 3). Other pairs and stores carry on.
 */
export async function applyPending(
  pairs: readonly PendingPair[],
  publish: (node: PendingNode, storeId: string) => Promise<void>,
  reasonOf: (caught: unknown) => string,
): Promise<PairOutcome[]> {
  const stores = [...new Set(pairs.map((pair) => pair.storeId))];
  const perStore = await bounded(stores, PREVIEW_CONCURRENCY, async (storeId) => {
    const mine = pairs
      .filter((pair) => pair.storeId === storeId)
      .sort((a, b) => PENDING_NODES.indexOf(a.node) - PENDING_NODES.indexOf(b.node));
    const refused = new Set<PendingNode>();
    const outcomes: PairOutcome[] = [];
    for (const pair of mine) {
      const blocker = (NEEDS[pair.node] ?? []).find((need) => refused.has(need));
      if (blocker !== undefined) {
        refused.add(pair.node);
        outcomes.push({ pair, outcome: "waiting", waitsFor: blocker });
        continue;
      }
      try {
        await publish(pair.node, storeId);
        outcomes.push({ pair, outcome: "applied" });
      } catch (caught) {
        refused.add(pair.node);
        outcomes.push({ pair, outcome: "refused", reason: reasonOf(caught) });
      }
    }
    return outcomes;
  });
  return perStore.flat();
}
