// The wording editor's rules (ADR-0273), without a screen. Fake wording only.

import { afterEach, describe, expect, it } from "vitest";

import { applyWording, isAiDrafted, setLocale, t } from "../src/i18n";
import rules from "../../packages/shared/i18n/wording-rules.json";
import en from "../src/i18n/en.json";
import { faultText } from "../src/screens/wording/WordingRows";
import {
  FIXED,
  WARNED_WORDS,
  countTexts,
  inheritedFrom,
  isFixed,
  isWarned,
  markReviewed,
  rowsOf,
  sharedEnglish,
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
      inherited: { ja: { "nav.floor": { text: "客席", from: "SETTING_SCOPE_TENANT:T1" } } },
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

describe("a store's inherited texts", () => {
  const at = (scope: string, scope_id: string, update_time: string, value: unknown) => ({
    setting_key: "wording.till",
    scope,
    scope_id,
    update_time,
    value,
  });
  it("merge the chain, the brand and the store groups per key, naming the place each text comes from", () => {
    const values = [
      at("SETTING_SCOPE_TENANT", "T1", "2026-12-01T00:00:00Z", { ja: { "a.b": "全店", "c.d": "全店", "e.f": "全店" } }),
      at("SETTING_SCOPE_BRAND", "B1", "2026-12-02T00:00:00Z", { ja: { "a.b": "ブランド", "c.d": "ブランド" } }),
      at("SETTING_SCOPE_STORE_GROUP", "G2", "2026-12-04T00:00:00Z", { ja: { "a.b": "後のグループ" } }),
      at("SETTING_SCOPE_STORE_GROUP", "G1", "2026-12-03T00:00:00Z", { ja: { "a.b": "先のグループ" } }),
      at("SETTING_SCOPE_BRAND", "B2", "2026-12-05T00:00:00Z", { ja: { "e.f": "他のブランド" } }),
      at("SETTING_SCOPE_STORE", "S1", "2026-12-06T00:00:00Z", { ja: { "e.f": "店舗" } }),
    ] as never;
    const merged = inheritedFrom(values, "wording.till", { tenantId: "T1", brandId: "B1", groupIds: ["G1", "G2"] });
    expect(merged.ja).toEqual({
      "a.b": { text: "後のグループ", from: "SETTING_SCOPE_STORE_GROUP:G2" },
      "c.d": { text: "ブランド", from: "SETTING_SCOPE_BRAND:B1" },
      "e.f": { text: "全店", from: "SETTING_SCOPE_TENANT:T1" },
    });
    expect(inheritedFrom(values, "wording.till", { tenantId: "T1" }).ja?.["a.b"]?.from).toBe("SETTING_SCOPE_TENANT:T1");
  });
  it("put the store's country above its brand and below its store groups (ADR-0318)", () => {
    const values = [
      at("SETTING_SCOPE_BRAND", "B1", "2026-12-02T00:00:00Z", { ja: { "a.b": "ブランド", "c.d": "ブランド" } }),
      at("SETTING_SCOPE_COUNTRY", "VN", "2026-12-01T00:00:00Z", { ja: { "a.b": "国", "c.d": "国" } }),
      at("SETTING_SCOPE_COUNTRY", "JP", "2026-12-03T00:00:00Z", { ja: { "a.b": "他の国" } }),
      at("SETTING_SCOPE_STORE_GROUP", "G1", "2026-12-01T00:00:00Z", { ja: { "c.d": "グループ" } }),
    ] as never;
    const merged = inheritedFrom(values, "wording.till", { tenantId: "T1", brandId: "B1", groupIds: ["G1"], countryCode: "vn" });
    expect(merged.ja).toEqual({
      "a.b": { text: "国", from: "SETTING_SCOPE_COUNTRY:VN" },
      "c.d": { text: "グループ", from: "SETTING_SCOPE_STORE_GROUP:G1" },
    });
  });
});

describe("keys sharing an English text", () => {
  it("name each other, and a fixed key is never among them", () => {
    const shared = sharedEnglish({ "nav.floor": "Floor", "floor.title": "Floor", "pay.tax": "Tax", "language.ai_draft": "Floor" });
    expect(shared.get("nav.floor")).toEqual(["floor.title"]);
    expect(shared.get("floor.title")).toEqual(["nav.floor"]);
    expect(shared.has("pay.tax")).toBe(false);
    const rows = rowsOf({
      language: "ja",
      english: { "nav.floor": "Floor", "floor.title": "Floor" },
      catalogue: {},
      here: {},
      inherited: {},
      shared,
      staged: new Map(),
      query: "",
      onlyChanged: false,
      limit: 10,
    });
    expect(rows[0]?.sameText).toEqual(["floor.title"]);
  });
});

describe("the refusal under a row", () => {
  it("says a text takes no placeholders when its English message has none", () => {
    expect(faultText("arguments", "Floor")).toBe(t("wording.fault.noArguments"));
    expect(faultText("arguments", "Total {amount}")).toBe(t("wording.fault.arguments", { list: "{amount}" }));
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
    expect([...FIXED]).toEqual(rules.fixed);
    expect([...WARNED_WORDS]).toEqual(rules.warned_words);
  });
});
