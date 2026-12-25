// The levels Shared settings offers, derived from the register rather than listed here
// ([ADR-0318](../../../docs/adr/0318-a-setting-may-be-written-for-a-country-the-stores-published-country.md),
// [ADR-0323](../../../docs/adr/0323-settings-are-authored-then-published.md) decision 5). Each
// setting in `GET /admin/settings/catalogue` names the scopes it takes, widest first; the picker
// offers every scope some setting takes, in that order, and a setting that cannot be held at the
// chosen one says so on its own card. A scope added to the register appears with nothing but its
// label, keyed `settings.scope.<scope in lower case, without SETTING_SCOPE_>`; a key the console
// does not ship yet falls back to the raw token.
//
// For a role that sees the pending-changes bar, the bar's "Áp dụng cho" is the picker (ADR-0262
// decision 4), so the two never disagree. `BAR` says which scope each of the bar's levels writes at.

import type { SettingScope } from "../api/types";
import { tFromServer } from "../i18n";
import type { ApplyLevel, ApplyScope } from "./apply-scope";

/** The register scope each of the bar's levels writes at. */
const BAR: Readonly<Record<ApplyLevel, SettingScope>> = {
  all: "SETTING_SCOPE_TENANT",
  brand: "SETTING_SCOPE_BRAND",
  country: "SETTING_SCOPE_COUNTRY",
  group: "SETTING_SCOPE_STORE_GROUP",
  store: "SETTING_SCOPE_STORE",
};
const LEVELS = Object.keys(BAR) as ApplyLevel[];

/**
 * Every scope some setting takes, in the order the register lists them: each setting's own order is
 * kept, and a scope no order places is put where it first appears.
 */
export function scopeLevels(settings: readonly { readonly scopes: readonly string[] }[]): SettingScope[] {
  const seen: SettingScope[] = [];
  const after = new Map<SettingScope, Set<SettingScope>>();
  // The catalogue types a scope as a string; the console reads it as the register's token.
  for (const { scopes } of settings as readonly { readonly scopes: readonly SettingScope[] }[]) {
    scopes.forEach((scope, index) => {
      if (!seen.includes(scope)) {
        seen.push(scope);
        after.set(scope, new Set());
      }
      const previous = scopes[index - 1];
      if (previous !== undefined && previous !== scope) {
        after.get(scope)?.add(previous);
      }
    });
  }
  const levels: SettingScope[] = [];
  while (levels.length < seen.length) {
    const left = seen.filter((scope) => !levels.includes(scope));
    // Orders that disagree cannot all be kept; the first scope left is then placed as it came.
    const next = left.find((scope) => [...(after.get(scope) ?? [])].every((earlier) => levels.includes(earlier)));
    levels.push(next ?? (left[0] as SettingScope));
  }
  return levels;
}

/** A scope in words: "One country". */
export function scopeLabel(scope: SettingScope): string {
  return tFromServer(`settings.scope.${scope.replace(/^SETTING_SCOPE_/, "").toLowerCase()}`, scope);
}

/** Where the bar's scope writes: the scope, and the brand, country, group or store it names. */
export function placeOf(scope: ApplyScope, store: string): { kind: SettingScope; target: string } {
  return { kind: BAR[scope.level], target: scope.level === "store" ? store : "id" in scope ? scope.id : "" };
}

/** The bar's levels that write at one of `levels`. */
export function barLevels(levels: readonly SettingScope[]): ApplyLevel[] {
  return LEVELS.filter((level) => levels.includes(BAR[level]));
}

/**
 * The level a screen opens on: the store in context when one is chosen and a setting takes it,
 * else every store, else the first level offered. With nothing offered yet it is one of the two.
 */
export function openingLevel(levels: readonly SettingScope[], store: string): SettingScope {
  const takes = (scope: SettingScope) => levels.length === 0 || levels.includes(scope);
  if (store && takes(BAR.store)) {
    return BAR.store;
  }
  return takes(BAR.all) ? BAR.all : (levels[0] ?? BAR.all);
}

/**
 * The bar's scope as Shared settings opens on `level` (`openingLevel`), as the screen's own picker
 * would open, or `null` for a level that needs a place chosen first: the bar is then left as it is.
 */
export function barOpening(level: SettingScope): ApplyScope | null {
  if (level === BAR.store) {
    return { level: "store" };
  }
  return level === BAR.all ? { level: "all" } : null;
}
