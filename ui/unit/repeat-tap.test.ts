// `state/repeat-tap.ts` (ADR-0321 decision 6): which unsent line a repeat tap raises, and when a tap
// adds a line of its own.

import { describe, expect, it } from "vitest";

import type { MenuItemResponse } from "../src/api/schemas";
import type { Choice } from "../src/state/options";
import { repeatOf, unsentUnits, type Wanted } from "../src/state/repeat-tap";
import type { OrderLine } from "../src/state/store";

const vnd = (amount_minor: number) => ({ currency_code: "VND", amount_minor });

const pizza = {
  menu_item_id: "PIZZA",
  display_name: "Demo pizza",
  unit_price: vnd(150_000),
  sold_by_weight: false,
  available: true,
} as MenuItemResponse;

const large: Choice[] = [{ menuItemId: "LARGE", groupId: "SIZE", quantity: 1, parent: null }];

function line(extra: Partial<OrderLine> = {}): OrderLine {
  return {
    orderLineId: "L1",
    orderId: "O1",
    name: "Demo pizza",
    quantityMilli: 1000,
    lineTotal: vnd(150_000),
    state: "ORDER_LINE_STATE_ADDED",
    modifierMenuItemIds: [],
    menuItemId: "PIZZA",
    ...extra,
  };
}

const wanted = (extra: Partial<Wanted> = {}): Wanted => ({
  item: pizza,
  choices: [],
  note: undefined,
  seat: undefined,
  courseId: undefined,
  unitPrice: vnd(150_000),
  ...extra,
});

describe("a repeat tap", () => {
  it("raises the identical unsent line, at any quantity, once the edge has answered for it", () => {
    expect(repeatOf([line()], wanted())?.orderLineId).toBe("L1");
    expect(repeatOf([line({ pending: true })], wanted())?.orderLineId).toBe("L1");
    expect(repeatOf([line({ quantityMilli: 3000, lineTotal: vnd(450_000) })], wanted())?.orderLineId).toBe("L1");
  });

  it("matches the choices, flat and as a tree", () => {
    const chosen = line({ modifierMenuItemIds: ["LARGE"], lineTotal: vnd(190_000), modifierChoices: [{ menuItemId: "LARGE", groupId: "SIZE", quantity: 1, parent: null, name: "Large" }] });
    expect(repeatOf([chosen], wanted({ choices: large, unitPrice: vnd(190_000) }))?.orderLineId).toBe("L1");
    expect(repeatOf([chosen], wanted())).toBeUndefined();
    expect(repeatOf([line()], wanted({ choices: large, unitPrice: vnd(190_000) }))).toBeUndefined();
  });

  it("adds a line where anything differs", () => {
    expect(repeatOf([line({ state: "ORDER_LINE_STATE_FIRED" })], wanted())).toBeUndefined();
    // A quantity change on its way: the total is still the old one's.
    expect(repeatOf([line({ pending: true, quantityMilli: 2000 })], wanted())).toBeUndefined();
    expect(repeatOf([line({ orderLineId: "pending:1" })], wanted())).toBeUndefined();
    expect(repeatOf([line({ notePresent: true, note: "no basil" })], wanted())).toBeUndefined();
    expect(repeatOf([line()], wanted({ note: "no basil" }))).toBeUndefined();
    expect(repeatOf([line({ seat: 2 })], wanted({ seat: 1 }))).toBeUndefined();
    expect(repeatOf([line({ courseId: "MAINS" })], wanted())).toBeUndefined();
    expect(repeatOf([line({ menuItemId: "OTHER" })], wanted())).toBeUndefined();
    // Repriced, discounted or comped: the line no longer charges the menu's price.
    expect(repeatOf([line({ lineTotal: vnd(120_000) })], wanted())).toBeUndefined();
  });

  it("never merges a weighed or an open-price dish", () => {
    expect(repeatOf([line()], wanted({ item: { ...pizza, sold_by_weight: true } }))).toBeUndefined();
    expect(repeatOf([line()], wanted({ item: { ...pizza, open_price: {} } as MenuItemResponse }))).toBeUndefined();
  });
});

describe("unsentUnits", () => {
  it("counts each dish's unsent units, a line on its way included", () => {
    const units = unsentUnits([
      line({ quantityMilli: 2000 }),
      line({ orderLineId: "pending:1", pending: true }),
      line({ orderLineId: "L2", menuItemId: "TEA", quantityMilli: 1000 }),
    ]);
    expect(units.get("PIZZA")).toBe(3);
    expect(units.get("TEA")).toBe(1);
  });

  it("leaves out a sent line, and counts a weighed line as one dish", () => {
    const units = unsentUnits([line({ state: "ORDER_LINE_STATE_FIRED", quantityMilli: 4000 }), line({ menuItemId: "CHEESE", quantityMilli: 350 })]);
    expect(units.has("PIZZA")).toBe(false);
    expect(units.get("CHEESE")).toBe(1);
  });
});
