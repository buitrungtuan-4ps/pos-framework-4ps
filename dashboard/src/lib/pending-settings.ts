// What «Xem & áp dụng» lists for register settings
// ([ADR-0323](../../../docs/adr/0323-settings-are-authored-then-published.md) decisions 3, 4 and 6,
// [ADR-0326](../../../docs/adr/0326-the-settings-node-is-previewed-not-batch-published.md)).
//
// A `(settings, store)` pair is pending when the dry run of a settings publish at the store would
// change something. The review lists each setting that publish would change, old → new: old is what
// the store runs (its published configuration), new is what the publish makes it run (the preview's
// merge patch). Each row says where the saved value comes from (the scope the authored value is
// written at, from `GET /admin/settings/effective`), and who saved it and when, from the audit
// trail's newest write of that value. A value that needs a recorded confirmation (ADR-0169) shows
// who confirmed its notice.
//
// Rows are grouped by the scope the value is saved at, so a pending edit stays with its scope
// whatever the bar's scope is (decision 6). Applying a row publishes the settings of the stores it
// is pending at; that publish makes live every value saved for those stores (decision 3), and the
// row lists the others it carries.
//
// Pure, so the rows, the grouping and the authors are tested without a cloud.

import type { AuditEntry, EffectiveSetting, SettingDefinition } from "../api/schemas";
import { sameValue } from "./settings-area";

/** A setting's value, as the node carries it. */
export type SettingValue = EffectiveSetting["value"];

/** Where a saved value is written, or `null` when the store now resolves to the default. */
export type SettingSlot = { readonly scope: string; readonly scopeId: string } | null;

/** One setting a settings publish at one store would change. */
export type PendingSetting = {
  readonly setting: SettingDefinition;
  readonly storeId: string;
  /** What the store runs now. */
  readonly before: SettingValue;
  /** What a settings publish makes it run. */
  readonly after: SettingValue;
  readonly slot: SettingSlot;
};

/** Who last wrote a saved value, and whether they confirmed its notice (ADR-0169). */
export type SettingAuthor = { readonly who: string; readonly atMs: number; readonly noticeConfirmed: boolean };

/** One row of the review: a setting saved at one slot, pending at one or more stores. */
export type ReviewRow = {
  readonly key: string;
  readonly setting: SettingDefinition;
  readonly slot: SettingSlot;
  readonly before: SettingValue;
  readonly after: SettingValue;
  readonly stores: readonly string[];
  readonly author: SettingAuthor | null;
};

/** The rows saved at one slot. */
export type ReviewGroup = { readonly slot: SettingSlot; readonly rows: readonly ReviewRow[] };

const objectOf = (value: unknown): Record<string, unknown> | null =>
  value !== null && typeof value === "object" && !Array.isArray(value) ? (value as Record<string, unknown>) : null;

/** The field `setting` names in a configuration document, or `undefined` where it has none. */
export function fieldOf(document: unknown, setting: SettingDefinition): unknown {
  return objectOf(objectOf(document)?.[setting.node])?.[setting.field];
}

/**
 * What a publish would make `setting` read, from the merge patch: the field it sets, or the default
 * where it removes the field or the whole node; `undefined` where the patch leaves it alone.
 */
function patchedValue(setting: SettingDefinition, patch: Record<string, unknown>): SettingValue | undefined {
  if (!Object.hasOwn(patch, setting.node)) {
    return undefined;
  }
  const node = patch[setting.node];
  if (node === null) {
    return setting.default ?? null;
  }
  const fields = objectOf(node);
  if (fields === null || !Object.hasOwn(fields, setting.field)) {
    return undefined;
  }
  return (fields[setting.field] ?? setting.default ?? null) as SettingValue;
}

/**
 * The settings a publish at `storeId` would change, from its preview's merge patch `diff`, what the
 * store runs (`running`, its published configuration document) and where each authored value comes
 * from (`effective`).
 */
export function pendingSettingsAt(
  catalogue: readonly SettingDefinition[],
  storeId: string,
  diff: unknown,
  running: unknown,
  effective: readonly EffectiveSetting[],
): PendingSetting[] {
  const patch = objectOf(diff) ?? {};
  const rows: PendingSetting[] = [];
  for (const setting of catalogue) {
    const after = patchedValue(setting, patch);
    const before = (fieldOf(running, setting) ?? setting.default ?? null) as SettingValue;
    if (after === undefined || sameValue(before, after)) {
      continue;
    }
    const source = effective.find((row) => row.setting_key === setting.setting_key);
    const slot = source?.scope ? { scope: source.scope, scopeId: source.scope_id ?? "" } : null;
    rows.push({ setting, storeId, before, after, slot });
  }
  return rows;
}

/** The slot as one string, for grouping: `default`, or `<scope>:<id>` with the id in upper case. */
export function slotKey(slot: SettingSlot): string {
  return slot === null ? "default" : `${slot.scope}:${slot.scopeId.toUpperCase()}`;
}

/**
 * The audit entry that saved `settingKey` at `slot`, newest first in `entries`: a write or a clear
 * of exactly that slot, or, for a value that now resolves to the default, the newest clear of it.
 */
export function authorOf(entries: readonly AuditEntry[], settingKey: string, slot: SettingSlot): SettingAuthor | null {
  const found = entries.find((entry) => {
    if (entry.entity_type !== "setting" || !["setting.set", "setting.clear"].includes(entry.action)) {
      return false;
    }
    const [key = "", scope = "", scopeId = ""] = entry.entity_id.split(" ");
    if (key !== settingKey) {
      return false;
    }
    return slot === null
      ? entry.action === "setting.clear"
      : scope === slot.scope && scopeId.toUpperCase() === slot.scopeId.toUpperCase();
  });
  if (found === undefined) {
    return null;
  }
  const after = objectOf(found.after);
  return { who: found.actor_email, atMs: found.at_ms, noticeConfirmed: after?.["notice_confirmed"] === true };
}

/**
 * The review's groups: one per slot, in the order a slot is first met, each row one setting saved
 * there with the same old → new at every store it lists.
 */
export function reviewGroups(pending: readonly PendingSetting[], entries: readonly AuditEntry[]): ReviewGroup[] {
  const rows = new Map<string, { row: Omit<ReviewRow, "stores">; stores: string[] }>();
  for (const item of pending) {
    const key = [item.setting.setting_key, slotKey(item.slot), JSON.stringify(item.before), JSON.stringify(item.after)].join("|");
    const held = rows.get(key);
    if (held === undefined) {
      const author = authorOf(entries, item.setting.setting_key, item.slot);
      const { setting, slot, before, after } = item;
      rows.set(key, { row: { key, setting, slot, before, after, author }, stores: [item.storeId] });
    } else if (!held.stores.includes(item.storeId)) {
      held.stores.push(item.storeId);
    }
  }
  const groups = new Map<string, { slot: SettingSlot; rows: ReviewRow[] }>();
  for (const { row, stores } of rows.values()) {
    const group = slotKey(row.slot);
    const full: ReviewRow = { ...row, stores };
    const held = groups.get(group);
    if (held === undefined) {
      groups.set(group, { slot: row.slot, rows: [full] });
    } else {
      held.rows.push(full);
    }
  }
  return [...groups.values()];
}

/**
 * The other settings that applying `row` makes live as well: every other value pending at the
 * stores it lists, since a settings publish compiles all of a store's saved values (decision 3).
 */
export function carriedWith(row: ReviewRow, groups: readonly ReviewGroup[]): ReviewRow[] {
  return groups
    .flatMap((group) => group.rows)
    .filter((other) => other.key !== row.key && other.stores.some((store) => row.stores.includes(store)));
}
