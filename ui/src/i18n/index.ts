// The i18n runtime (ADR-0020): ICU MessageFormat over the platform `Intl`, with `en` the enforced
// floor. `t(key, args)` reads the active locale (a signal, so a locale change re-renders every
// caller), formats the message with intl-messageformat, and falls back to the English catalogue for
// any key a translation is missing — never a blank, never a raw key on a merged build. `en.json` is
// the canonical key list; `MessageKey` makes a typo a type error.
//
// Only `en`, the floor, is in the till's entry. Every other catalogue is its own chunk (step 6.1 of
// the UI plan): the one this device starts in is loaded before the first render (`ready`), and the
// rest are fetched when the till is next idle (`prefetchLanguages`), so a switch in the device menu
// is instant once they are in. A switch to one not yet loaded shows a bounded loading state, and a
// catalogue that cannot be loaded (an offline store, an OTA that replaced the files under a running
// page) leaves the language shown and says so (`languageUnavailable`). Which catalogues exist is
// the files in this directory, held to the register by `cargo xtask i18n`; nothing here names one.

import { createSignal } from "solid-js";
import { IntlMessageFormat } from "intl-messageformat";

import en from "./en.json";
import { type Texts, soundTexts } from "./overrides";

export type MessageKey = keyof typeof en;
export type Locale = "en" | "vi" | "ja";

export const LOCALES: readonly Locale[] = ["en", "vi", "ja"];

/**
 * The languages whose catalogue an AI drafted (ADR-0273 decision 1, the register's `ai_drafted`):
 * the language button labels them as an AI translation until HQ marks them reviewed.
 */
export const AI_DRAFTED: readonly Locale[] = ["ja"];

type Catalogue = Record<string, string>;

// Every catalogue but the floor, as a chunk of its own: `import.meta.glob` makes one per file.
const LAZY = import.meta.glob<{ default: Catalogue }>(["./*.json", "!./en.json"]);

// The catalogues this page holds, by language. Bounded by `LOCALES`: one entry per language, ever.
const CATALOGUES = new Map<Locale, Catalogue>([["en", en]]);

// The loads under way, so two asks for one language share a fetch.
const LOADING = new Map<Locale, Promise<boolean>>();

/**
 * How long a switch waits for a catalogue before it gives up and keeps the language shown. The
 * edge answers from the store's own network in milliseconds; this only bounds a load that hangs.
 */
export const LANGUAGE_LOAD_WITHIN_MS = 5_000;

/** Whether `code`'s catalogue is loaded, so showing it is immediate. */
export function isLanguageLoaded(code: Locale): boolean {
  return CATALOGUES.has(code);
}

/**
 * Loads `code`'s catalogue, if it is not loaded already. True once it is; false when it cannot be
 * (no such catalogue, the chunk failed, or it took longer than `within` ms). A failed load is
 * forgotten, so the next ask tries again; one that only ran late still lands for the next switch.
 */
export function loadLanguage(code: Locale, within: number = LANGUAGE_LOAD_WITHIN_MS): Promise<boolean> {
  if (CATALOGUES.has(code)) {
    return Promise.resolve(true);
  }
  let load = LOADING.get(code);
  if (load === undefined) {
    const importer = LAZY[`./${code}.json`];
    if (importer === undefined) {
      return Promise.resolve(false);
    }
    load = importer().then(
      (module) => {
        CATALOGUES.set(code, module.default);
        return true;
      },
      () => false,
    );
    const settled = load;
    void settled.finally(() => {
      if (LOADING.get(code) === settled) {
        LOADING.delete(code);
      }
    });
    LOADING.set(code, settled);
  }
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<boolean>((resolve) => {
    timer = setTimeout(() => resolve(false), within);
  });
  return Promise.race([load, late]).finally(() => clearTimeout(timer));
}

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

// The floor until `ready` has loaded the language this device starts in.
const [locale, setLocaleSignal] = createSignal<Locale>("en");
export { locale };

// The language being loaded for a switch, for the device menu's loading state, and the one that
// could not be, for the notice that says the till kept the language it shows.
const [languageLoading, setLanguageLoading] = createSignal<Locale | null>(null);
const [languageUnavailable, setLanguageUnavailable] = createSignal<Locale | null>(null);
export { languageLoading, languageUnavailable };

/** Clears the notice that a language could not be loaded. */
export function dismissLanguageUnavailable(): void {
  setLanguageUnavailable(null);
}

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

// The latest switch asked for: a slower load an operator has since tapped past never lands.
let latest = 0;

/**
 * Shows `next` once its catalogue is loaded: at once when it is, else after the load, with the
 * device menu's loading state meanwhile. True when `next` is shown. When it cannot be loaded the
 * language shown stays, and the notice names the one that failed.
 */
async function show(next: Locale): Promise<boolean> {
  const ticket = ++latest;
  if (!CATALOGUES.has(next)) {
    setLanguageLoading(next);
    const loaded = await loadLanguage(next);
    if (ticket !== latest) {
      return false;
    }
    setLanguageLoading(null);
    if (!loaded) {
      setLanguageUnavailable(next);
      return false;
    }
  }
  setLanguageLoading(null);
  setLanguageUnavailable(null);
  apply(next);
  return true;
}

// The operator picked a language: show it, and remember it on this device once it is shown.
export function setLocale(next: Locale): Promise<boolean> {
  return show(next).then((shown) => {
    if (shown) {
      try {
        globalThis.localStorage?.setItem(CHOSEN, next);
      } catch {
        // Shown for this session; the next reload starts from the store's language again.
      }
    }
    return shown;
  });
}

/**
 * Loads and shows the language this device starts in — the operator's choice, else the store's as
 * it was last heard — before the first render, so a Vietnamese till never draws in English first.
 * Resolves once it is shown, or, when it cannot be loaded within the bound, in English with the
 * notice. Never rejects: a language is not worth failing a boot over.
 */
export function ready(): Promise<void> {
  return keepAsking(chosen() ?? remembered() ?? "en");
}

/** How long until a language nobody picked by hand, which could not be loaded, is asked for again. */
const ASK_AGAIN_MS = 15_000;

/**
 * Shows the language this device should be in, and goes on asking for one that cannot be loaded until
 * it is shown or another is. After a bad start a kiosk stayed in English until it was restarted, and
 * a guest can act on no notice. A switch made by hand is not repeated: its notice says to try again.
 */
async function keepAsking(next: Locale): Promise<void> {
  if (await show(next)) {
    return;
  }
  const asked = latest;
  const again = async (): Promise<void> => {
    const loaded = await loadLanguage(next);
    if (asked !== latest) {
      return;
    }
    if (loaded) {
      await show(next);
    } else {
      setTimeout(() => void again(), ASK_AGAIN_MS);
    }
  };
  if (languageUnavailable() === next) {
    setTimeout(() => void again(), ASK_AGAIN_MS);
  }
}

/** How long the till waits for an idle moment before it fetches the other catalogues anyway. */
const PREFETCH_WITHIN_MS = 5_000;

/**
 * Fetches every catalogue not yet loaded when the till is next idle, one after another, so a switch
 * in the device menu is immediate. A failure is left for the switch to meet and report.
 */
export function prefetchLanguages(): void {
  const fetchAll = (): void => {
    void LOCALES.filter((code) => !CATALOGUES.has(code)).reduce<Promise<unknown>>(
      (previous, code) => previous.then(() => loadLanguage(code)),
      Promise.resolve(),
    );
  };
  if (typeof requestIdleCallback === "function") {
    requestIdleCallback(fetchAll, { timeout: PREFETCH_WITHIN_MS });
  } else {
    setTimeout(fetchAll, 0);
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
  if (chosen() === null && match !== locale()) {
    void keepAsking(match);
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
  return overrides()[active]?.[key] ?? messageIn(CATALOGUES.get(active) ?? en, key);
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
