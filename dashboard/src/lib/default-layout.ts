// A channel's default sale screen, made from the item groups (UX Phase 5, ux-hq #14).
//
// When a channel has no buttons, the Màn hình bán tab offers "Tạo bố cục mặc định từ nhóm món": one
// screen tab per item group that has active items, named as the group, and one button per active
// item, on the row of its group, in name order. Items in no group go on a last tab. A screen tab of
// the same name that already exists is reused rather than doubled.
//
// It writes authoring only — screen tabs and buttons — exactly as placing them by hand does. Nothing
// reaches a store until the menu is applied through the Áp dụng bar, which previews the menu and its
// layout together; nothing is applied here.

import { api } from "../api/client";
import type { CatalogItem, DisplayCategory, ItemCategory } from "../api/schemas";
import type { KnownSalesChannel } from "./channels";

/** The widest a generated row goes; the rest of a big group flows after the grid. */
export const DEFAULT_ROW_WIDTH = 8;

/** One button the default layout places. */
export interface PlannedButton {
  readonly menuItemId: string;
  readonly label: string;
  readonly tab: string;
  readonly column: number | null;
  readonly row: number | null;
  readonly sort: number;
}

/** What the default layout would write: its tabs, in order, and its buttons. */
export interface DefaultLayoutPlan {
  readonly tabs: readonly string[];
  readonly buttons: readonly PlannedButton[];
}

const byName = <T extends { name: string }>(left: T, right: T) => left.name.localeCompare(right.name);
const key = (name: string) => name.trim().toLocaleLowerCase();

/**
 * The default layout for the tenant's active items: a row per item group that has any, then a row
 * for the items in no group, named `otherTab`.
 */
export function planDefaultLayout(
  groups: readonly ItemCategory[],
  items: readonly CatalogItem[],
  otherTab: string,
): DefaultLayoutPlan {
  const active = items.filter((item) => item.status === "active").slice().sort(byName);
  const rows: { tab: string; items: CatalogItem[] }[] = groups
    .filter((group) => group.status === "active")
    .slice()
    .sort(byName)
    .map((group) => ({
      tab: group.name,
      items: active.filter((item) => item.item_category_id === group.item_category_id),
    }));
  const grouped = new Set(rows.flatMap((row) => row.items.map((item) => item.menu_item_id)));
  rows.push({ tab: otherTab, items: active.filter((item) => !grouped.has(item.menu_item_id)) });
  const filled = rows.filter((row) => row.items.length > 0);
  let sort = 0;
  const buttons = filled.flatMap((row, rowIndex) =>
    row.items.map((item, column) => {
      const placed = column < DEFAULT_ROW_WIDTH;
      sort += 1;
      return {
        menuItemId: item.menu_item_id,
        label: item.name,
        tab: row.tab,
        column: placed ? column : null,
        row: placed ? rowIndex : null,
        sort: sort - 1,
      };
    }),
  );
  return { tabs: filled.map((row) => row.tab), buttons };
}

/**
 * Writes `plan` for `channel`: each tab it names that no active screen tab of the same name already
 * is, then its buttons. Answers how many tabs it created and buttons it placed.
 */
export async function writeDefaultLayout(
  tenant: string,
  channel: KnownSalesChannel,
  plan: DefaultLayoutPlan,
  existing: readonly DisplayCategory[],
): Promise<{ tabs: number; buttons: number }> {
  const tabIds = new Map<string, string>();
  for (const tab of existing) {
    if (tab.status === "active" && !tabIds.has(key(tab.name))) {
      tabIds.set(key(tab.name), tab.display_category_id);
    }
  }
  let created = 0;
  for (const tab of plan.tabs) {
    if (!tabIds.has(key(tab))) {
      const made = await api.createDisplayCategory(tenant, tab);
      tabIds.set(key(tab), made.display_category_id);
      created += 1;
    }
  }
  for (const button of plan.buttons) {
    await api.createLayoutButton(tenant, channel, button.menuItemId, {
      displayCategoryId: tabIds.get(key(button.tab)) ?? "",
      displaySubcategoryId: null,
      label: button.label,
      gridColumn: button.column,
      gridRow: button.row,
      sort: button.sort,
    });
  }
  return { tabs: created, buttons: plan.buttons.length };
}
