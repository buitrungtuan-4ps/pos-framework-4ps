// Editing a setting in the Settings area (UI standard v2, step 4.2;
// [ADR-0323](../../../docs/adr/0323-settings-are-authored-then-published.md) decisions 1 and 5).
//
// An edit is saved as authored, with `publish: false`, at the place the pending-changes bar's
// "Áp dụng cho" names; «Xem & áp dụng» makes it live. The area edits the three kinds a single field
// holds (on/off, a choice, a whole number); a list or a template is still changed in Shared
// settings, where its structured editor is.
//
// # Revert
//
// A changed row offers a one-tap revert: it makes the store in context resolve again to what it
// runs, saving without publishing, so the row is no longer pending. It works at the place the saved
// value comes from: it clears that value, and if the value below it is not what the store runs
// either, it saves what the store runs there instead. When the store resolves to the default because
// a value was cleared, it saves what the store runs at the bar's place.

import type { EffectiveSetting, SettingDefinition, WrittenSetting } from "../api/schemas";
import type { SettingScope } from "../api/types";
import type { SettingSlot, SettingValue } from "./pending-settings";
import { ownRouteNote } from "./setting-source";
import { sameValue } from "./settings-area";

const BOOL = "SETTING_KIND_BOOL";
const CHOICE = "SETTING_KIND_CHOICE";
const INT = "SETTING_KIND_INT";

/** Where an edit is saved: the bar's scope and the tenant, brand, country, group or store it names. */
export type EditPlace = { readonly scope: SettingScope; readonly scopeId: string };

/** The bounds a whole number takes, when the catalogue gave both. */
export function boundsOf(setting: SettingDefinition): { min: number; max: number } | null {
  return setting.kind === INT && typeof setting.min === "number" && typeof setting.max === "number"
    ? { min: setting.min, max: setting.max }
    : null;
}

/** Whether the area draws an editor for `setting`: one field, of a kind it knows, written here. */
export function editableInArea(setting: SettingDefinition): boolean {
  if (ownRouteNote(setting.setting_key) !== undefined) {
    return false;
  }
  switch (setting.kind) {
    case BOOL:
      return true;
    case CHOICE:
      return (setting.values ?? []).length > 0;
    case INT:
      return boundsOf(setting) !== null;
    default:
      return false;
  }
}

/** Whether `value` is one `setting` takes, checked before the cloud does. */
export function takesValue(setting: SettingDefinition, value: SettingValue | undefined): boolean {
  switch (setting.kind) {
    case BOOL:
      return typeof value === "boolean";
    case CHOICE:
      return typeof value === "string" && (setting.values ?? []).includes(value);
    case INT: {
      const bounds = boundsOf(setting);
      return bounds !== null && typeof value === "number" && Number.isInteger(value) && value >= bounds.min && value <= bounds.max;
    }
    default:
      return false;
  }
}

/**
 * The value an editor starts from: the one saved at `place`, else what the store in context
 * resolves to, else the default.
 */
export function startingValue(
  setting: SettingDefinition,
  place: EditPlace,
  written: readonly WrittenSetting[],
  saved: EffectiveSetting | undefined,
): SettingValue {
  const here = written.find(
    (row) =>
      row.setting_key === setting.setting_key &&
      row.scope === place.scope &&
      row.scope_id.toUpperCase() === place.scopeId.toUpperCase(),
  );
  return (here?.value ?? saved?.value ?? setting.default ?? null) as SettingValue;
}

/** The calls a revert makes, handed in so it is tested without a cloud. */
export type RevertApi = {
  unsaveSetting: (tenant: string, key: string, scope: SettingScope, scopeId: string) => Promise<unknown>;
  saveSetting: (tenant: string, key: string, scope: SettingScope, scopeId: string, value: SettingValue) => Promise<unknown>;
  effectiveSettings: (tenant: string, store: string) => Promise<EffectiveSetting[]>;
};

/** Makes `store` resolve `setting` to `runs`, what it runs now, saving without publishing (see the top). */
export async function revertSetting(
  calls: RevertApi,
  tenant: string,
  store: string,
  setting: SettingDefinition,
  from: SettingSlot,
  place: EditPlace,
  runs: SettingValue,
): Promise<void> {
  const key = setting.setting_key;
  if (from === null) {
    await calls.saveSetting(tenant, key, place.scope, place.scopeId, runs);
    return;
  }
  const scope = from.scope as SettingScope;
  if (setting.confirm?.lowered) {
    // Clearing first could lower it at another store for a moment, which the cloud asks a person to confirm.
    await calls.saveSetting(tenant, key, scope, from.scopeId, runs);
    return;
  }
  await calls.unsaveSetting(tenant, key, scope, from.scopeId);
  const below = (await calls.effectiveSettings(tenant, store)).find((row) => row.setting_key === key);
  if (!sameValue(below?.value ?? setting.default ?? null, runs)) {
    await calls.saveSetting(tenant, key, scope, from.scopeId, runs);
  }
}
