// The i18n runtime (ADR-0020): ICU MessageFormat over the platform `Intl`, with `en` the enforced
// floor. `t(key, args)` reads the active locale (a signal, so a locale change re-renders every
// caller), formats the message with intl-messageformat, and falls back to the English catalogue for
// any key a translation is missing — never a blank, never a raw key on a merged build. `en.json` is
// the canonical key list; `MessageKey` makes a typo a type error.

import { createSignal } from "solid-js";
import { IntlMessageFormat } from "intl-messageformat";

import en from "./en.json";
import ja from "./ja.json";
import { type Texts, soundTexts } from "./overrides";
import vi from "./vi.json";

export type MessageKey = keyof typeof en;
export type Locale = "en" | "vi" | "ja";

export const LOCALES: readonly Locale[] = ["en", "vi", "ja"];

/**
 * The languages whose catalogue an AI drafted (ADR-0273 decision 1, the register's `ai_drafted`):
 * the language button labels them as an AI translation until HQ marks them reviewed.
 */
export const AI_DRAFTED: readonly Locale[] = ["ja"];

const CATALOGUES: Record<Locale, Record<string, string>> = { en, vi, ja };

// A language's own name, on the language button. An endonym reads the same whatever the active
// language, so it lives here, not in the catalogues.
const ENDONYMS: Record<Locale, string> = { en: "English", vi: "Tiếng Việt", ja: "日本語" };

/** The language's own name. */
export function localeName(code: Locale): string {
  return ENDONYMS[code];
}

/** The language the language button switches to from `code`: the next one, in the register's order. */
export function nextLocale(code: Locale): Locale {
  return LOCALES[(LOCALES.indexOf(code) + 1) % LOCALES.length] ?? "en";
}

/** Whether `code`'s catalogue is an AI draft that must be labelled as one. */
export function isAiDrafted(code: Locale): boolean {
  return AI_DRAFTED.includes(code);
}

// The tag a date or a time is written with: the language with the region whose conventions the
// till's screens were laid out for (a 24-hour clock, the day before the month in English).
const TAGS: Record<Locale, string> = { en: "en-GB", vi: "vi-VN", ja: "ja-JP" };

/** The BCP 47 tag `Intl` formats dates and times with for the active language. */
export function localeTag(): string {
  return TAGS[locale()];
}

// The language this device's operator chose, kept across reloads (F10). Until it was kept, every
// reload, every tablet that woke and every till that restarted came back in English, and a
// Vietnamese shop tapped the toggle on every device every time. Per device, because the person at a
// till is the one who reads it; wrapped because storage can be unavailable (a private window, a
// locked-down kiosk profile) and a language is not worth failing a boot over.
const CHOSEN = "pos.locale";

function chosen(): Locale | null {
  try {
    const value = globalThis.localStorage?.getItem(CHOSEN);
    return LOCALES.find((candidate) => candidate === value) ?? null;
  } catch {
    return null;
  }
}

// The store's own language, as this device last heard it (pilot run 2, N8). The till learns it from
// `GET /api/locale`, which answers only a signed-in person, so without this every setup, pairing
// and sign-in screen of a reload or a restart was English on a Vietnamese store. Its own key, so it
// never passes for a choice the operator made; wrapped for the same reason as the choice is.
const STORE = "pos.store_locale";

function remembered(): Locale | null {
  try {
    const value = globalThis.localStorage?.getItem(STORE);
    return LOCALES.find((candidate) => candidate === value) ?? null;
  } catch {
    return null;
  }
}

const [locale, setLocaleSignal] = createSignal<Locale>(chosen() ?? remembered() ?? "en");
export { locale };

// The languages written right to left, for a browser whose `Intl.Locale` cannot say (ADR-0271).
const RIGHT_TO_LEFT: ReadonlySet<string> = new Set(["ar", "fa", "he", "ur"]);

/**
 * Which way `tag` is written, for `<html dir>` (ADR-0271 decision 3): the browser's own answer where
 * `Intl.Locale` gives one, else the list above. Every language shipped today is `ltr`.
 */
export function directionOf(tag: string): "ltr" | "rtl" {
  try {
    const info = new Intl.Locale(tag) as unknown as {
      getTextInfo?: () => { direction?: string };
      textInfo?: { direction?: string };
    };
    const direction = info.getTextInfo?.().direction ?? info.textInfo?.direction;
    if (direction === "rtl" || direction === "ltr") {
      return direction;
    }
  } catch {
    // A tag the browser cannot parse falls through to the list.
  }
  return RIGHT_TO_LEFT.has(tag.toLowerCase().split("-")[0] ?? "") ? "rtl" : "ltr";
}

function apply(next: Locale): void {
  setLocaleSignal(next);
  if (typeof document !== "undefined") {
    document.documentElement.lang = next;
    document.documentElement.dir = directionOf(next);
  }
}
apply(locale());

// The operator picked a language: show it, and remember it on this device.
export function setLocale(next: Locale): void {
  apply(next);
  try {
    globalThis.localStorage?.setItem(CHOSEN, next);
  } catch {
    // Shown for this session; the next reload starts from the store's language again.
  }
}

// The store's own display language, as the default for a device whose operator has chosen none.
// `tag` is the BCP 47 tag the store publishes (`vi`, `vi-VN`); a language the till has no catalogue
// for leaves the current one. Never overrides a choice the operator made on this device.
// The language is remembered for the screens before the next sign-in, whatever the operator chose.
export function adoptStoreLanguage(tag: string | undefined): void {
  if (tag === undefined) {
    return;
  }
  const primary = tag.toLowerCase().split("-")[0];
  const match = LOCALES.find((candidate) => candidate === primary);
  if (match === undefined) {
    return;
  }
  try {
    globalThis.localStorage?.setItem(STORE, match);
  } catch {
    // Applied for this session; the screens before the next sign-in start in English.
  }
  if (chosen() === null) {
    apply(match);
  }
}

/**
 * The message `key` has in `catalogue`, or the English one when the catalogue lacks it: `en` is the
 * floor every language falls back to, a key at a time (ADR-0020, docs/languages.md).
 */
export function messageIn(catalogue: Record<string, string>, key: MessageKey): string {
  return catalogue[key] ?? en[key];
}

// Compiled formatters are cached by locale+key: intl-messageformat parses the ICU pattern once.
const cache = new Map<string, IntlMessageFormat>();

// HQ's corrections, by language and key (ADR-0273), from the store's `wording` node. Empty until
// the store publishes one, and then only the texts `./overrides` finds sound.
const [overrides, setOverrides] = createSignal<Texts>({});
const [reviewed, setReviewed] = createSignal<readonly string[]>([]);

/**
 * Takes the store's `GET /api/wording` answer: the till's texts, each checked against this till's
 * English catalogue, and the languages HQ marked reviewed. Clears the compiled messages, so the
 * next draw shows the new words.
 */
export function applyWording(body: unknown): void {
  const read = (body ?? {}) as { till?: unknown; reviewed_languages?: unknown };
  setOverrides(soundTexts(read.till, en));
  setReviewed(
    Array.isArray(read.reviewed_languages)
      ? read.reviewed_languages.filter((tag): tag is string => typeof tag === "string")
      : [],
  );
  cache.clear();
}

/** Whether HQ marked `tag` reviewed for this store's chain (ADR-0273 decision 3). */
export function isReviewed(tag: string): boolean {
  return reviewed().includes(tag);
}

/** The text a key shows in `active`: HQ's correction, else the catalogue's, else English. */
function textOf(active: Locale, key: MessageKey): string {
  return overrides()[active]?.[key] ?? messageIn(CATALOGUES[active], key);
}

function formatter(active: Locale, key: MessageKey): IntlMessageFormat {
  const cacheKey = `${active}:${key}`;
  const cached = cache.get(cacheKey);
  if (cached !== undefined) {
    return cached;
  }
  // en is the floor: a key missing from the active catalogue resolves to English.
  const message = textOf(active, key);
  const compiled = new IntlMessageFormat(message, active);
  cache.set(cacheKey, compiled);
  return compiled;
}

export function t(key: MessageKey, args?: Record<string, string | number>): string {
  const active = locale();
  const message = textOf(active, key);
  // Fast path: a static string with no interpolation is returned as-is, skipping the
  // IntlMessageFormat parse and format. Two characters disqualify it, and both were measured
  // against the real library rather than assumed: `{` opens an argument, and `''` is ICU's escape
  // for a literal apostrophe — `It''s` formats to `It's`, so returning it raw would be wrong.
  // A lone apostrophe (`don't`, `a 'b' c`) is literal in ICU and stays on the fast path.
  if (!args && typeof message === "string" && !message.includes("{") && !message.includes("''")) {
    return message;
  }
  const formatted = formatter(active, key).format(args);
  return typeof formatted === "string" ? formatted : String(formatted);
}
