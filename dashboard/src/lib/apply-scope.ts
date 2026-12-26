// "Áp dụng cho" (ADR-0262 decision 4): one scope picker for the pending-changes bar. The scope
// names which stores the bar looks at and applies to: the store in context, a brand, a country, a
// group or every store. It adds no level: a brand, country or group is the stores in it, read from
// the registry (`Store.brand_id`, each store's published country, `StoreGroupView.store_ids`), and
// each store is previewed and applied as itself. ADR-0318 adds the country, and Shared settings
// follows this picker instead of keeping its own (ADR-0323 decision 5): while it is open it narrows
// the levels offered to those its settings take (`setOfferedLevels`).

import { createSignal } from "solid-js";

import type { Brand, Store, StoreCountry, StoreGroup } from "../api/schemas";
import { actingAdmin } from "../state/session";

/** Where the bar applies. */
export type ApplyScope =
  | { readonly level: "store" }
  | { readonly level: "brand"; readonly id: string }
  | { readonly level: "country"; readonly id: string }
  | { readonly level: "group"; readonly id: string }
  | { readonly level: "all" };

/** One of the bar's levels. */
export type ApplyLevel = ApplyScope["level"];

const [scope, setScope] = createSignal<ApplyScope>({ level: "store" });
export { scope as applyScope, setScope as setApplyScope };

// The levels the screen open can write at, or `null` for every level.
const [offered, setOffered] = createSignal<readonly ApplyLevel[] | null>(null);
export { offered as offeredLevels, setOffered as setOfferedLevels };

// Bumped when a setting is saved, cleared or applied, so the bar and the Settings area read what is
// pending again without waiting for the screen to change.
const [revision, setRevision] = createSignal(0);
export { revision as pendingRevision };

/** Says that something saved or applied may have changed what is pending. */
export function notePendingChange(): void {
  setRevision((count) => count + 1);
}

/** Only a role that may apply sees the bar: owner and admin hold console.config.publish. */
export function mayApplyScope(): boolean {
  const role = actingAdmin()?.role;
  return role === "owner" || role === "admin";
}

const hasId = (level: string): level is "brand" | "country" | "group" =>
  level === "brand" || level === "country" || level === "group";

/** The scope as one string, for a `<select>`: `store`, `all`, or `<level>:<id>`. */
export function scopeKey(value: ApplyScope): string {
  return "id" in value ? `${value.level}:${value.id}` : value.level;
}

/** The scope a `<select>` value names; anything unknown is the store in context. */
export function scopeOf(key: string): ApplyScope {
  const [level = "", id] = key.split(":");
  if (hasId(level) && id) {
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
  countries: readonly StoreCountry[] = [],
): string[] {
  const active = stores.filter((row) => row.status === "active");
  switch (value.level) {
    case "store":
      return context ? [context] : [];
    case "all":
      return active.map((row) => row.store_id);
    case "brand":
      return active.filter((row) => row.brand_id === value.id).map((row) => row.store_id);
    case "country": {
      const inside = countries.filter((row) => row.country_code === value.id).map((row) => row.store_id);
      return active.filter((row) => inside.includes(row.store_id)).map((row) => row.store_id);
    }
    case "group": {
      const members = groups.find((group) => group.group_id === value.id)?.store_ids ?? [];
      return active.filter((row) => members.includes(row.store_id)).map((row) => row.store_id);
    }
  }
}

/** What the picker names its choices by. */
export interface ScopeWords {
  readonly store: (name: string) => string;
  readonly all: string;
  readonly brand: (name: string) => string;
  readonly country: (code: string) => string;
  readonly group: (name: string) => string;
}

/**
 * The picker's choices: the store in context, every store, then each brand, country and group —
 * only the levels `levels` offers, when it is not `null`.
 */
export function scopeChoices(
  storeName: string,
  brands: readonly Brand[],
  groups: readonly StoreGroup[],
  words: ScopeWords,
  countries: readonly string[] = [],
  levels: readonly ApplyLevel[] | null = null,
): { value: string; label: string }[] {
  const all = [
    { level: "store", value: "store", label: words.store(storeName) },
    { level: "all", value: "all", label: words.all },
    ...brands.filter((row) => row.status === "active").map((row) => ({ level: "brand", value: `brand:${row.brand_id}`, label: words.brand(row.name) })),
    ...countries.map((code) => ({ level: "country", value: `country:${code}`, label: words.country(code) })),
    ...groups.filter((row) => row.status === "active").map((row) => ({ level: "group", value: `group:${row.group_id}`, label: words.group(row.name) })),
  ];
  return all
    .filter((choice) => levels === null || levels.includes(choice.level as ApplyLevel))
    .map(({ value, label }) => ({ value, label }));
}
