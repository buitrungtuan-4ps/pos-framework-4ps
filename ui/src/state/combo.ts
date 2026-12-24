// A combo on the till ([ADR-0295](../../../docs/adr/0295-a-combos-tax-follows-a-configurable-mode-allocated-by-standalone-price.md),
// ADR-0291 decision 6): an item of kind `ITEM_KIND_COMBO` whose option groups are its slots.
//
// - **What the till knows.** The price book says which items are combos, and whether this store lets
//   one dish of a combo be voided (`combo_component_void`, already resolved by the edge from the
//   combo's own setting and the store's). The button follows that setting: under
//   `COMBO_COMPONENT_VOID_REFUSE` it is not offered at all.
// - **What each dish is worth.** The edge splits the combo's price over its dishes and says so on
//   the line (`component_shares`). The till shows those figures and never works one out: a line
//   without them shows the dishes' names only.
// - **Which dish.** A share's position is the `component_index` a void sends. The edge takes a
//   voided dish off the shares and off the choices together, so the two lists stay in step: the
//   n-th share is the n-th choice made for the combo itself.
//
// Pure: no reads, no signals; `foldDishVoided` changes only the draft it is given. Nothing here is
// personal data.

import type { MenuItemResponse } from "../api/schemas";
import type { Money } from "../lib/money";
import type { ChoiceRow, LineChoice } from "./line-choices";
import type { OrderLine } from "./store";

/** One dish of a combo line and its share of the line's total, as the edge recorded it. */
export interface ComponentShare {
  readonly menuItemId: string;
  readonly groupId?: string;
  readonly quantity: number;
  readonly allocated: Money;
}

/** One dish as the order screen draws it: its rows, and its share where the edge gave one. */
export interface ComboDish {
  /** The `component_index` a void of this dish sends. */
  readonly index: number;
  readonly rows: readonly ChoiceRow[];
  readonly share?: ComponentShare;
}

/** Whether the item is a combo. */
export function isCombo(item: MenuItemResponse | undefined): boolean {
  return item?.kind === "ITEM_KIND_COMBO";
}

/** Whether this store lets one dish of the combo be voided, as the edge resolved the rule. */
export function voidsOneDish(item: MenuItemResponse | undefined): boolean {
  return isCombo(item) && item?.combo_component_void === "COMBO_COMPONENT_VOID_REPRICE_WITHOUT_COMPONENT";
}

/** A line's `component_shares` from a read or an event payload, or `undefined` for none. */
export function parseShares(raw: unknown): ComponentShare[] | undefined {
  if (!Array.isArray(raw) || raw.length === 0) {
    return undefined;
  }
  const shares: ComponentShare[] = [];
  for (const entry of raw) {
    if (entry === null || typeof entry !== "object") {
      return undefined;
    }
    const fields = entry as Record<string, unknown>;
    const id = fields["menu_item_id"];
    const allocated = fields["allocated_amount"] as Record<string, unknown> | null | undefined;
    if (
      typeof id !== "string" ||
      allocated === null ||
      typeof allocated !== "object" ||
      typeof allocated["currency_code"] !== "string" ||
      typeof allocated["amount_minor"] !== "number"
    ) {
      return undefined;
    }
    const group = fields["modifier_group_id"];
    const quantity = fields["quantity"];
    shares.push({
      menuItemId: id,
      groupId: typeof group === "string" ? group : undefined,
      quantity: typeof quantity === "number" && quantity > 0 ? quantity : 1,
      allocated: { currency_code: allocated["currency_code"], amount_minor: allocated["amount_minor"] },
    });
  }
  return shares;
}

/** The index of the top-level choice each choice sits under (itself, for a dish). */
function rootsOf(choices: readonly LineChoice[]): number[] {
  return choices.map((_, at) => {
    let root = at;
    let parent = choices[at]?.parent ?? null;
    for (let step = 0; parent !== null && step < choices.length; step += 1) {
      root = parent;
      parent = choices[parent]?.parent ?? null;
    }
    return root;
  });
}

/**
 * A combo line's dishes: each choice made for the combo itself with the rows under it, and its share
 * where the edge sent shares that match the dishes one for one. Shares that do not match are not
 * shown, rather than shown against the wrong dish.
 */
export function comboDishes(
  choices: readonly LineChoice[] | undefined,
  rows: readonly ChoiceRow[],
  shares: readonly ComponentShare[] | undefined,
): ComboDish[] {
  if (choices === undefined || choices.length !== rows.length) {
    return [];
  }
  const roots = rootsOf(choices);
  const dishes = choices.flatMap((choice, at) => (choice.parent === null ? [at] : []));
  const matched =
    shares !== undefined &&
    shares.length === dishes.length &&
    dishes.every((at, index) => choices[at]?.menuItemId === shares[index]?.menuItemId);
  return dishes.map((at, index) => ({
    index,
    rows: rows.filter((_, row) => roots[row] === at),
    share: matched ? shares[index] : undefined,
  }));
}

/**
 * A line after `sales.order_line.component_voided`: the first share and the first dish matching
 * the event's item and slot taken off, with everything chosen under the dish, as the edge does.
 * `removed` is false where the line no longer has that dish: a read already brought it without.
 */
export function withoutDish(
  choices: readonly LineChoice[] | undefined,
  shares: readonly ComponentShare[] | undefined,
  menuItemId: string,
  groupId: string | undefined,
): { choices?: LineChoice[]; shares?: ComponentShare[]; removed: boolean } {
  const same = (entry: { menuItemId: string; groupId?: string }) =>
    entry.menuItemId === menuItemId && entry.groupId === groupId;
  const shareAt = (shares ?? []).findIndex(same);
  const keptShares = shares?.filter((_, at) => at !== shareAt);
  const dishAt = (choices ?? []).findIndex((choice) => choice.parent === null && same(choice));
  if (choices === undefined || dishAt < 0) {
    return { choices: choices === undefined ? undefined : [...choices], shares: keptShares, removed: shareAt >= 0 };
  }
  const roots = rootsOf(choices);
  const renumber = new Map<number, number>();
  const kept: LineChoice[] = [];
  choices.forEach((choice, at) => {
    if (roots[at] !== dishAt) {
      renumber.set(at, kept.length);
      kept.push(choice);
    }
  });
  return {
    choices: kept.map((choice) => ({
      ...choice,
      parent: choice.parent === null ? null : (renumber.get(choice.parent) ?? null),
    })),
    shares: keptShares,
    removed: true,
  };
}

/**
 * Folds `sales.order_line.component_voided` into `lines`, from whichever till voided the dish: the
 * dish and its share leave the line and its total drops by that share, as on the edge. A line a read
 * already brought without the dish is left as it is, its total the edge's already.
 */
export function foldDishVoided(lines: Record<string, OrderLine>, payload: Record<string, unknown>): void {
  const lineId = payload["order_line_id"];
  const item = payload["menu_item_id"];
  const line = typeof lineId === "string" ? lines[lineId] : undefined;
  if (line === undefined || typeof item !== "string") {
    return;
  }
  delete line.voidingDish;
  const group = payload["modifier_group_id"];
  const after = withoutDish(line.modifierChoices, line.componentShares, item, typeof group === "string" ? group : undefined);
  if (!after.removed) {
    return;
  }
  line.modifierChoices = after.choices !== undefined && after.choices.length > 0 ? after.choices : undefined;
  line.componentShares = after.shares !== undefined && after.shares.length > 0 ? after.shares : undefined;
  line.modifierMenuItemIds = (line.modifierChoices ?? []).flatMap((choice) => Array.from({ length: choice.quantity }, () => choice.menuItemId));
  const delta = payload["amount_delta"] as { currency_code?: unknown; amount_minor?: unknown } | null | undefined;
  if (typeof delta?.amount_minor === "number" && delta.currency_code === line.lineTotal.currency_code) {
    line.lineTotal = { ...line.lineTotal, amount_minor: line.lineTotal.amount_minor + delta.amount_minor };
  }
}
