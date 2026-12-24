// "Áp dụng cho" (ADR-0262 decision 4): one scope picker for the pending-changes bar. The scope
// names which stores the bar looks at and applies to: the store in context, a brand, a group or
// every store. It adds no level: a brand or group is the stores in it, read from the registry
// (`Store.brand_id`, `StoreGroupView.store_ids`), and each store is previewed and applied as itself.

import { createSignal } from "solid-js";

import type { Brand, Store, StoreGroup } from "../api/schemas";

/** Where the bar applies. */
export type ApplyScope =
  | { readonly level: "store" }
  | { readonly level: "brand"; readonly id: string }
  | { readonly level: "group"; readonly id: string }
  | { readonly level: "all" };

const [scope, setScope] = createSignal<ApplyScope>({ level: "store" });
export { scope as applyScope, setScope as setApplyScope };

/** The scope as one string, for a `<select>`: `store`, `all`, `brand:<id>` or `group:<id>`. */
export function scopeKey(value: ApplyScope): string {
  return value.level === "brand" || value.level === "group" ? `${value.level}:${value.id}` : value.level;
}

/** The scope a `<select>` value names; anything unknown is the store in context. */
export function scopeOf(key: string): ApplyScope {
  const [level, id] = key.split(":");
  if ((level === "brand" || level === "group") && id) {
    return { level, id };
  }
  return level === "all" ? { level: "all" } : { level: "store" };
}

/** The active stores `value` covers, the store in context for `store`. */
export function storesIn(
  value: ApplyScope,
  context: string,
  stores: readonly Store[],
  groups: readonly StoreGroup[],
): string[] {
  const active = stores.filter((row) => row.status === "active");
  switch (value.level) {
    case "store":
      return context ? [context] : [];
    case "all":
      return active.map((row) => row.store_id);
    case "brand":
      return active.filter((row) => row.brand_id === value.id).map((row) => row.store_id);
    case "group": {
      const members = groups.find((group) => group.group_id === value.id)?.store_ids ?? [];
      return active.filter((row) => members.includes(row.store_id)).map((row) => row.store_id);
    }
  }
}

/** The picker's choices: the store in context, every store, then each brand and each group. */
export function scopeChoices(
  storeName: string,
  brands: readonly Brand[],
  groups: readonly StoreGroup[],
  words: { store: (name: string) => string; all: string; brand: (name: string) => string; group: (name: string) => string },
): { value: string; label: string }[] {
  return [
    { value: "store", label: words.store(storeName) },
    { value: "all", label: words.all },
    ...brands.filter((row) => row.status === "active").map((row) => ({ value: `brand:${row.brand_id}`, label: words.brand(row.name) })),
    ...groups.filter((row) => row.status === "active").map((row) => ({ value: `group:${row.group_id}`, label: words.group(row.name) })),
  ];
}
