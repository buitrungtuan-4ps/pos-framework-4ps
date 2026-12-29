// The page is laid out in logical terms, so a right-to-left language mirrors it (ADR-0271).
//
// Each front end sets `<html dir>` from its locale, and new layout uses Tailwind's logical utilities
// (`ms-`, `pe-`, `start-`, `text-end`, `border-s`): identical to the physical ones on a
// left-to-right page. No class in `src/` names left or right, and this fails on the first that does.

import { describe, expect, it } from "vitest";

import { directionOf } from "../src/i18n";

/** `ml-2`, `right-0`, `text-left`, `border-l`, `rounded-tr`, `float-left` and their kin. */
const PHYSICAL =
  /(?<![\w-])(-?(?:ml|mr|pl|pr)-(?:\d|px|auto|\[)|-?(?:left|right)-(?:\d|px|auto|full|\[)|text-(?:left|right)(?![\w-])|border-[lr](?![\w])|border-[lr]-|rounded-[lr](?![\w])|rounded-[lr]-|rounded-[tb][lr](?![\w])|rounded-[tb][lr]-|float-(?:left|right))/g;

// The source as text, the generated API types left out.
const SOURCES: Readonly<Record<string, string>> = import.meta.glob(
  ["../src/**/*.{ts,tsx,css}", "!../src/api/generated/**"],
  { query: "?raw", import: "default", eager: true },
);

describe("logical direction", () => {
  it("has no physical-direction class", () => {
    const found = Object.entries(SOURCES).flatMap(([file, text]) => (text.match(PHYSICAL) ?? []).map((name) => `${file}: ${name}`));
    expect(found, "use ms-/me-/ps-/pe-/start-/end-/text-start/text-end/border-s/border-e").toEqual([]);
  });

  it("writes Arabic right to left and every shipped language left to right", () => {
    expect(directionOf("ar")).toBe("rtl");
    expect(directionOf("he-IL")).toBe("rtl");
    expect(directionOf("vi")).toBe("ltr");
    expect(directionOf("en")).toBe("ltr");
    expect(directionOf("ja")).toBe("ltr");
  });
});
