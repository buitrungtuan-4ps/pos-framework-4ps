// HQ's corrections to the till's words (ADR-0273 decision 2): the `wording` node's till texts, read
// from `GET /api/wording` like any other configuration (`state/registry.ts`) and laid over the
// shipped catalogue by `t()`. Each text is checked again here, because the till that reads it may
// be older or newer than the cloud that took it: a text for a key this till does not ship, one
// whose arguments are not exactly its English message's, one that is not a sound ICU message, and
// one for a key that is never overridden are all dropped, and the catalogue shows. Text only: a
// text is drawn as text, never as markup, and `<`, `>` and control characters are refused.

import { IntlMessageFormat } from "intl-messageformat";

/** Texts by language, then by message key. */
export type Texts = Record<string, Record<string, string>>;

/**
 * The keys never overridden, as `packages/shared/i18n/wording-rules.json` lists them (ADR-0273
 * decision 5): the AI-draft label, which org policy requires. `unit/wording-overrides.test.ts`
 * holds this list to that file.
 */
export const FIXED: readonly string[] = ["language.ai_draft*"];

const MAX_TEXT = 300;

function matches(pattern: string, key: string): boolean {
  const escaped = pattern.replace(/[.+?^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*");
  return new RegExp(`^${escaped}$`).test(key);
}

/** Whether `key` may never be overridden. */
export function isFixed(key: string): boolean {
  return FIXED.some((pattern) => matches(pattern, key));
}

interface Element {
  readonly type: number;
  readonly value?: unknown;
  readonly options?: Record<string, { readonly value: readonly Element[] }>;
  readonly children?: readonly Element[];
}

function collect(elements: readonly Element[], into: Set<string>): void {
  for (const element of elements) {
    // 0 is literal text and 7 a plural's `#`; every other element names an argument.
    if (element.type !== 0 && element.type !== 7 && typeof element.value === "string") {
      into.add(element.value);
    }
    for (const option of Object.values(element.options ?? {})) {
      collect(option.value, into);
    }
    collect(element.children ?? [], into);
  }
}

/** The argument names an ICU message uses, sorted and joined, or `null` when it does not parse. */
export function argumentsOf(message: string): string | null {
  try {
    const names = new Set<string>();
    collect(new IntlMessageFormat(message, "en").getAst() as unknown as readonly Element[], names);
    return [...names].sort().join(",");
  } catch {
    return null;
  }
}

/** Whether `text` is one a till may show in place of `english`. */
export function soundText(text: unknown, english: string | undefined): text is string {
  if (typeof text !== "string" || english === undefined) {
    return false;
  }
  // eslint-disable-next-line no-control-regex
  if (text.length === 0 || text.length > MAX_TEXT || /[<>\u0000-\u001f\u007f]/.test(text)) {
    return false;
  }
  const wanted = argumentsOf(english);
  return wanted !== null && argumentsOf(text) === wanted;
}

/** The texts of `body` a till may show, against its English catalogue `english`. */
export function soundTexts(body: unknown, english: Readonly<Record<string, string>>): Texts {
  const out: Texts = {};
  if (typeof body !== "object" || body === null) {
    return out;
  }
  for (const [language, keyed] of Object.entries(body as Record<string, unknown>)) {
    if (!/^[a-z]{2,3}$/.test(language) || typeof keyed !== "object" || keyed === null) {
      continue;
    }
    const kept: Record<string, string> = {};
    for (const [key, text] of Object.entries(keyed as Record<string, unknown>)) {
      if (Object.hasOwn(english, key) && !isFixed(key) && soundText(text, english[key])) {
        kept[key] = text;
      }
    }
    if (Object.keys(kept).length > 0) {
      out[language] = kept;
    }
  }
  return out;
}
