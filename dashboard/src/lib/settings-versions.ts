// The settings history by version (UI standard v2 step 4.4, ADR-0323 decision 5): what each of a
// store's config versions changed in its settings, who saved each change, and where in the audit
// log the version's acts are.
//
// A version records no author and no list of changes (`GET .../config/versions` answers its id, its
// time and whether it is current), so both are read from what the server already gives: the
// version's effective document against the one before it says *what* changed, setting by setting;
// the settings' audited writes say *who* most likely saved each new value. An audit entry names no
// version either, so the audit link is a window of time: from the version to the next one.

import type { SettingDefinition } from "../api/schemas";
import type { Json } from "../api/types";
import type { SettingChange } from "./settings-history";

/** One setting a version changed at the store: the value it ran before and after. */
export interface VersionChange {
  readonly key: string;
  readonly before: Json | undefined;
  readonly after: Json | undefined;
}

/** `document[node][field]`, or `undefined` when either is absent. */
function fieldOf(document: Json | null, node: string, field: string): Json | undefined {
  if (document === null || typeof document !== "object" || Array.isArray(document)) {
    return undefined;
  }
  const holder = document[node];
  if (holder === null || holder === undefined || typeof holder !== "object" || Array.isArray(holder)) {
    return undefined;
  }
  return holder[field];
}

/** Whether two values are the same JSON. Keys compare in order, as the server writes them. */
export function sameValue(a: Json | undefined, b: Json | undefined): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

/**
 * The settings whose value differs between `before` (the previous version's effective document,
 * `null` for a store's first version) and `after`, in the register's order.
 */
export function versionChanges(
  catalogue: readonly SettingDefinition[],
  before: Json | null,
  after: Json,
): VersionChange[] {
  return catalogue.flatMap((setting) => {
    const was = fieldOf(before, setting.node, setting.field);
    const now = fieldOf(after, setting.node, setting.field);
    return sameValue(was, now) ? [] : [{ key: setting.setting_key, before: was, after: now }];
  });
}

/**
 * The audited write that most likely made `change` live in a version at `storeId`: the latest write
 * of that setting to that value before `beforeMs`, the next version's time (none for the newest), at
 * a place that may reach the store (any place but another store). Not "before the version": a write
 * that publishes is audited just after the version it makes. `undefined` when none is found, such
 * as a value a country pack or a rollback wrote.
 */
export function authorOf(
  writes: readonly SettingChange[],
  change: VersionChange,
  beforeMs: number | undefined,
  storeId: string,
): SettingChange | undefined {
  let found: SettingChange | undefined;
  for (const write of writes) {
    const reaches = write.scope !== "SETTING_SCOPE_STORE" || write.scopeId.toUpperCase() === storeId.toUpperCase();
    const inTime = beforeMs === undefined || write.atMs < beforeMs;
    if (write.key === change.key && inTime && reaches && sameValue(write.after, change.after)) {
      if (found === undefined || write.atMs > found.atMs) {
        found = write;
      }
    }
  }
  return found;
}

/** A version as the list reads it: newest first, as the server answers. */
export interface VersionTime {
  readonly at_ms: number;
}

/**
 * The audit log's window for the version at `index` of `versions` (newest first): from the version
 * to just before the next one, open-ended for the newest. The act that made the version is audited
 * just after it, so it is the window's first entry.
 */
export function auditWindow(versions: readonly VersionTime[], index: number): { since: number; until?: number } {
  const version = versions[index];
  const next = index > 0 ? versions[index - 1] : undefined;
  return { since: version?.at_ms ?? 0, ...(next === undefined ? {} : { until: next.at_ms - 1 }) };
}

/** The audit log's address for `filter`, the query the Audit screen reads its filters from. */
export function auditHref(filter: {
  readonly tenantId?: string;
  readonly entityType?: string;
  readonly entityId?: string;
  readonly since?: number;
  readonly until?: number;
}): string {
  const params = new URLSearchParams();
  if (filter.tenantId) params.set("tenant_id", filter.tenantId);
  if (filter.entityType) params.set("entity_type", filter.entityType);
  if (filter.entityId) params.set("entity_id", filter.entityId);
  if (filter.since !== undefined) params.set("since_ms", String(filter.since));
  if (filter.until !== undefined) params.set("until_ms", String(filter.until));
  const query = params.toString();
  return query ? `/audit?${query}` : "/audit";
}
