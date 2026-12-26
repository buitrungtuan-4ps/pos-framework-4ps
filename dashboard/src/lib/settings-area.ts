// The Settings area's index: the register's settings in groups, what each group holds that is not
// at its default, what is saved and not applied yet, and a search over keys and labels (UI standard
// v2, step 4.1; [ADR-0323](../../../docs/adr/0323-settings-are-authored-then-published.md)).
//
// # Groups come from the register
//
// A setting's key is `node.field`, and its group is the part before the first dot. The groups are
// the prefixes the catalogue holds, in the order the register first names them, so a setting added
// to the register joins its group, and a new prefix becomes a new group, with nothing listed here. A
// group is labelled `settings.area.group.<prefix>`; one the console has no words for yet shows its
// prefix.
//
// # Not at its default, and not applied
//
// For one store, a setting is not at its default when what the store resolves
// (`GET /admin/settings/effective`) differs from the register's default. With no store in context,
// it is not at its default when a value written at any scope differs from it.
//
// A setting is pending at a store when the dry run of a settings publish there
// (`POST /admin/config/preview` with the node `settings`, ADR-0323 decision 2) would change its field:
// the preview's diff is a merge patch over the store's configuration, so the setting's `node` and
// `field` name the place to look. That is derived, not remembered, as the pending bar's pairs are
// (ADR-0262 decision 1).
//
// Pure apart from the labels, so the grouping and the counts are tested without a cloud.

import type { EffectiveSetting, SettingDefinition, WrittenSetting } from "../api/schemas";
import { t, tFromServer } from "../i18n";
import { formatCount } from "./format";

/** One group: its prefix and its settings, in register order. */
export type SettingGroup = { readonly prefix: string; readonly settings: readonly SettingDefinition[] };

/** What the index says about one group. `pending` is `null` when it could not be read. */
export type GroupCounts = { readonly nonDefault: number; readonly pending: number | null };

/** The prefix of `settingKey`: the part before its first dot, or the whole key when it has none. */
export function groupOf(settingKey: string): string {
  const dot = settingKey.indexOf(".");
  return dot === -1 ? settingKey : settingKey.slice(0, dot);
}

/** The catalogue's settings in groups, each group where the register first names its prefix. */
export function groupSettings(catalogue: readonly SettingDefinition[]): SettingGroup[] {
  const groups = new Map<string, SettingDefinition[]>();
  for (const setting of catalogue) {
    const prefix = groupOf(setting.setting_key);
    const held = groups.get(prefix);
    if (held === undefined) {
      groups.set(prefix, [setting]);
    } else {
      held.push(setting);
    }
  }
  return [...groups].map(([prefix, settings]) => ({ prefix, settings }));
}

/** A value written the same way whatever order its object keys came in. */
function canonical(value: unknown): unknown {
  if (Array.isArray(value)) {
    return value.map(canonical);
  }
  if (value !== null && typeof value === "object") {
    const entries = Object.entries(value as Record<string, unknown>).sort(([a], [b]) => (a < b ? -1 : 1));
    return Object.fromEntries(entries.map(([key, inner]) => [key, canonical(inner)]));
  }
  return value;
}

/** Whether two values, as the node carries them, are the same value. */
export function sameValue(a: unknown, b: unknown): boolean {
  return JSON.stringify(canonical(a ?? null)) === JSON.stringify(canonical(b ?? null));
}

/** The keys whose value at one store differs from the register's default. */
export function nonDefaultAtStore(
  catalogue: readonly SettingDefinition[],
  effective: readonly EffectiveSetting[],
): Set<string> {
  const runs = new Map(effective.map((row) => [row.setting_key, row.value]));
  return new Set(
    catalogue
      .filter((setting) => runs.has(setting.setting_key) && !sameValue(runs.get(setting.setting_key), setting.default))
      .map((setting) => setting.setting_key),
  );
}

/** The keys with a value written at some scope that differs from the register's default. */
export function nonDefaultWritten(
  catalogue: readonly SettingDefinition[],
  written: readonly WrittenSetting[],
): Set<string> {
  const defaults = new Map(catalogue.map((setting) => [setting.setting_key, setting.default]));
  return new Set(
    written
      .filter((row) => defaults.has(row.setting_key) && !sameValue(row.value, defaults.get(row.setting_key)))
      .map((row) => row.setting_key),
  );
}

/**
 * The keys a settings publish at one store would change, read from its preview's merge patch. A
 * node the patch removes changes every field of it; a node it sets changes the fields it names.
 */
export function pendingFromDiff(catalogue: readonly SettingDefinition[], diff: unknown): Set<string> {
  const patch = diff !== null && typeof diff === "object" ? (diff as Record<string, unknown>) : {};
  return new Set(
    catalogue
      .filter((setting) => {
        if (!Object.hasOwn(patch, setting.node)) {
          return false;
        }
        const node = patch[setting.node];
        return node === null || (typeof node === "object" && Object.hasOwn(node, setting.field));
      })
      .map((setting) => setting.setting_key),
  );
}

/** How many of `group`'s settings are in `nonDefault` and in `pending`. */
export function countsOf(
  group: SettingGroup,
  nonDefault: ReadonlySet<string>,
  pending: ReadonlySet<string> | null,
): GroupCounts {
  const keys = group.settings.map((setting) => setting.setting_key);
  return {
    nonDefault: keys.filter((key) => nonDefault.has(key)).length,
    pending: pending === null ? null : keys.filter((key) => pending.has(key)).length,
  };
}

/**
 * `text` as a search compares it: lower case, without tone marks or accents, and «đ» as «d», so
 * «hoa don» finds «Hóa đơn» and «so ban» finds «Số bàn».
 */
export function foldText(text: string): string {
  return text.normalize("NFD").replace(/\p{M}/gu, "").replace(/đ/gu, "d").replace(/Đ/gu, "d").toLowerCase();
}

/** A setting's title in the console's language, or its key where the console has no words yet. */
export function settingLabel(setting: SettingDefinition): string {
  return tFromServer(`settings.item.${setting.setting_key}.title`, setting.setting_key);
}

/** A group's name in the console's language, or its prefix where the console has no words yet. */
export function groupLabel(prefix: string): string {
  return tFromServer(`settings.area.group.${prefix}`, prefix);
}

/**
 * The settings of `group` that `query` finds: every word of it is in the setting's key, its title or
 * its group's name. An empty query finds them all.
 */
export function matchingSettings(
  group: SettingGroup,
  query: string,
  label: (setting: SettingDefinition) => string = settingLabel,
  nameOfGroup: (prefix: string) => string = groupLabel,
): SettingDefinition[] {
  const words = foldText(query).split(/\s+/u).filter((word) => word.length > 0);
  if (words.length === 0) {
    return [...group.settings];
  }
  const groupText = foldText(`${group.prefix} ${nameOfGroup(group.prefix)}`);
  return group.settings.filter((setting) => {
    const key = setting.setting_key;
    const text = `${foldText(`${key} ${key.replace(/[._]/gu, " ")} ${label(setting)}`)} ${groupText}`;
    return words.every((word) => text.includes(word));
  });
}

/** A value in words: a token by its label, a switch as on or off, a number as a count. */
export function valueText(value: EffectiveSetting["value"]): string {
  if (typeof value === "boolean") {
    return value ? t("settings.on") : t("settings.off");
  }
  if (typeof value === "number") {
    return formatCount(value);
  }
  if (typeof value === "string") {
    return tFromServer(`settings.value.${value}`, value);
  }
  return value === null ? t("settings.notSet") : t("settings.area.structured");
}
