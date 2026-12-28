// What a kiosk offers: nothing the edge would refuse for want of a choice, a weight or a price.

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
const rule = (min_select: number) => ({ modifier_assignments: [{ modifier_group_id: "size", min_select, max_select: 2 }] });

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

  it("leaves out an item with a group that must be answered, and keeps one that may be skipped", () => {
    expect(offered(item("must", { modifier_group_ids: ["size"] }), item("may", { modifier_group_ids: ["extra"] }))).toEqual(["may"]);
  });

  it("goes by the item's own rule before its group's", () => {
    expect(offered(item("eased", { modifier_group_ids: ["size"], ...rule(0) }), item("held", { modifier_group_ids: ["size"], ...rule(2) }))).toEqual(["eased"]);
  });

  it("leaves out a size or a topping, and keeps a dish that is also part of a set", () => {
    expect(offered(item("pizza", { modifier_group_ids: ["extra"] }), item("cheese"))).toEqual(["pizza"]);
    expect(offered(item("set", { kind: "ITEM_KIND_COMBO", modifier_group_ids: ["size"] }), item("small"))).toEqual(["small"]);
  });

  it("offers nothing before the menu is read", () => {
    expect(kioskItems(null)).toEqual([]);
  });
});
