// Whether a text HQ wrote may stand in for a shipped message (ADR-0273 decision 2): one check, so
// the console never saves a correction the till then drops. The parser is handed in, because
// nothing in this directory imports a package.

/** The longest text. */
export const MAX_TEXT = 300;

/** What is wrong with a text as an override of its English message. */
export type TextFault = "empty" | "too_long" | "markup" | "not_icu" | "arguments";

/** Reads an ICU message into its elements, as `intl-messageformat`'s `getAst` does; throws where it is not one. */
export type Parse = (message: string) => unknown;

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

/** The argument names an ICU message uses, sorted, or `null` when it does not parse. */
export function argumentsOf(message: string, parse: Parse): string[] | null {
  try {
    const names = new Set<string>();
    collect(parse(message) as readonly Element[], names);
    return [...names].sort();
  } catch {
    return null;
  }
}

/** What is wrong with `text` as an override of `english`, or `null` when nothing is. */
export function textFault(text: string, english: string, parse: Parse): TextFault | null {
  if (text.trim().length === 0) return "empty";
  if (text.length > MAX_TEXT) return "too_long";
  // eslint-disable-next-line no-control-regex
  if (/[<>\u0000-\u001f\u007f]/.test(text)) return "markup";
  const got = argumentsOf(text, parse);
  if (got === null) return "not_icu";
  return (argumentsOf(english, parse) ?? []).join(",") === got.join(",") ? null : "arguments";
}
