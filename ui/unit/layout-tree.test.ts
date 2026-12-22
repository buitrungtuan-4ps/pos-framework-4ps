// A display category may hold child categories (ADR-0288): the till shows a category when it, or
// anything below it, sells something the price book prices.

import { describe, expect, it } from "vitest";

import type { LayoutCategory } from "../src/api/schemas";
import { sellingCategories } from "../src/state/layout-tree";

const button = (menu_item_id: string) => ({ menu_item_id, label: menu_item_id }) as never;
const category = (id: string, items: string[], children: LayoutCategory[] = []) =>
  ({ display_category_id: id, name: id, buttons: items.map(button), subcategories: [], children }) as LayoutCategory;

describe("sellingCategories", () => {
  const priced = (b: { menu_item_id: string }) => b.menu_item_id !== "gone";

  it("keeps a parent whose only priced button is two levels down", () => {
    const layout = [category("drinks", [], [category("wine", [], [category("red", ["chianti"])])])];
    expect([...sellingCategories(layout, priced)].sort()).toEqual(["drinks", "red", "wine"]);
  });

  it("drops a branch whose buttons are all unpriced, and keeps its selling sibling", () => {
    const layout = [category("drinks", [], [category("old", ["gone"]), category("soft", ["cola"])])];
    const selling = sellingCategories(layout, priced);
    expect(selling.has("old")).toBe(false);
    expect(selling.has("soft")).toBe(true);
    expect(selling.has("drinks")).toBe(true);
  });

  it("reads a category from an edge that sends no children", () => {
    const flat = { display_category_id: "pizza", name: "Pizza", buttons: [button("margherita")], subcategories: [] } as LayoutCategory;
    expect(sellingCategories([flat], priced).has("pizza")).toBe(true);
  });
});
