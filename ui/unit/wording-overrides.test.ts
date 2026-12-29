// HQ's corrections to the till's words (ADR-0273): a sound text replaces the catalogue's message
// in its language, and anything else is dropped so the catalogue shows. Fake wording only.

import { afterEach, describe, expect, it } from "vitest";

import { IntlMessageFormat } from "intl-messageformat";

import { argumentsOf, textFault } from "../../packages/shared/i18n/wording";
import rules from "../../packages/shared/i18n/wording-rules.json";
import { applyWording, isReviewed, setLocale, t } from "../src/i18n";
import en from "../src/i18n/en.json";
import { FIXED, soundTexts } from "../src/i18n/overrides";

const parse = (message: string) => new IntlMessageFormat(message, "en").getAst();

describe("HQ's wording", () => {
  afterEach(() => {
    applyWording({});
    setLocale("en");
  });

  it("replaces the catalogue's message in its language, and its arguments still format", async () => {
    applyWording({ till: { en: { "nav.floor": "Dining room", "common.table": "Tbl {label}" } } });
    expect(t("nav.floor")).toBe("Dining room");
    expect(t("common.table", { label: "T4" })).toBe("Tbl T4");
    await setLocale("vi");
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

  it("drops a text of spaces, as the console refuses to save one", () => {
    expect(soundTexts({ en: { "nav.floor": "   " } }, en)).toEqual({});
  });

  it("names what is wrong with a text", () => {
    const fault = (text: string) => textFault(text, "Table {label}", parse);
    expect(fault("Tbl {label}")).toBeNull();
    expect(fault(" ")).toBe("empty");
    expect(fault(`{label}${"x".repeat(300)}`)).toBe("too_long");
    expect(fault("<b>{label}</b>")).toBe("markup");
    expect(fault("{label")).toBe("not_icu");
    expect(fault("Table")).toBe("arguments");
  });

  it("reads arguments inside plural branches", () => {
    expect(argumentsOf("{count, plural, one {# item} other {# items on {table}}}", parse)).toEqual(["count", "table"]);
    expect(argumentsOf("{", parse)).toBeNull();
  });

  it("knows the languages HQ marked reviewed", () => {
    applyWording({ till: {}, reviewed_languages: ["ja"] });
    expect(isReviewed("ja")).toBe(true);
    expect(isReviewed("vi")).toBe(false);
  });

  it("holds the fixed keys to the shared rules file", () => {
    expect(rules.fixed.filter((pattern) => !pattern.startsWith("settings."))).toEqual([...FIXED]);
  });
});
