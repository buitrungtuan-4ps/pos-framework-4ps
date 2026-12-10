// HQ's corrections to the till's words (ADR-0273): a sound text replaces the catalogue's message
// in its language, and anything else is dropped so the catalogue shows. Fake wording only.

import { readFileSync } from "node:fs";

import { afterEach, describe, expect, it } from "vitest";

import { applyWording, isReviewed, setLocale, t } from "../src/i18n";
import en from "../src/i18n/en.json";
import { FIXED, argumentsOf, soundTexts } from "../src/i18n/overrides";

describe("HQ's wording", () => {
  afterEach(() => {
    applyWording({});
    setLocale("en");
  });

  it("replaces the catalogue's message in its language, and its arguments still format", () => {
    applyWording({ till: { en: { "nav.floor": "Dining room", "common.table": "Tbl {label}" } } });
    expect(t("nav.floor")).toBe("Dining room");
    expect(t("common.table", { label: "T4" })).toBe("Tbl T4");
    setLocale("vi");
    expect(t("nav.floor")).not.toBe("Dining room");
  });

  it("restores the catalogue when the text is taken away", () => {
    applyWording({ till: { en: { "nav.floor": "Dining room" } } });
    applyWording({ till: {} });
    expect(t("nav.floor")).toBe(en["nav.floor"]);
  });

  it("drops a text for an unknown or fixed key, with other arguments, markup or no sound ICU", () => {
    const kept = soundTexts(
      {
        en: {
          "nav.floor": "Dining room",
          "no.such.key": "x",
          "common.table": "Table",
          "nav.shift": "<b>Shift</b>",
          "nav.today": "{broken",
          "language.ai_draft": "Translated",
        },
        "EN-us": { "nav.floor": "x" },
      },
      { ...en, "language.ai_draft": "AI translation — correctable in the console" },
    );
    expect(kept).toEqual({ en: { "nav.floor": "Dining room" } });
  });

  it("reads arguments inside plural branches", () => {
    expect(argumentsOf("{count, plural, one {# item} other {# items on {table}}}")).toBe("count,table");
    expect(argumentsOf("{")).toBeNull();
  });

  it("knows the languages HQ marked reviewed", () => {
    applyWording({ till: {}, reviewed_languages: ["ja"] });
    expect(isReviewed("ja")).toBe(true);
    expect(isReviewed("vi")).toBe(false);
  });

  it("holds the fixed keys to the shared rules file", () => {
    const rules = JSON.parse(readFileSync(new URL("../../packages/shared/i18n/wording-rules.json", import.meta.url), "utf8")) as {
      fixed: string[];
    };
    expect(rules.fixed.filter((pattern) => !pattern.startsWith("settings."))).toEqual([...FIXED]);
  });
});
