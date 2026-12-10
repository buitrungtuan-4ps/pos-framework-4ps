// The default sale screen made from the item groups (UX Phase 5, ux-hq #14): a row and a screen tab
// per item group that has items on sale, a button per item in name order, the items in no group on a
// last tab, and a tab of the same name reused rather than doubled. It writes authoring only.

import { beforeEach, describe, expect, it, vi } from "vitest";

import { planDefaultLayout, writeDefaultLayout, DEFAULT_ROW_WIDTH } from "../src/lib/default-layout";
import type { CatalogItem, DisplayCategory, ItemCategory } from "../src/api/schemas";

const createDisplayCategory = vi.fn();
const createLayoutButton = vi.fn();

vi.mock("../src/api/client", () => ({
  api: {
    createDisplayCategory: (...args: unknown[]) => createDisplayCategory(...args),
    createLayoutButton: (...args: unknown[]) => createLayoutButton(...args),
  },
}));

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const group = (id: string, name: string, status = "active") =>
  ({ item_category_id: id, name, status, tenant_id: TENANT, etag: "e" }) as unknown as ItemCategory;
const item = (id: string, name: string, category: string | null, status = "active") =>
  ({
    menu_item_id: id,
    name,
    item_category_id: category,
    status,
    tenant_id: TENANT,
    etag: "e",
  }) as unknown as CatalogItem;

describe("the default layout", () => {
  beforeEach(() => vi.clearAllMocks());

  it("puts each item group on its own row and tab, in name order, with the rest last", () => {
    const plan = planDefaultLayout(
      [
        group("G2", "Pizza"),
        group("G1", "Đồ uống"),
        group("G3", "Trống"),
        group("G4", "Cũ", "archived"),
      ],
      [
        item("I1", "Margherita", "G2"),
        item("I2", "Burrata", "G2"),
        item("I3", "Trà đào", "G1"),
        item("I4", "Khăn lạnh", null),
        item("I5", "Đã ngưng", "G2", "archived"),
      ],
      "Khác",
    );
    // The groups in name order, the empty and archived ones left out, and the rest last.
    expect(plan.tabs).toEqual([...["Pizza", "Đồ uống"].sort((a, b) => a.localeCompare(b)), "Khác"]);
    const where = Object.fromEntries(
      plan.buttons.map((button) => [button.label, [button.tab, button.column, button.row]]),
    );
    expect(where["Burrata"]).toEqual(["Pizza", 0, plan.tabs.indexOf("Pizza")]);
    expect(where["Margherita"]).toEqual(["Pizza", 1, plan.tabs.indexOf("Pizza")]);
    expect(where["Khăn lạnh"]).toEqual(["Khác", 0, plan.tabs.length - 1]);
    expect(where["Đã ngưng"]).toBeUndefined();
    expect(plan.tabs).not.toContain("Trống");
  });

  it("lets a long row flow after the grid rather than run off it", () => {
    const items = Array.from({ length: DEFAULT_ROW_WIDTH + 2 }, (_, index) =>
      item(`I${index}`, `Món ${String(index).padStart(2, "0")}`, "G1"),
    );
    const plan = planDefaultLayout([group("G1", "Pizza")], items, "Khác");
    expect(plan.buttons.filter((button) => button.column === null)).toHaveLength(2);
  });

  it("reuses a screen tab of the same name and writes only authoring", async () => {
    createDisplayCategory.mockResolvedValue({ display_category_id: "D-new" });
    createLayoutButton.mockResolvedValue({});
    const plan = planDefaultLayout(
      [group("G1", "Pizza"), group("G2", "Đồ uống")],
      [item("I1", "Margherita", "G1"), item("I2", "Trà đào", "G2")],
      "Khác",
    );
    const existing = [
      { display_category_id: "D-pizza", name: " pizza ", status: "active" },
    ] as unknown as DisplayCategory[];
    const written = await writeDefaultLayout(TENANT, "SALES_CHANNEL_DINE_IN", plan, existing);

    expect(written).toEqual({ tabs: 1, buttons: 2 });
    expect(createDisplayCategory).toHaveBeenCalledTimes(1);
    expect(createDisplayCategory).toHaveBeenCalledWith(TENANT, "Đồ uống");
    const margherita = createLayoutButton.mock.calls.find((call) => call[2] === "I1");
    expect(margherita?.[3]).toMatchObject({ displayCategoryId: "D-pizza", label: "Margherita" });
  });
});
