// The i18n runtime (ADR-0020): ICU MessageFormat over the platform `Intl`, with `en` the enforced
// floor. `t(key, args)` reads the active locale (a signal, so a locale change re-renders every
// caller), formats the message with intl-messageformat, and falls back to the English catalogue for
// any key a translation is missing — never a blank, never a raw key on a merged build. `en.json` is
// the canonical key list; `MessageKey` makes a typo a type error.

import { createSignal } from "solid-js";
import { IntlMessageFormat } from "intl-messageformat";

import en from "./en.json";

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

// The catalogues this page holds. Only `en` ships in the entry chunk: it is the floor every key
// falls back to and the key list `MessageKey` is typed from. The others are their own chunks, fetched
// when they are first wanted — the console's entry chunk was 1.16 MB, more than two thirds of it the
// two catalogues an operator was not reading (measured, docs/capacity-and-reliability.md). A signal,
// so a catalogue that arrives re-renders whatever drew from the floor.
const [catalogues, setCatalogues] = createSignal<Partial<Record<Locale, Record<string, string>>>>({ en });

// Each catalogue's chunk. A literal `import()` per language, so the bundler can see and split each.
const FETCH: Record<Exclude<Locale, "en">, () => Promise<{ default: Record<string, string> }>> = {
  vi: () => import("./vi.json"),
  ja: () => import("./ja.json"),
};

/**
 * Fetches `code`'s catalogue once; resolves when it is held. A failed fetch rejects and leaves the
 * page on the `en` floor for that language, as a missing key would.
 */
export async function loadCatalogue(code: Locale): Promise<void> {
  if (code === "en" || catalogues()[code] !== undefined) {
    return;
  }
  const { default: catalogue } = await FETCH[code]();
  setCatalogues((held) => ({ ...held, [code]: catalogue }));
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
await loadCatalogue(locale()).catch(() => undefined);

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
 * two. A fetch that fails switches anyway, onto the `en` floor.
 */
export function setLocale(next: Locale): void {
  wanted = next;
  try {
    localStorage.setItem(LOCALE_KEY, next);
  } catch {
    // Persistence is a convenience; a failure to store is not an error worth surfacing.
  }
  if (next === "en" || catalogues()[next] !== undefined) {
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
  loadCatalogue(next).then(settle, settle);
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

/** The text a key shows in `active`: the chain's correction, else the catalogue's, else English. */
function textOf(active: Locale, key: MessageKey): string {
  return overrides()[active]?.[key] ?? messageIn(catalogues()[active] ?? en, key);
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
  return Object.hasOwn(en, key) ? t(key as MessageKey) : fallback;
}
