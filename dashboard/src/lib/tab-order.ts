// The order of a level of screen tabs (ADR-0312 decision 1): the active display categories under one
// parent, by their authored `sort`, then by name, and the writes that put them in a new order.

import type { DisplayCategory } from "../api/schemas";

/** The active categories directly under `parent` (`null` for the top, the till's tabs), in order. */
export function siblings(categories: readonly DisplayCategory[], parent: string | null): DisplayCategory[] {
  return categories
    .filter((row) => row.status !== "archived" && (row.parent_display_category_id ?? null) === parent)
    .slice()
    .sort((a, b) => a.sort - b.sort || a.name.localeCompare(b.name));
}

/**
 * Moves the category at `from` to `to` and gives every sibling its new index as its `sort`: the
 * categories whose `sort` changes, each with the value to write. Empty when nothing moves.
 */
export function reordered(
  order: readonly DisplayCategory[],
  from: number,
  to: number,
): { row: DisplayCategory; sort: number }[] {
  if (from === to || to < 0 || to >= order.length || from < 0 || from >= order.length) {
    return [];
  }
  const next = order.slice();
  const [moved] = next.splice(from, 1);
  if (moved === undefined) {
    return [];
  }
  next.splice(to, 0, moved);
  return next.flatMap((row, index) => (row.sort === index ? [] : [{ row, sort: index }]));
}

/** The categories that hold at least one active child: the levels besides the top worth ordering. */
export function parentsWithChildren(categories: readonly DisplayCategory[]): DisplayCategory[] {
  const parents = new Set(
    categories.filter((row) => row.status !== "archived").map((row) => row.parent_display_category_id ?? ""),
  );
  return categories.filter((row) => row.status !== "archived" && parents.has(row.display_category_id));
}
