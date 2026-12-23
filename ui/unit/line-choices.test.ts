// `state/line-choices.ts` (ADR-0291): a line's options as rows, nested, halves as "½", quantities as
// "×2", preset notes marked, and a line older than the tree read as its flat ids.

import { describe, expect, it } from "vitest";

import type { ModifierGroup } from "../src/api/schemas";
import { choiceRows, parseChoices } from "../src/state/line-choices";

const groups = [
  { modifier_group_id: "HALVES", split: true, kitchen_only: false },
  { modifier_group_id: "NOTES", split: false, kitchen_only: true },
] as unknown as ModifierGroup[];
const names: Record<string, string> = { M: "Margherita", L: "Lemonade", N: "No ice", O: "No onion", C: "Cheese" };
const nameOf = (id: string) => names[id];

describe("a line's options", () => {
  it("read as nested rows, a half as ½, more than one with ×, a note as the kitchen's", () => {
    const choices = parseChoices([
      { menu_item_id: "M", modifier_group_id: "HALVES", quantity: 1, display_name: "Margherita" },
      { menu_item_id: "C", quantity: 2, display_name: "Cheese" },
      { menu_item_id: "L", quantity: 1, display_name: "Lemonade" },
      { menu_item_id: "N", parent_index: 2, quantity: 1, display_name: "No ice" },
      { menu_item_id: "O", modifier_group_id: "NOTES", quantity: 1, display_name: "No onion" },
    ]);
    expect(choiceRows(choices, [], nameOf, groups).map((row) => [row.text, row.depth, row.kitchenOnly])).toEqual([
      ["½ Margherita", 1, false],
      ["Cheese ×2", 1, false],
      ["Lemonade", 1, false],
      ["No ice", 2, false],
      ["No onion", 1, true],
    ]);
  });

  it("take the captured name when the price book no longer names the item, and read old lines flat", () => {
    const choices = parseChoices([{ menu_item_id: "GONE", quantity: 1, display_name: "Old topping" }]);
    expect(choiceRows(choices, [], nameOf, groups)[0]?.text).toBe("Old topping");
    expect(choiceRows(undefined, ["M", "X"], nameOf, groups).map((row) => row.text)).toEqual(["Margherita", "X"]);
  });

  it("refuse a malformed tree rather than draw half of it, and ignore a parent that points forward", () => {
    expect(parseChoices([{ quantity: 1 }])).toBeUndefined();
    expect(parseChoices([])).toBeUndefined();
    expect(parseChoices([{ menu_item_id: "A", parent_index: 3 }])?.[0]?.parent).toBeNull();
  });
});
