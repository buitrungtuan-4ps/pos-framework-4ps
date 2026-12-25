// A display category may hold child categories (ADR-0288): the till shows a category when it, or
// anything below it, sells something the price book prices.

import { describe, expect, it } from "vitest";

import type { LayoutCategory } from "../src/api/schemas";
import { sellingCategories, tabsOf } from "../src/state/layout-tree";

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

// The store's opening tab and favourites row (ADR-0312 decision 3).
describe("the tabs of a layout", () => {
  const layout = [category("pizza", ["m"]), category("drinks", ["cola"]), category("fav", ["m"]), category("empty", [])];
  const selling = new Set(["pizza", "drinks", "fav"]);

  it("draws the favourites category as a row, not a tab, and opens on the store's tab", () => {
    const { tabs, favourites, opening } = tabsOf(layout, selling, { opening: "drinks", favourites: "fav" });
    expect(tabs.map((tab) => tab.display_category_id)).toEqual(["pizza", "drinks"]);
    expect(favourites?.display_category_id).toBe("fav");
    expect(opening?.display_category_id).toBe("drinks");
  });

  it("opens on the first tab where the store names none, or one that is not a tab", () => {
    expect(tabsOf(layout, selling, { opening: null, favourites: null }).opening?.display_category_id).toBe("pizza");
    expect(tabsOf(layout, selling, { opening: "fav", favourites: "fav" }).opening?.display_category_id).toBe("pizza");
    expect(tabsOf(layout, selling, { opening: "empty", favourites: null }).opening?.display_category_id).toBe("pizza");
  });

  it("draws no favourites row for a category that sells nothing", () => {
    expect(tabsOf(layout, selling, { opening: null, favourites: "empty" }).favourites).toBeUndefined();
  });
});
