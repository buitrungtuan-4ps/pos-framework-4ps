// The console speaks the owner's words (UX Phase 1, ux-hq #29, #32, ux-global #19): "tenant",
// "edge", "node", "auto-86" and "ULID" were all over the Vietnamese and English console. A
// placeholder (`{node}`), a file name (`pos-edge.exe`, `/etc/pos-edge/env`) and a config section
// (`[cell]`) are code and keep their names; everything a person reads uses the words in
// docs/languages.md.

import { describe, expect, it } from "vitest";

import en from "../src/i18n/en.json";
import vi from "../src/i18n/vi.json";

const CODE = /\{[^{}]*\}|`[^`]*`|\[\w+\]|[\w./-]*pos-edge[\w./-]*|\/etc\/\S+|cloud\.toml|config\.toml/g;
const JARGON = /\b(tenants?|Tenants?|edges?|Edge|node|auto-86|ULIDs?)\b/;

function offenders(catalogue: Record<string, string>): string[] {
  return Object.entries(catalogue)
    .filter(([, text]) => JARGON.test(text.replace(CODE, "")))
    .map(([key, text]) => `${key}: ${text}`);
}

describe("the console's words", () => {
  it("say chain, store server and part, never tenant, edge or node, in Vietnamese", () => {
    expect(offenders(vi)).toEqual([]);
  });

  it("and in English", () => {
    expect(offenders(en)).toEqual([]);
  });
});
