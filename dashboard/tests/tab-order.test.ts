// The order of a level of screen tabs (ADR-0312 decision 1): siblings by `sort` then name, archived
// ones left out, and a move rewrites only the `sort` of the categories it shifts.

import { describe, expect, it } from "vitest";

import type { DisplayCategory } from "../src/api/schemas";
import { parentsWithChildren, reordered, siblings } from "../src/lib/tab-order";

const category = (id: string, name: string, sort: number, parent: string | null = null, status: "active" | "archived" = "active") =>
  ({
    display_category_id: id,
    tenant_id: "T",
    name,
    sort,
    parent_display_category_id: parent,
    status,
    etag: `"${id}"`,
  }) as unknown as DisplayCategory;

const rows = [
  category("A", "Pizza", 0),
  category("B", "Drinks", 0),
  category("C", "Desserts", 2),
  category("D", "Old", 1, null, "archived"),
  category("E", "Wine", 0, "B"),
  category("F", "Beer", 1, "B"),
];

describe("the order of the screen tabs", () => {
  it("lists a level's active categories by sort, then by name", () => {
    expect(siblings(rows, null).map((row) => row.name)).toEqual(["Drinks", "Pizza", "Desserts"]);
    expect(siblings(rows, "B").map((row) => row.name)).toEqual(["Wine", "Beer"]);
  });

  it("rewrites only the sorts a move shifts", () => {
    const order = siblings(rows, null);
    const writes = reordered(order, 2, 0);
    expect(writes.map(({ row, sort }) => [row.name, sort])).toEqual([
      ["Desserts", 0],
      ["Drinks", 1],
      ["Pizza", 2],
    ]);
    expect(reordered(order, 1, 1)).toEqual([]);
    expect(reordered(order, 0, 5)).toEqual([]);
  });

  it("offers each category that holds active children as a level to order", () => {
    expect(parentsWithChildren(rows).map((row) => row.name)).toEqual(["Drinks"]);
  });
});
