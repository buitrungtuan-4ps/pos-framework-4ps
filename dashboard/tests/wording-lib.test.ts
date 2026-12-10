// The wording editor's rules (ADR-0273), without a screen. Fake wording only.

import { readFileSync } from "node:fs";

import { afterEach, describe, expect, it } from "vitest";

import { applyWording, isAiDrafted, setLocale, t } from "../src/i18n";
import en from "../src/i18n/en.json";
import {
  FIXED,
  WARNED_WORDS,
  countTexts,
  isFixed,
  isWarned,
  markReviewed,
  rowsOf,
  shownText,
  showsAiLabel,
  soundTexts,
  stagedKey,
  textFault,
  withStaged,
  writtenAt,
} from "../src/lib/wording";

describe("a text HQ types", () => {
  it("keeps exactly its English message's placeholders, and is never markup", () => {
    expect(textFault("お会計 {amount}", "Total {amount}")).toBeNull();
    expect(textFault("お会計", "Total {amount}")).toBe("arguments");
    expect(textFault("{count, plural, other {# 品}}", "{count, plural, one {# item} other {# items}}")).toBeNull();
    expect(textFault("<b>x</b>", "x")).toBe("markup");
    expect(textFault("a\nb", "x")).toBe("markup");
    expect(textFault("{x", "x")).toBe("not_icu");
    expect(textFault("  ", "x")).toBe("empty");
    expect(textFault("字".repeat(301), "x")).toBe("too_long");
  });
});

describe("the staged changes", () => {
  it("add, replace and take away texts, dropping an emptied language", () => {
    const written = { ja: { "a.b": "古い", "c.d": "そのまま" } };
    const staged = new Map<string, string | null>([
      [stagedKey("ja", "a.b"), "新しい"],
      [stagedKey("ja", "c.d"), null],
      [stagedKey("vi", "e.f"), "mới"],
    ]);
    expect(withStaged(written, staged)).toEqual({ ja: { "a.b": "新しい" }, vi: { "e.f": "mới" } });
    expect(countTexts(withStaged(written, new Map([[stagedKey("ja", "a.b"), null], [stagedKey("ja", "c.d"), null]])))).toBe(0);
  });

  it("read the value written exactly at a place", () => {
    const values = [
      { setting_key: "wording.till", scope: "SETTING_SCOPE_TENANT", scope_id: "T1", value: { ja: { "a.b": "x" } } },
      { setting_key: "wording.till", scope: "SETTING_SCOPE_STORE", scope_id: "S1", value: { ja: { "a.b": "y" } } },
    ] as never;
    expect(writtenAt(values, "wording.till", { scope: "SETTING_SCOPE_STORE", scopeId: "s1" })).toEqual({ ja: { "a.b": "y" } });
  });
});

describe("the rows", () => {
  const english = { "nav.floor": "Floor", "pay.tax": "Tax", "language.ai_draft": "AI" };
  it("show where each text comes from, search by text, and leave fixed keys out", () => {
    const rows = rowsOf({
      language: "ja",
      english,
      catalogue: { "nav.floor": "フロア", "pay.tax": "税" },
      here: {},
      inherited: { ja: { "nav.floor": "客席" } },
      staged: new Map(),
      query: "",
      onlyChanged: false,
      limit: 10,
    });
    expect(rows.map((row) => row.key)).toEqual(["nav.floor", "pay.tax"]);
    expect(shownText(rows[0]!)).toBe("客席");
    const found = rowsOf({
      language: "ja",
      english,
      catalogue: { "nav.floor": "フロア", "pay.tax": "税" },
      here: {},
      inherited: {},
      staged: new Map(),
      query: "税",
      onlyChanged: false,
      limit: 10,
    });
    expect(found.map((row) => row.key)).toEqual(["pay.tax"]);
    expect(isWarned("Tax")).toBe(true);
    expect(isFixed("settings.item.shift.drawer_access.confirm")).toBe(true);
  });
});

describe("the AI label", () => {
  afterEach(() => {
    applyWording({}, []);
    setLocale("en");
  });

  it("shows for a drafted language until the chain marks it reviewed", () => {
    expect(showsAiLabel("ja", ["ja"], [])).toBe(true);
    expect(showsAiLabel("ja", ["ja"], markReviewed([], "ja"))).toBe(false);
    expect(isAiDrafted("ja")).toBe(true);
    applyWording({}, ["ja"]);
    expect(isAiDrafted("ja")).toBe(false);
  });

  it("gives way to the chain's correction in the console", () => {
    applyWording(soundTexts({ en: { "nav.wording": "Words", "nav.floor": "<i>x</i>" } }, en), []);
    expect(t("nav.wording")).toBe("Words");
    expect(t("nav.floor")).toBe(en["nav.floor"]);
  });
});

describe("the shared rules", () => {
  it("are the ones the cloud checks", () => {
    const rules = JSON.parse(
      readFileSync(new URL("../../packages/shared/i18n/wording-rules.json", import.meta.url), "utf8"),
    ) as { fixed: string[]; warned_words: string[] };
    expect([...FIXED]).toEqual(rules.fixed);
    expect([...WARNED_WORDS]).toEqual(rules.warned_words);
  });
});
