// One word for publishing (UX Phase 1, owner decision): the till's Vietnamese says "Áp dụng"
// wherever its English says "publish", as the console's does (dashboard/tests/publish-verb.test.ts,
// docs/languages.md). A scheduled bundle ("đợt phát hành") and a software build ("bản phát hành")
// keep their own words.

import { describe, expect, it } from "vitest";

import en from "../src/i18n/en.json";
import vi from "../src/i18n/vi.json";

const OTHER_VERB = /(?<!đợt |Đợt |bản |Bản )(phát hành|xuất bản|công bố)|(?<![`.\w])publish(?![\w`]|\.\w)/i;

describe("the publish verb", () => {
  it("is Áp dụng everywhere the till's English says publish", () => {
    const vietnamese: Record<string, string> = vi;
    const offenders = Object.entries(en as Record<string, string>)
      .filter(([, text]) => /publish/i.test(text))
      .filter(([key]) => OTHER_VERB.test(vietnamese[key] ?? ""))
      .map(([key]) => `${key}: ${vietnamese[key]}`);
    expect(offenders).toEqual([]);
  });
});

// The other words docs/languages.md fixes (UX Phase 1): one word for take-away, one spelling of
// "Hủy", and the till X's base-kind section in everyday words.
describe("the till's other fixed words", () => {
  const values = Object.entries(vi as Record<string, string>);

  it("says Mang về and spells Hủy", () => {
    expect(values.filter(([, text]) => /Huỷ|huỷ|mang đi/i.test(text)).map(([key]) => key)).toEqual([]);
  });

  it("names the base-kind section in everyday words", () => {
    expect(vi["x.by_base_kind"]).toBe("Tổng theo Ăn tại chỗ / Mang về / Giao hàng");
    expect((en as Record<string, string>)["x.by_base_kind"]).toBe("Totals by dine-in / take-away / delivery");
  });
});
