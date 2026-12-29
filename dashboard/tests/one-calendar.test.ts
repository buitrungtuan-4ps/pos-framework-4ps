// Every date the console writes is in the Gregorian calendar (ADR-0370 decision 4), whatever calendar the
// reader's language uses in a browser: in Thai, one left to choose writes 2569 for 2026.

import { describe, expect, it, vi } from "vitest";

import { formatInstant, formatInstantIn } from "../src/lib/format";

vi.mock("../src/i18n", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../src/i18n")>()),
  locale: () => "th",
}));

const AT = Date.UTC(2026, 11, 28, 12, 5);

describe("a date for a Thai reader", () => {
  it("carries the year the fields beside it take", () => {
    for (const drawn of [formatInstant(AT), formatInstantIn(AT, "Asia/Bangkok")]) {
      expect(drawn).toContain("2026");
      expect(drawn).not.toContain("2569");
    }
  });
});
