// A message missing from a language falls back to English, a key at a time (ADR-0020,
// docs/languages.md). The fallback is written into each language's catalogue when the console is
// built (`scripts/filled-catalogues.mjs`, step 4.6), so the page never holds English beside it. Every
// catalogue is complete today, which `cargo xtask i18n` holds, so the fill is what a language added
// before its catalogue is finished relies on.

import { describe, expect, it } from "vitest";

import en from "../src/i18n/en.json";
import vi from "../src/i18n/vi.json";
import { fillCatalogue } from "../scripts/filled-catalogues.mjs";
import filledVi from "virtual:catalogue/vi";

const KEY = "nav.settings";

describe("fillCatalogue", () => {
  it("keeps the catalogue's own message when it has one", () => {
    expect(fillCatalogue(en, vi)[KEY]).toBe(vi[KEY]);
  });

  it("writes in the English message for a key the catalogue lacks", () => {
    expect(fillCatalogue(en, {})[KEY]).toBe(en[KEY]);
    expect(fillCatalogue(en, { "other.key": "x" })[KEY]).toBe(en[KEY]);
  });

  it("has exactly English's keys, so a key only the language has is not shipped", () => {
    const filled = fillCatalogue(en, { ...vi, "only.here": "x" });
    expect(Object.keys(filled)).toEqual(Object.keys(en));
  });
});

describe("the built catalogue module", () => {
  it("is the language's catalogue, filled", () => {
    expect(filledVi).toEqual(fillCatalogue(en, vi));
  });
});
