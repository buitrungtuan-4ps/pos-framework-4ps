// One word for publishing (UX Phase 1, owner decision): the Vietnamese console and till say
// "Áp dụng" wherever the English says "publish". The console had four words for the same act —
// "Phát hành", "Xuất bản", "Công bố" and the raw "Publish" — and a reviewer counted six publish
// buttons with different verbs on one screen. Nouns that name something else stay: a scheduled
// bundle is an "đợt phát hành" (a release), a build of the software a "bản phát hành", an
// e-invoice is still issued ("phát hành hóa đơn"), because their English is not "publish" either.
// docs/languages.md lists the words. The till's catalogue is held the same way by
// ui/unit/publish-verb.test.ts, because each front end typechecks its own tree.

import { describe, expect, it } from "vitest";

import en from "../src/i18n/en.json";
import vi from "../src/i18n/vi.json";

/** A Vietnamese verb for publish that is not the chosen one, outside the nouns named above. */
const OTHER_VERB = /(?<!đợt |Đợt |bản |Bản )(phát hành|xuất bản|công bố)|(?<![`.\w])publish(?![\w`]|\.\w)/i;

/**
 * Strings whose English "publish" is another act: a shift close publishing its chain head, a
 * store's events reaching the cloud, a software release publishing its binaries.
 */
const OTHER_SENSE = new Set([
  "chain.description",
  "handoff.factLogAction",
  "ota.confirmFetchBody",
  "ota.fetchHint",
]);

function offenders(english: Record<string, string>, vietnamese: Record<string, string>): string[] {
  return Object.entries(english)
    .filter(([key, text]) => /publish/i.test(text) && !OTHER_SENSE.has(key))
    .filter(([key]) => OTHER_VERB.test(vietnamese[key] ?? ""))
    .map(([key]) => `${key}: ${vietnamese[key]}`);
}

describe("the publish verb", () => {
  it("is Áp dụng everywhere the console's English says publish", () => {
    expect(offenders(en, vi)).toEqual([]);
  });

  it("is the console's publish button in both languages", () => {
    expect(vi["action.publish"]).toBe("Áp dụng");
    expect(en["action.publish"]).toBe("Publish");
  });
});

// The other words docs/languages.md fixes (UX Phase 1): one word for take-away, one spelling of
// "Hủy", and the base-kind section in everyday words. "mang đi" stays once, where a device is
// carried away rather than an order taken away.
describe("the console's other fixed words", () => {
  const values = Object.entries(vi as Record<string, string>);

  it("says Mang về and spells Hủy", () => {
    expect(values.filter(([, text]) => /Huỷ|huỷ/.test(text)).map(([key]) => key)).toEqual([]);
    expect(
      values
        .filter(([key, text]) => /mang đi/i.test(text) && key !== "settings.item.session.sign_in_idle_timeout_minutes.help")
        .map(([key]) => key),
    ).toEqual([]);
  });

  it("names the base-kind section in everyday words", () => {
    expect(vi["reports.byBaseKind"]).toBe("Tổng theo Ăn tại chỗ / Mang về / Giao hàng");
    expect(en["reports.byBaseKind"]).toBe("Totals by dine-in / take-away / delivery");
    expect(vi["reports.baseKindAll"]).toBe("{name}");
  });
});
