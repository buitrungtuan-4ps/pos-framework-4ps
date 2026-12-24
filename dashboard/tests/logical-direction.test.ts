// The page is laid out in logical terms, so a right-to-left language mirrors it (ADR-0271).
//
// Each front end sets `<html dir>` from its locale, and new layout uses Tailwind's logical utilities
// (`ms-`, `pe-`, `start-`, `text-end`, `border-s`): identical to the physical ones on a
// left-to-right page. This counts the physical-direction classes left in `src/` and fails when the
// count rises, so it only goes down. A change that must place something by left or right lowers
// another, or uses the logical class.

import { describe, expect, it } from "vitest";

import { directionOf } from "../src/i18n";

/** The physical-direction classes still in the console's source, today. Lower it; never raise it. */
const PHYSICAL_NOW = 103;

/** `ml-2`, `right-0`, `text-left`, `border-l`, `rounded-tr`, `float-left` and their kin. */
const PHYSICAL =
  /(?<![\w-])(-?(?:ml|mr|pl|pr)-(?:\d|px|auto|\[)|-?(?:left|right)-(?:\d|px|auto|full|\[)|text-(?:left|right)(?![\w-])|border-[lr](?![\w])|border-[lr]-|rounded-[lr](?![\w])|rounded-[lr]-|rounded-[tb][lr](?![\w])|rounded-[tb][lr]-|float-(?:left|right))/g;

// The source as text, the generated API types left out.
const SOURCES: Readonly<Record<string, string>> = import.meta.glob(
  ["../src/**/*.{ts,tsx,css}", "!../src/api/generated/**"],
  { query: "?raw", import: "default", eager: true },
);

describe("logical direction", () => {
  it("does not add a physical-direction class", () => {
    const found = Object.values(SOURCES).reduce(
      (total, text) => total + (text.match(PHYSICAL) ?? []).length,
      0,
    );
    expect(found, "use ms-/me-/ps-/pe-/start-/end-/text-start/text-end/border-s/border-e").toBeLessThanOrEqual(
      PHYSICAL_NOW,
    );
  });

  it("writes Arabic right to left and every shipped language left to right", () => {
    expect(directionOf("ar")).toBe("rtl");
    expect(directionOf("he-IL")).toBe("rtl");
    expect(directionOf("vi")).toBe("ltr");
    expect(directionOf("en")).toBe("ltr");
    expect(directionOf("ja")).toBe("ltr");
  });
});
