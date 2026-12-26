// A repeat tap merges (ADR-0321 decision 6): tapping a dish whose bill already holds an identical
// line the kitchen has not been sent raises that line's quantity instead of adding a second line.
//
// Identical means the same dish, the same choices, the same price, no note, the same seat and the
// same course, and the line is unsent and the edge has answered for it (a provisional line has no id
// to change the quantity of). The price is the line's total over its units, so a line repriced,
// discounted or comped does not match; nor does one whose quantity change is still on its way, its
// total not yet the edge's, and that tap adds a line. A weighed or an open-price dish never merges:
// each line is its own weight or its own typed price. The till only chooses between two acts it
// already has, a line add and a quantity change, so nothing on the wire changes. A store that wants
// two lines changes the note, the seat or the course.

import type { MenuItemResponse } from "../api/schemas";
import type { Money } from "../lib/money";
import { type Choice, flatModifiers } from "./options";
import { PENDING, type OrderLine } from "./store";

/** The line a tap would add, as the merge compares it. */
export interface Wanted {
  readonly item: MenuItemResponse;
  readonly choices: readonly Choice[];
  readonly note: string | undefined;
  readonly seat: number | undefined;
  readonly courseId: string | undefined;
  /** One unit's price, choices included, as the line would be priced. */
  readonly unitPrice: Money;
}

/** Whether `line`'s choices are `choices`: the flat ids in order, and the tree where the line has one. */
function sameChoices(line: OrderLine, choices: readonly Choice[]): boolean {
  const flat = flatModifiers(choices);
  if (line.modifierMenuItemIds.length !== flat.length || line.modifierMenuItemIds.some((id, at) => id !== flat[at])) {
    return false;
  }
  const tree = line.modifierChoices ?? [];
  return (
    tree.length === 0 ||
    (tree.length === choices.length &&
      tree.every((held, at) => {
        const choice = choices[at];
        return choice !== undefined && held.menuItemId === choice.menuItemId && held.quantity === choice.quantity && held.parent === choice.parent;
      }))
  );
}

/** Whether `line` is charged `unit` for each of its units: no reprice, discount or comp on it. */
function samePrice(line: OrderLine, unit: Money): boolean {
  return line.lineTotal.currency_code === unit.currency_code && line.lineTotal.amount_minor * 1000 === unit.amount_minor * line.quantityMilli;
}

/** The unsent line of `lines` a tap for `wanted` raises by one, or `undefined` to add a line. */
export function repeatOf(lines: readonly OrderLine[], wanted: Wanted): OrderLine | undefined {
  const item = wanted.item;
  if (item.sold_by_weight || item.open_price !== undefined || wanted.note !== undefined) {
    return undefined;
  }
  return lines.find(
    (line) =>
      line.state === "ORDER_LINE_STATE_ADDED" &&
      !line.orderLineId.startsWith(PENDING) &&
      line.menuItemId === item.menu_item_id &&
      line.notePresent !== true &&
      line.seat === wanted.seat &&
      line.courseId === wanted.courseId &&
      line.quantityMilli % 1000 === 0 &&
      sameChoices(line, wanted.choices) &&
      samePrice(line, wanted.unitPrice),
  );
}

/**
 * The unsent units on a bill, by dish: what each menu tile's count badge says (`../kit/MenuTile`).
 * A line still on its way counts, so the badge answers the tap that added it; a weighed line counts
 * as one, being one dish whatever it weighs. A sent line is the kitchen's and is not counted.
 */
export function unsentUnits(lines: readonly OrderLine[]): ReadonlyMap<string, number> {
  const units = new Map<string, number>();
  for (const line of lines) {
    const dish = line.menuItemId;
    if (line.state === "ORDER_LINE_STATE_ADDED" && dish !== undefined) {
      const whole = line.quantityMilli % 1000 === 0 ? line.quantityMilli / 1000 : 1;
      units.set(dish, (units.get(dish) ?? 0) + whole);
    }
  }
  return units;
}
