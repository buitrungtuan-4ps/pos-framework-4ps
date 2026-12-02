// The till speaks the cashier's words (UX Phase 1), as the console does
// (dashboard/tests/plain-words.test.ts): no "tenant", "edge", "node", "auto-86" or "ULID" outside
// code such as a placeholder or a file name.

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

describe("the till's words", () => {
  it("never say tenant, edge or node, in Vietnamese or English", () => {
    expect(offenders(vi)).toEqual([]);
    expect(offenders(en)).toEqual([]);
  });
});
