// What a kiosk offers: dishes that sell on their own at a set price, and never a size or a topping alone.

import { describe, expect, it } from "vitest";

import type { MenuResponse } from "../src/api/schemas";
import { kioskItems } from "../src/state/kiosk";

const item = (id: string, extra: object = {}) => ({
  menu_item_id: id,
  standalone: true,
  sold_by_weight: false,
  modifier_group_ids: [],
  modifier_assignments: [],
  ...extra,
});

function offered(...items: object[]): string[] {
  const groups = [
    { modifier_group_id: "size", min_select: 1, member_menu_item_ids: ["small"] },
    { modifier_group_id: "extra", min_select: 0, member_menu_item_ids: ["cheese"] },
  ];
  return kioskItems({ items, modifier_groups: groups } as unknown as MenuResponse).map((kept) => kept.menu_item_id);
}

describe("kioskItems", () => {
  it("leaves out what needs a weight, a price, or another item to sit on", () => {
    expect(offered(item("a"), item("b", { sold_by_weight: true }), item("c", { open_price: {} }), item("d", { standalone: false }))).toEqual(["a"]);
  });

  it("offers an item with choices to make, whether they must be made or not", () => {
    expect(offered(item("must", { modifier_group_ids: ["size"] }), item("may", { modifier_group_ids: ["extra"] }))).toEqual(["must", "may"]);
  });

  it("leaves out a size or a topping, and keeps a dish that is also part of a set", () => {
    expect(offered(item("pizza", { modifier_group_ids: ["extra"] }), item("cheese"))).toEqual(["pizza"]);
    expect(offered(item("set", { kind: "ITEM_KIND_COMBO", modifier_group_ids: ["size"] }), item("small"))).toEqual(["set", "small"]);
  });

  it("offers nothing before the menu is read", () => {
    expect(kioskItems(null)).toEqual([]);
  });
});
