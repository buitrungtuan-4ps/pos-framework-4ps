// `state/options.ts` (ADR-0291): what the till asks about an item with option groups, the choices
// as a tree, and the price shown. The group pricing cases are `pos_core::menu::selection`'s.

import { describe, expect, it } from "vitest";

import type { MenuItemResponse, ModifierGroup } from "../src/api/schemas";
import {
  askedGroups,
  type Choice,
  choicesSatisfied,
  countIn,
  firstGap,
  flatModifiers,
  groupCharge,
  lessOf,
  type MenuView,
  preselected,
  tapOption,
  unitPriceWith,
  wireChoices,
  withoutChoice,
} from "../src/state/options";

const vnd = (amount_minor: number) => ({ currency_code: "VND", amount_minor });

function item(id: string, price: number, groups: string[] = [], extra: Partial<MenuItemResponse> = {}): MenuItemResponse {
  return {
    menu_item_id: id,
    display_name: id,
    unit_price: vnd(price),
    tax_class_id: "TC",
    tax_rate: { numerator: 8, denominator: 100 },
    modifier_group_ids: groups,
    available: true,
    sold_out: false,
    sold_by_weight: false,
    standalone: true,
    modifier_assignments: [],
    ...extra,
  } as MenuItemResponse;
}

function group(id: string, min: number, max: number, options: [string, number, boolean?, number?][], extra: Partial<ModifierGroup> = {}): ModifierGroup {
  return {
    modifier_group_id: id,
    display_name: id,
    min_select: min,
    max_select: max,
    member_menu_item_ids: options.map(([option]) => option),
    options: options.map(([menu_item_id, price, preselected = false, max_quantity = 1]) => ({
      menu_item_id,
      price: vnd(price),
      preselected,
      max_quantity,
    })),
    pricing_mode: "GROUP_PRICING_MODE_SUM",
    split: false,
    kitchen_only: false,
    ...extra,
  } as ModifierGroup;
}

// A pizza: Size (required, M preselected, L +50k), Cheese (0–3, up to 2 of it), and a Coke whose own
// Ice group (preselected "Ice") nests under it.
const size = group("SIZE", 1, 1, [["M", 0, true], ["L", 50_000]]);
const cheese = group("CHEESE", 0, 3, [["CH", 10_000, false, 2], ["OL", 5_000]]);
const drink = group("DRINK", 0, 1, [["COKE", 20_000]]);
const ice = group("ICE", 1, 1, [["ICE", 0, true], ["NOICE", 0]]);
const pizza = item("PIZZA", 150_000, ["SIZE", "CHEESE", "DRINK"]);
const menu: MenuView = {
  items: new Map(
    [pizza, item("M", 0), item("L", 0), item("CH", 0), item("OL", 0), item("COKE", 25_000, ["ICE"]), item("ICE", 0), item("NOICE", 0)].map(
      (entry) => [entry.menu_item_id, entry],
    ),
  ),
  groups: [size, cheese, drink, ice],
};

describe("what an item asks", () => {
  it("takes the item's own rule and option prices over the group's", () => {
    const own = item("PASTA", 100_000, ["SIZE"], {
      modifier_assignments: [
        {
          modifier_group_id: "SIZE",
          min_select: 0,
          max_select: 1,
          option_overrides: [{ menu_item_id: "L", price: vnd(70_000), preselected: false, max_quantity: 1 }],
        },
      ],
    });
    const [asked] = askedGroups(own, menu);
    expect(asked?.min).toBe(0);
    expect(asked?.options.find((option) => option.menuItemId === "L")?.price).toEqual(vnd(70_000));
  });

  it("offers a group authored before options at its members' own prices", () => {
    const legacy = { ...group("OLD", 0, 1, []), member_menu_item_ids: ["COKE"], options: [] } as ModifierGroup;
    const [asked] = askedGroups(item("X", 1, ["OLD"]), { ...menu, groups: [legacy] });
    expect(asked?.options).toEqual([{ menuItemId: "COKE", price: vnd(25_000), preselected: false, maxQuantity: 1 }]);
  });
});

describe("the choices", () => {
  it("start with what is preselected", () => {
    expect(preselected(pizza, menu)).toEqual([{ menuItemId: "M", groupId: "SIZE", quantity: 1, parent: null }]);
  });

  it("swap on a full single-choice group, count up to an option's limit, then come off", () => {
    const [asked, cheeseAsked] = askedGroups(pizza, menu);
    const large = asked?.options[1];
    const extra = cheeseAsked?.options[0];
    if (asked === undefined || large === undefined || cheeseAsked === undefined || extra === undefined) throw new Error("fixture");
    let choices = tapOption(preselected(pizza, menu), null, asked, large, menu);
    expect(choices.map((choice) => choice.menuItemId)).toEqual(["L"]);
    choices = tapOption(choices, null, cheeseAsked, extra, menu);
    choices = tapOption(choices, null, cheeseAsked, extra, menu);
    expect(countIn(choices, null, "CHEESE")).toBe(2);
    expect(flatModifiers(choices)).toEqual(["L", "CH", "CH"]);
    choices = tapOption(choices, null, cheeseAsked, extra, menu);
    expect(countIn(choices, null, "CHEESE")).toBe(0);
    expect(lessOf([{ menuItemId: "CH", groupId: "CHEESE", quantity: 2, parent: null }], 0)[0]?.quantity).toBe(1);
  });

  it("nest an option's own groups under it, preselected, and say so on the wire", () => {
    const drinkAsked = askedGroups(pizza, menu)[2];
    const coke = drinkAsked?.options[0];
    if (drinkAsked === undefined || coke === undefined) throw new Error("fixture");
    const choices = tapOption(preselected(pizza, menu), null, drinkAsked, coke, menu);
    expect(choices).toEqual([
      { menuItemId: "M", groupId: "SIZE", quantity: 1, parent: null },
      { menuItemId: "COKE", groupId: "DRINK", quantity: 1, parent: null },
      { menuItemId: "ICE", groupId: "ICE", quantity: 1, parent: 1 },
    ]);
    expect(wireChoices(choices)).toEqual([
      { menu_item_id: "M", quantity: 1 },
      { menu_item_id: "COKE", quantity: 1 },
      { menu_item_id: "ICE", quantity: 1, parent_index: 1 },
    ]);
    expect(choicesSatisfied(pizza, choices, menu)).toBe(true);
    // Taking the Coke off takes its ice with it.
    expect(withoutChoice(choices, 1)).toEqual([{ menuItemId: "M", groupId: "SIZE", quantity: 1, parent: null }]);
    // A nested required group left empty holds the line.
    expect(choicesSatisfied(pizza, choices.slice(0, 2), menu)).toBe(false);
  });

  it("are not satisfied while a required group is empty", () => {
    expect(choicesSatisfied(pizza, [], menu)).toBe(false);
    expect(choicesSatisfied(pizza, preselected(pizza, menu), menu)).toBe(true);
  });
});

describe("the first group short", () => {
  it("is the one a press of Add points at, in the order drawn, a nested one under its option", () => {
    expect(firstGap(pizza, [], menu)).toMatchObject({ groupId: "SIZE", parent: null, short: 1 });
    expect(firstGap(pizza, preselected(pizza, menu), menu)).toBeUndefined();
    const nested: Choice[] = [
      { menuItemId: "M", groupId: "SIZE", quantity: 1, parent: null },
      { menuItemId: "COKE", groupId: "DRINK", quantity: 1, parent: null },
    ];
    expect(firstGap(pizza, nested, menu)).toMatchObject({ groupId: "ICE", parent: 1, short: 1 });
  });
});

describe("the price shown", () => {
  it("adds each group by its pricing mode, each choice once per unit, a nested choice into its parent", () => {
    const choices: Choice[] = [
      { menuItemId: "L", groupId: "SIZE", quantity: 1, parent: null },
      { menuItemId: "CH", groupId: "CHEESE", quantity: 2, parent: null },
      { menuItemId: "COKE", groupId: "DRINK", quantity: 1, parent: null },
    ];
    expect(unitPriceWith(pizza, choices, menu)).toEqual(vnd(150_000 + 50_000 + 20_000 + 20_000));
  });

  it("charges halves at the dearer one, or their mean rounded up", () => {
    expect(groupCharge("GROUP_PRICING_MODE_MAX", [150_000, 120_000])).toBe(150_000);
    expect(groupCharge("GROUP_PRICING_MODE_AVERAGE_ROUND_UP", [100_001, 100_000])).toBe(100_001);
    expect(groupCharge("GROUP_PRICING_MODE_SUM", [1, 2])).toBe(3);
    expect(groupCharge("GROUP_PRICING_MODE_MAX", [])).toBe(0);
  });
});
