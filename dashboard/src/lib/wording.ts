// The console's wording editor, without a screen (ADR-0273): which message a key shows at a place,
// where it comes from, and what a staged change writes. The settings `wording.till` (any scope,
// merged per language and key) and `wording.console` (the chain) hold HQ's texts; the catalogue is
// the floor under them. Every check here is the cloud's too, which refuses anything that slips by.

import { IntlMessageFormat } from "intl-messageformat";

import type { WrittenSetting } from "../api/schemas";
import type { Json, SettingScope } from "../api/types";

/** Texts by language, then by message key. */
export type Texts = Record<string, Record<string, string>>;

/** Which front end's words. */
export type Surface = "till" | "console";

/** The setting each surface's texts live in. */
export const SETTING: Record<Surface, string> = { till: "wording.till", console: "wording.console" };

/** The tenant-only list of languages HQ marked reviewed. */
export const REVIEWED = "wording.reviewed_languages";

/** The most texts one written value holds (the register's `max`). */
export const MAX_TEXTS = 400;

/** The longest text. */
export const MAX_TEXT = 300;

/**
 * Key patterns never overridden, and words whose English message the editor warns about, as
 * `packages/shared/i18n/wording-rules.json` holds them (`tests/wording.test.ts` holds the two
 * together).
 */
export const FIXED: readonly string[] = ["settings.item.*.confirm", "language.ai_draft*"];
export const WARNED_WORDS: readonly string[] = ["tax", "invoice", "receipt"];

function matches(pattern: string, key: string): boolean {
  const escaped = pattern.replace(/[.+?^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*");
  return new RegExp(`^${escaped}$`).test(key);
}

/** Whether `key` may never be overridden. */
export function isFixed(key: string): boolean {
  return FIXED.some((pattern) => matches(pattern, key));
}

/** Whether an override of `english` changes a screen about tax, an invoice or a receipt. */
export function isWarned(english: string): boolean {
  const lower = english.toLowerCase();
  return WARNED_WORDS.some((word) => lower.includes(word));
}

interface Element {
  readonly type: number;
  readonly value?: unknown;
  readonly options?: Record<string, { readonly value: readonly Element[] }>;
  readonly children?: readonly Element[];
}

function collect(elements: readonly Element[], into: Set<string>): void {
  for (const element of elements) {
    if (element.type !== 0 && element.type !== 7 && typeof element.value === "string") {
      into.add(element.value);
    }
    for (const option of Object.values(element.options ?? {})) {
      collect(option.value, into);
    }
    collect(element.children ?? [], into);
  }
}

/** The argument names an ICU message uses, sorted, or `null` when it does not parse. */
export function argumentsOf(message: string): string[] | null {
  try {
    const names = new Set<string>();
    collect(new IntlMessageFormat(message, "en").getAst() as unknown as readonly Element[], names);
    return [...names].sort();
  } catch {
    return null;
  }
}

/** What is wrong with `text` as an override of `english`, or `null` when nothing is. */
export type TextFault = "empty" | "too_long" | "markup" | "not_icu" | "arguments";

export function textFault(text: string, english: string): TextFault | null {
  if (text.trim().length === 0) return "empty";
  if (text.length > MAX_TEXT) return "too_long";
  // eslint-disable-next-line no-control-regex
  if (/[<>\u0000-\u001f\u007f]/.test(text)) return "markup";
  const got = argumentsOf(text);
  if (got === null) return "not_icu";
  return (argumentsOf(english) ?? []).join(",") === got.join(",") ? null : "arguments";
}

/** A value as texts, keeping only string texts under language objects. */
export function textsOf(value: Json | undefined): Texts {
  const out: Texts = {};
  if (typeof value !== "object" || value === null || Array.isArray(value)) return out;
  for (const [language, keyed] of Object.entries(value)) {
    if (typeof keyed !== "object" || keyed === null || Array.isArray(keyed)) continue;
    const kept: Record<string, string> = {};
    for (const [key, text] of Object.entries(keyed)) {
      if (typeof text === "string") kept[key] = text;
    }
    out[language] = kept;
  }
  return out;
}

/** A place a value is written at. */
export interface Place {
  readonly scope: SettingScope;
  readonly scopeId: string;
}

/** The value of `settingKey` written exactly at `place`. */
export function writtenAt(values: readonly WrittenSetting[], settingKey: string, place: Place): Texts {
  const row = values.find(
    (value) =>
      value.setting_key === settingKey &&
      value.scope === place.scope &&
      value.scope_id.toUpperCase() === place.scopeId.toUpperCase(),
  );
  return textsOf(row?.value as Json | undefined);
}

/** One staged change: a text, or `null` to take the override at this place away. */
export type Staged = ReadonlyMap<string, string | null>;

/** `language:key`, the staged map's key. */
export function stagedKey(language: string, key: string): string {
  return `${language}:${key}`;
}

/** The value a place holds once `staged` is applied to what it holds now. */
export function withStaged(written: Texts, staged: Staged): Texts {
  const next: Texts = Object.fromEntries(Object.entries(written).map(([language, keyed]) => [language, { ...keyed }]));
  for (const [both, text] of staged) {
    const split = both.indexOf(":");
    const language = both.slice(0, split);
    const key = both.slice(split + 1);
    if (text === null) {
      delete next[language]?.[key];
      if (next[language] && Object.keys(next[language]).length === 0) delete next[language];
    } else {
      next[language] = { ...(next[language] ?? {}), [key]: text };
    }
  }
  return next;
}

/** How many texts a value holds, in every language. */
export function countTexts(texts: Texts): number {
  return Object.values(texts).reduce((sum, keyed) => sum + Object.keys(keyed).length, 0);
}

/** A text a broader place gives, and the place (`scope:id`) that gives it. */
export interface Sourced {
  readonly text: string;
  readonly from: string;
}

/** Texts by language, then key, each with the place it comes from. */
export type Inherited = Record<string, Record<string, Sourced>>;

/** The token of a place, `scope:id`, as the place picker names it. */
export function placeToken(scope: SettingScope, scopeId: string): string {
  return `${scope}:${scopeId}`;
}

/** The broader places a place inherits from, by how specific each is (lower wins). */
export interface Reach {
  readonly tenantId: string;
  /** The store's brand, for a store. */
  readonly brandId?: string | null;
  /** The active store groups the store is a member of, for a store. */
  readonly groupIds?: readonly string[];
  /** The country the store's published locale names, for a store (ADR-0318). */
  readonly countryCode?: string | null;
}

/** As `pos-cloud-config` `scope_rank`: store group 1, country 2, brand 3, tenant 4 (lower wins). */
function rankIn(reach: Reach, scope: string, scopeId: string): number | null {
  const same = (a: string, b: string) => a.toUpperCase() === b.toUpperCase();
  if (scope === "SETTING_SCOPE_STORE_GROUP") return (reach.groupIds ?? []).some((id) => same(id, scopeId)) ? 1 : null;
  if (scope === "SETTING_SCOPE_COUNTRY") return reach.countryCode && same(reach.countryCode, scopeId) ? 2 : null;
  if (scope === "SETTING_SCOPE_BRAND") return reach.brandId && same(reach.brandId, scopeId) ? 3 : null;
  if (scope === "SETTING_SCOPE_TENANT") return same(reach.tenantId, scopeId) ? 4 : null;
  return null;
}

/**
 * What the broader places in `reach` give for `settingKey`, merged per language and key as the cloud
 * merges them for a store (`pos-cloud-config` `wording_check::merged`): the chain, then the brand,
 * then the country, then the store groups, a more specific place's text replacing a broader one's; between two groups
 * the one written later wins, and the lower id breaks a tie.
 */
export function inheritedFrom(values: readonly WrittenSetting[], settingKey: string, reach: Reach): Inherited {
  const reaching = values
    .filter((value) => value.setting_key === settingKey)
    .map((value) => ({ value, rank: rankIn(reach, value.scope, value.scope_id) }))
    .filter((entry): entry is { value: WrittenSetting; rank: number } => entry.rank !== null)
    .sort(
      (a, b) =>
        b.rank - a.rank ||
        Date.parse(a.value.update_time) - Date.parse(b.value.update_time) ||
        (a.value.scope_id < b.value.scope_id ? 1 : a.value.scope_id > b.value.scope_id ? -1 : 0),
    );
  const out: Inherited = {};
  for (const { value } of reaching) {
    const from = placeToken(value.scope as SettingScope, value.scope_id);
    for (const [language, keyed] of Object.entries(textsOf(value.value as Json | undefined))) {
      const into = (out[language] ??= {});
      for (const [key, text] of Object.entries(keyed)) into[key] = { text, from };
    }
  }
  return out;
}

/** For each key, the other keys whose English message is the same text, fixed keys left out. */
export function sharedEnglish(english: Readonly<Record<string, string>>): ReadonlyMap<string, readonly string[]> {
  const byText = new Map<string, string[]>();
  for (const [key, text] of Object.entries(english)) {
    if (isFixed(key)) continue;
    byText.set(text, [...(byText.get(text) ?? []), key]);
  }
  const out = new Map<string, readonly string[]>();
  for (const keys of byText.values()) {
    if (keys.length < 2) continue;
    for (const key of keys) out.set(key, keys.filter((other) => other !== key));
  }
  return out;
}

/** One key as the editor lists it. */
export interface Row {
  readonly key: string;
  /** The English message: what the arguments must match. */
  readonly english: string;
  /** What the shipped catalogue says in the language, or English where it has none. */
  readonly shipped: string;
  /** HQ's text at this place, if any. */
  readonly here: string | undefined;
  /** The text a broader place gives and this one does not override, if any. */
  readonly inherited: string | undefined;
  /** The place (`scope:id`) that gives `inherited`. */
  readonly inheritedFrom: string | undefined;
  /** The other keys whose English message is the same text. */
  readonly sameText: readonly string[];
  /** The text staged here, `null` for a staged removal, `undefined` when nothing is staged. */
  readonly staged: string | null | undefined;
}

/** What the key shows once its staged change is applied. */
export function shownText(row: Row): string {
  if (row.staged !== undefined) return row.staged ?? row.inherited ?? row.shipped;
  return row.here ?? row.inherited ?? row.shipped;
}

/**
 * The rows of `language`, matching `query` against the key, the shipped text and the text shown
 * (case-insensitive), fixed keys left out, at most `limit` of them.
 */
export function rowsOf(input: {
  readonly language: string;
  readonly english: Readonly<Record<string, string>>;
  readonly catalogue: Readonly<Record<string, string>>;
  readonly here: Texts;
  readonly inherited: Inherited;
  readonly shared?: ReadonlyMap<string, readonly string[]>;
  readonly staged: Staged;
  readonly query: string;
  readonly onlyChanged: boolean;
  readonly limit: number;
}): Row[] {
  const needle = input.query.trim().toLocaleLowerCase();
  const rows: Row[] = [];
  for (const [key, english] of Object.entries(input.english)) {
    if (isFixed(key)) continue;
    const row: Row = {
      key,
      english,
      shipped: input.catalogue[key] ?? english,
      here: input.here[input.language]?.[key],
      inherited: input.inherited[input.language]?.[key]?.text,
      inheritedFrom: input.inherited[input.language]?.[key]?.from,
      sameText: input.shared?.get(key) ?? [],
      staged: input.staged.has(stagedKey(input.language, key))
        ? (input.staged.get(stagedKey(input.language, key)) ?? null)
        : undefined,
    };
    if (input.onlyChanged && row.here === undefined && row.staged === undefined) continue;
    if (
      needle.length > 0 &&
      ![key, row.shipped, shownText(row), english].some((text) => text.toLocaleLowerCase().includes(needle))
    ) {
      continue;
    }
    rows.push(row);
    if (rows.length >= input.limit) break;
  }
  return rows;
}

/** Whether the AI-draft label shows for `language`: drafted, and not marked reviewed. */
export function showsAiLabel(language: string, drafted: readonly string[], reviewed: readonly string[]): boolean {
  return drafted.includes(language) && !reviewed.includes(language);
}

/** The reviewed list once `language` is marked reviewed. */
export function markReviewed(reviewed: readonly string[], language: string): string[] {
  return reviewed.includes(language) ? [...reviewed] : [...reviewed, language];
}

/** The texts of `value` a front end may show against its English catalogue: the rest dropped. */
export function soundTexts(value: Json | undefined, english: Readonly<Record<string, string>>): Texts {
  const out: Texts = {};
  for (const [language, keyed] of Object.entries(textsOf(value))) {
    if (!/^[a-z]{2,3}$/.test(language)) continue;
    const kept = Object.fromEntries(
      Object.entries(keyed).filter(
        ([key, text]) => Object.hasOwn(english, key) && !isFixed(key) && textFault(text, english[key] ?? "") === null,
      ),
    );
    if (Object.keys(kept).length > 0) out[language] = kept;
  }
  return out;
}
