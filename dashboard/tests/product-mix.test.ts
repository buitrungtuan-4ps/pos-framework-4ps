import { describe, expect, it } from "vitest";

import type { DailyRevenue } from "../src/api/schemas";
import { productMixRows } from "../src/screens/reports/ProductMix";

// ADR-0261 decision 3: "Ordered" as it always read, "Sold" beside it; a day stored before the sold
// figures reads none sold. Fake data only.
const day = (by_item: Record<string, object>) => ({ business_date: "2026-12-01", by_item }) as unknown as DailyRevenue;

describe("the product mix, ordered and sold", () => {
  it("sums each item over the window, both columns, ranked by ordered value", () => {
    const rows = productMixRows([
      day({
        PIZZA: { name: "Pizza (demo)", ordered_qty_milli: 3000, ordered_value: 687_000, sold_qty_milli: 2000, sold_value: 458_000 },
        TEA: { name: "Iced tea (demo)", ordered_qty_milli: 2000, ordered_value: 78_000, sold_qty_milli: 2000, sold_value: 78_000 },
      }),
      day({
        PIZZA: { name: "Pizza (demo)", ordered_qty_milli: 1000, ordered_value: 229_000 },
        SALAD: { name: "Salad (demo)", ordered_qty_milli: 1500, ordered_value: 120_000, sold_qty_milli: 1500, sold_value: 120_000 },
      }),
    ]);
    expect(rows).toEqual([
      { name: "Pizza (demo)", orderedQtyMilli: 4000, orderedValue: 916_000, soldQtyMilli: 2000, soldValue: 458_000 },
      { name: "Salad (demo)", orderedQtyMilli: 1500, orderedValue: 120_000, soldQtyMilli: 1500, soldValue: 120_000 },
      { name: "Iced tea (demo)", orderedQtyMilli: 2000, orderedValue: 78_000, soldQtyMilli: 2000, soldValue: 78_000 },
    ]);
  });

  it("keeps the top ten", () => {
    const many = Object.fromEntries(
      Array.from({ length: 12 }, (_, n) => [`I${n}`, { name: `Item ${n}`, ordered_qty_milli: 1000, ordered_value: n }]),
    );
    expect(productMixRows([day(many)]).map((row) => row.name)[9]).toBe("Item 2");
  });
});
