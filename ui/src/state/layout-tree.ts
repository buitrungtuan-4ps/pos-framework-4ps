// The till's layout as a tree (ADR-0288): a display category may hold child categories, to the
// depth the cloud allows. The order screen shows the top level as tabs and each level below as a
// headed section; a category with nothing the price book sells, anywhere below it, is not shown.

import type { LayoutButton, LayoutCategory } from "../api/schemas";

/**
 * The ids of every category that sells something, itself or anywhere below it. Built once per
 * layout and price book, so drawing the grid asks a set rather than walking the tree per render.
 */
export function sellingCategories(
  layout: readonly LayoutCategory[],
  priced: (button: LayoutButton) => boolean,
): Set<string> {
  const selling = new Set<string>();
  const visit = (category: LayoutCategory): boolean => {
    // Every child is visited, so a selling grandchild is recorded even when a sibling sold first.
    const below = (category.children ?? []).map(visit).some(Boolean);
    const sells =
      below ||
      category.buttons.some(priced) ||
      category.subcategories.some((subcategory) => subcategory.buttons.some(priced));
    if (sells) {
      selling.add(category.display_category_id);
    }
    return sells;
  };
  layout.forEach(visit);
  return selling;
}
