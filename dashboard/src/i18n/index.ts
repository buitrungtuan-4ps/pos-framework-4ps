// The i18n runtime (ADR-0020): ICU MessageFormat over the platform `Intl`, with `en` the enforced
// floor. `t(key, args)` reads the active locale (a signal, so a locale change re-renders every
// caller) and formats the message with intl-messageformat. Each language's catalogue is filled with
// the English message for any key it lacks when the console is built (`scripts/filled-catalogues.mjs`),
// so the floor holds without English being downloaded beside it — never a blank, never a raw key on a
// merged build. `en.json` is the canonical key list; `MessageKey` makes a typo a type error.

import { createSignal } from "solid-js";
import { IntlMessageFormat } from "intl-messageformat";

import type en from "./en.json";

export type MessageKey = keyof typeof en;
export type Locale = "en" | "vi" | "ja";

export const LOCALES: readonly Locale[] = ["en", "vi", "ja"];

/**
 * The languages whose catalogue an AI drafted (ADR-0273 decision 1, the register's `ai_drafted`):
 * the locale switcher labels them as an AI translation until HQ marks them reviewed.
 */
export const AI_DRAFTED: readonly Locale[] = ["ja"];

// The AI-drafted languages the chain marked reviewed (ADR-0273 decision 3), from its settings.
const [reviewed, setReviewed] = createSignal<readonly string[]>([]);

// The catalogues this page holds. None ships in the entry chunk: each language, English included, is
// a chunk of its own, already filled with English for any key it lacks, fetched when first wanted.
// The entry once carried the whole English catalogue as the run-time floor, so a Vietnamese manager
// downloaded two catalogues before the first screen (measured, docs/capacity-and-reliability.md). A
// signal, so a catalogue that arrives re-renders whatever drew from it.
const [catalogues, setCatalogues] = createSignal<Partial<Record<Locale, Record<string, string>>>>({});

// Each catalogue's chunk. A literal `import()` per language, so the bundler can see and split each.
const FETCH: Record<Locale, () => Promise<{ default: Record<string, string> }>> = {
  en: () => import("virtual:catalogue/en"),
  vi: () => import("virtual:catalogue/vi"),
  ja: () => import("virtual:catalogue/ja"),
};

/** Fetches `code`'s filled catalogue once; resolves when it is held, rejects when the fetch fails. */
export async function loadCatalogue(code: Locale): Promise<void> {
  if (catalogues()[code] !== undefined) {
    return;
  }
  const { default: catalogue } = await FETCH[code]();
  setCatalogues((held) => ({ ...held, [code]: catalogue }));
}

/** Fetches `code`'s catalogue, and English instead when that fetch fails; never rejects. */
async function loadOrFloor(code: Locale): Promise<void> {
  try {
    await loadCatalogue(code);
  } catch {
    await loadCatalogue("en").catch(() => undefined);
  }
}

// A language's own name, shown in the switcher. An endonym is written in that language and is never
// itself translated — "Tiếng Việt" reads the same whatever the active locale — so it lives here, not
// in the message catalogues.
const ENDONYMS: Record<Locale, string> = { en: "English", vi: "Tiếng Việt", ja: "日本語" };

/** The language's own name, for the locale switcher. */
export function localeName(code: Locale): string {
  return ENDONYMS[code];
}

/** Whether `code`'s catalogue is an AI draft that must be labelled as one: until the chain marks it reviewed. */
export function isAiDrafted(code: Locale): boolean {
  return AI_DRAFTED.includes(code) && !reviewed().includes(code);
}

const LOCALE_KEY = "pos.dashboard.locale";

// The starting locale: the operator's last choice (per browser), else the browser's own preference
// when it is one we ship, else the enforced `en` floor.
function loadLocale(): Locale {
  try {
    const stored = localStorage.getItem(LOCALE_KEY);
    const known = LOCALES.find((code) => code === stored);
    if (known !== undefined) {
      return known;
    }
  } catch {
    // Private windows and blocked site-data throw on access; fall through to the browser hint.
  }
  try {
    const primary = navigator.language.toLowerCase().split("-")[0];
    const preferred = LOCALES.find((code) => code === primary);
    if (preferred !== undefined) {
      return preferred;
    }
  } catch {
    // No navigator (non-browser context): the en floor.
  }
  return "en";
}

const [locale, setLocaleSignal] = createSignal<Locale>(loadLocale());
export { locale };

// The starting language's catalogue before anything renders, so a Vietnamese operator's first paint
// is Vietnamese, not English and then Vietnamese. A failed fetch starts on the `en` floor instead of
// failing the page.
await loadOrFloor(locale());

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

// The language most recently asked for, which a catalogue arriving late checks it still is.
let wanted: Locale = locale();

function apply(next: Locale): void {
  setLocaleSignal(next);
  document.documentElement.lang = next;
  document.documentElement.dir = directionOf(next);
}

/**
 * Switches to `next` and remembers it. A held catalogue switches at once; one not yet fetched keeps
 * the current language on screen until it arrives, so the page never flashes English between the
 * two. A fetch that fails switches anyway, onto the `en` floor (or, with that unreachable too, the
 * catalogue already on screen).
 */
export function setLocale(next: Locale): void {
  wanted = next;
  try {
    localStorage.setItem(LOCALE_KEY, next);
  } catch {
    // Persistence is a convenience; a failure to store is not an error worth surfacing.
  }
  if (catalogues()[next] !== undefined) {
    apply(next);
    return;
  }
  // Only the last language asked for is applied: a slow fetch for one the operator has since moved
  // past must not switch the page back to it.
  const settle = (): void => {
    if (wanted === next) {
      apply(next);
    }
  };
  void loadOrFloor(next).then(settle);
}

/**
 * The catalogue `active` reads: its own; else English, when its fetch failed; else whichever one
 * the page holds, so a page cut off from the network keeps the words it already shows.
 */
function catalogueFor(active: Locale): Record<string, string> {
  const held = catalogues();
  return held[active] ?? held.en ?? Object.values(held)[0] ?? {};
}

// Compiled formatters are cached by locale+key: intl-messageformat parses the ICU pattern once.
const cache = new Map<string, IntlMessageFormat>();

// HQ's corrections to the console's words (ADR-0273), the chain's `wording.console`. Empty until
// the chain sets them.
const [overrides, setOverrides] = createSignal<Record<string, Record<string, string>>>({});

/**
 * Takes the chain's console texts, each already checked against this console's English catalogue
 * (`soundTexts` in `lib/wording.ts`), and the languages it marked reviewed. Clears the compiled
 * messages, so the next draw shows the new words.
 */
export function applyWording(texts: Record<string, Record<string, string>>, reviewedLanguages: readonly string[]): void {
  setOverrides(texts);
  setReviewed(reviewedLanguages);
  cache.clear();
}

/** Whether the chain marked `code` reviewed, so its AI label no longer shows (ADR-0273 decision 3). */
export function isReviewed(code: string): boolean {
  return reviewed().includes(code);
}

/**
 * The text a key shows in `active`: the chain's correction, else the catalogue's (English filled in
 * at build time). The key itself only when no catalogue could be fetched at all.
 */
function textOf(active: Locale, key: MessageKey): string {
  return overrides()[active]?.[key] ?? catalogueFor(active)[key] ?? key;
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

/**
 * A key the **server** names at run time — a vendor's name, a settings field's label — which this
 * console may not ship yet. Its message when the catalogue has it, else `fallback`, so a vendor
 * added in a newer cloud shows its id rather than nothing (ADR-0153: the form is the provider's
 * schema, and a schema can outrun the console that draws it).
 */
export function tFromServer(key: string, fallback: string): string {
  return Object.hasOwn(catalogueFor(locale()), key) ? t(key as MessageKey) : fallback;
}
