// `state/combo.ts` and the store's fold of a combo line (ADR-0295): the dishes under a combo, each
// with the share the edge sent and never one the till worked out; "void this dish" only where the
// store's setting allows it; and a dish voided on any till leaving the line with its share.

import { describe, expect, it } from "vitest";

import type { MenuItemResponse } from "../src/api/schemas";
import { comboDishes, isCombo, parseShares, voidsOneDish, withoutDish } from "../src/state/combo";
import type { ChoiceRow, LineChoice } from "../src/state/line-choices";
import { applyLiveOrders, fold, state } from "../src/state/store";

const vnd = (amount_minor: number) => ({ currency_code: "VND", amount_minor });

const PIZZA = "01FAKEPIZZA000000000000000";
const COLA = "01FAKECOLA0000000000000000";
const NO_ICE = "01FAKENOICE000000000000000";
const MAIN = "01FAKESLOTMAIN000000000000";
const DRINK = "01FAKESLOTDRINK00000000000";

// Set lunch: a pizza in the main slot, a cola in the drink slot, and "no ice" chosen for the cola.
const choices: LineChoice[] = [
  { menuItemId: PIZZA, groupId: MAIN, quantity: 1, parent: null, name: "Margherita" },
  { menuItemId: COLA, groupId: DRINK, quantity: 1, parent: null, name: "Cola" },
  { menuItemId: NO_ICE, groupId: "01FAKEICE00000000000000000", quantity: 1, parent: 1, name: "No ice" },
];
const rows: ChoiceRow[] = choices.map((choice, at) => ({
  key: `${at}`,
  text: choice.name,
  depth: choice.parent === null ? 1 : 2,
  kitchenOnly: false,
}));
const wireShares = [
  { menu_item_id: PIZZA, modifier_group_id: MAIN, quantity: 1, extras_amount: vnd(0), allocated_amount: vnd(50_000) },
  { menu_item_id: COLA, modifier_group_id: DRINK, quantity: 1, extras_amount: vnd(0), allocated_amount: vnd(25_000) },
];

const item = (extra: Partial<MenuItemResponse>) => ({ menu_item_id: "01FAKESET00000000000000000", ...extra }) as MenuItemResponse;

describe("a combo in the price book", () => {
  it("is a combo by its kind, and offers a dish void only where the store reprices", () => {
    expect(isCombo(item({}))).toBe(false);
    expect(isCombo(item({ kind: "ITEM_KIND_COMBO" }))).toBe(true);
    expect(voidsOneDish(item({ kind: "ITEM_KIND_COMBO", combo_component_void: "COMBO_COMPONENT_VOID_REFUSE" }))).toBe(false);
    expect(voidsOneDish(item({ kind: "ITEM_KIND_COMBO" }))).toBe(false);
    expect(
      voidsOneDish(item({ kind: "ITEM_KIND_COMBO", combo_component_void: "COMBO_COMPONENT_VOID_REPRICE_WITHOUT_COMPONENT" })),
    ).toBe(true);
  });
});

describe("a combo line's dishes", () => {
  it("lists each dish with what was chosen under it and the edge's share, in the void's order", () => {
    const dishes = comboDishes(choices, rows, parseShares(wireShares));
    expect(dishes.map((dish) => dish.index)).toEqual([0, 1]);
    expect(dishes[1]?.rows.map((row) => row.text)).toEqual(["Cola", "No ice"]);
    expect(dishes.map((dish) => dish.share?.allocated.amount_minor)).toEqual([50_000, 25_000]);
  });

  it("shows names only, and invents no figure, where the edge sent no shares", () => {
    const dishes = comboDishes(choices, rows, undefined);
    expect(dishes.map((dish) => dish.rows[0]?.text)).toEqual(["Margherita", "Cola"]);
    expect(dishes.every((dish) => dish.share === undefined)).toBe(true);
  });

  it("does not pin a share to the wrong dish when the lists disagree", () => {
    const shares = parseShares([...wireShares].reverse());
    expect(comboDishes(choices, rows, shares).every((dish) => dish.share === undefined)).toBe(true);
  });

  it("reads no shares from a malformed list", () => {
    expect(parseShares([{ menu_item_id: PIZZA }])).toBeUndefined();
    expect(parseShares([])).toBeUndefined();
  });
});

describe("a dish voided off a combo", () => {
  it("takes the dish, what was chosen under it and its share off the line", () => {
    const after = withoutDish(choices, parseShares(wireShares), COLA, DRINK);
    expect(after.removed).toBe(true);
    expect(after.choices?.map((choice) => choice.menuItemId)).toEqual([PIZZA]);
    expect(after.shares?.map((share) => share.menuItemId)).toEqual([PIZZA]);
  });

  it("renumbers what stays under a later dish", () => {
    const after = withoutDish(choices, parseShares(wireShares), PIZZA, MAIN);
    expect(after.choices?.map((choice) => [choice.menuItemId, choice.parent])).toEqual([
      [COLA, null],
      [NO_ICE, 0],
    ]);
  });

  it("is folded from any till's event once, and a read that came first is not taken off again", () => {
    const lineId = "01FAKECOMBOLINE00000000000";
    applyLiveOrders({
      orders: [
        {
          order_id: "01FAKECOMBOORDER0000000000",
          table_id: "TCOMBO",
          open_bill_ids: [],
          lines: [
            {
              order_line_id: lineId,
              menu_item_id: "01FAKESET00000000000000000",
              display_name: "Set lunch",
              quantity: { milli: 1000 },
              line_total: vnd(75_000),
              state: "ORDER_LINE_STATE_FIRED",
              modifier_menu_item_ids: [PIZZA, COLA, NO_ICE],
              modifier_choices: choices.map((choice) => ({
                menu_item_id: choice.menuItemId,
                modifier_group_id: choice.groupId,
                quantity: choice.quantity,
                display_name: choice.name,
                unit_price: vnd(0),
                ...(choice.parent === null ? {} : { parent_index: choice.parent }),
              })),
              component_shares: wireShares,
            },
          ],
        },
      ] as never,
      kitchen: null,
      opensBefore: 0,
    });
    expect(state.lines[lineId]?.menuItemId).toBe("01FAKESET00000000000000000");
    expect(state.lines[lineId]?.componentShares?.length).toBe(2);

    const voided = {
      eventType: "sales.order_line.component_voided",
      payload: { order_line_id: lineId, menu_item_id: COLA, modifier_group_id: DRINK, quantity: 1, amount_delta: vnd(-25_000) },
    };
    fold(voided as never);
    const line = state.lines[lineId];
    expect(line?.lineTotal.amount_minor).toBe(50_000);
    expect(line?.componentShares?.map((share) => share.menuItemId)).toEqual([PIZZA]);
    expect(line?.modifierChoices?.map((choice) => choice.menuItemId)).toEqual([PIZZA]);

    fold(voided as never);
    expect(state.lines[lineId]?.lineTotal.amount_minor).toBe(50_000);
  });
});
