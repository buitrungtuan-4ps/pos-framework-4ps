// A button is the kit's `Button` (ADR-0320 decision 5, `packages/ui-kit/src/Button.tsx`), so its size,
// colour, pressed paint and focus ring are written once.
//
// This counts the raw `<button>` elements left in the till's screens, the kit's own parts left out,
// and holds the count: a new one fails, and a change that takes some away lowers the number with it.
// What is left waits for a kind the kit does not have yet (`docs/ui-ux.md` §2 names them).

import { expect, it } from "vitest";

/** The raw buttons still in the till's source, today. Lower it; never raise it. */
const RAW_NOW = 108;

const SOURCES: Readonly<Record<string, string>> = import.meta.glob(["../src/**/*.tsx", "!../src/kit/**"], {
  query: "?raw",
  import: "default",
  eager: true,
});

it("the till adds no raw button where the kit has one", () => {
  const found = Object.values(SOURCES).reduce((total, text) => total + (text.match(/<button\s/g) ?? []).length, 0);
  expect(found, "use the kit's Button, or lower RAW_NOW if this change took some away").toBe(RAW_NOW);
});
