// Where a grant applies, in words (ADR-0294 decision 2): the scope's kind and its name. A grant
// carries ids only (ADR-0070), so the name is looked up in the chain's own lists; a scope that is not
// in them (a newer kind, a store since removed) shows its id rather than nothing, because the grant
// is still real.

import { t, type MessageKey } from "../i18n";

/** The scopes the console offers, widest first. */
export const SCOPE_KINDS = [
  "GRANT_SCOPE_TENANT",
  "GRANT_SCOPE_COUNTRY",
  "GRANT_SCOPE_STORE_GROUP",
  "GRANT_SCOPE_STORE",
] as const;

export type ScopeKind = (typeof SCOPE_KINDS)[number];

const KIND_WORDS: Readonly<Record<ScopeKind, MessageKey>> = {
  GRANT_SCOPE_TENANT: "grants.kind.tenant",
  GRANT_SCOPE_COUNTRY: "grants.kind.country",
  GRANT_SCOPE_STORE_GROUP: "grants.kind.storeGroup",
  GRANT_SCOPE_STORE: "grants.kind.store",
};

const isKind = (kind: string): kind is ScopeKind => (SCOPE_KINDS as readonly string[]).includes(kind);

/** The scope kind's words, or the token itself for one this console does not know. */
export function scopeKindLabel(kind: string): string {
  return isKind(kind) ? t(KIND_WORDS[kind]) : kind;
}

/** The chain's names a scope is labelled from, each keyed by its id or country code in upper case. */
export interface ScopeNames {
  readonly tenant: string;
  readonly countries: ReadonlyMap<string, string>;
  readonly groups: ReadonlyMap<string, string>;
  readonly stores: ReadonlyMap<string, string>;
}

/** The name of the place a grant names: the chain, a country, a store group or a store. */
export function scopeName(grant: { scope_kind: string; scope_id?: string | null }, names: ScopeNames): string {
  const id = (grant.scope_id ?? "").toUpperCase();
  switch (grant.scope_kind) {
    case "GRANT_SCOPE_TENANT":
      return names.tenant || t("grants.kind.tenant");
    case "GRANT_SCOPE_COUNTRY": {
      const country = names.countries.get(id);
      return country ? `${country} (${id})` : id;
    }
    case "GRANT_SCOPE_STORE_GROUP":
      return names.groups.get(id) ?? id;
    case "GRANT_SCOPE_STORE":
      return names.stores.get(id) ?? id;
    default:
      return id;
  }
}

/** A list keyed in upper case, as `ScopeNames` reads it. */
export const namesBy = <T>(rows: readonly T[], key: (row: T) => string, name: (row: T) => string) =>
  new Map(rows.map((row) => [key(row).toUpperCase(), name(row)]));
