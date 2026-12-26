// Every focus ring a component draws for itself is in `--focus`, not the brand accent.
//
// `app.css` draws the console's one ring in `--color-focus` (`scripts/focus-ring.mjs` checks that),
// and the shared contrast gate holds the shared `--focus` token at 3:1 and clear of danger. A component that styles its own ring
// (`focus-visible:outline-…`, `focus-visible:ring-…`) would slip past both, so this reads the class
// names: the accent is red like `danger`, and a ring in it reads as an error.

import { describe, expect, it } from "vitest";

const sources: Record<string, string> = import.meta.glob("../src/**/*.tsx", {
  query: "?raw",
  import: "default",
  eager: true,
});

const files = Object.entries(sources);

/** A focus variant that paints an outline, ring or border in some colour token. */
const FOCUS_COLOUR = /\b(?:focus|focus-visible|focus-within):(?:outline|ring|border)-([a-z-]+)/g;
/** The width and offset utilities share the prefix and carry no colour. */
const NOT_A_COLOUR = /^(?:\d|offset-|none$|hidden$)/;

describe("the console's focus ring", () => {
  it("finds rings drawn by components, so this cannot pass by looking at nothing", () => {
    const rings = files.filter(([, text]) => text.includes("focus-visible:outline-focus"));
    expect(rings.length).toBeGreaterThanOrEqual(5);
  });

  it("is drawn in --focus wherever a component colours it", () => {
    const offenders = files.flatMap(([path, text]) =>
      [...text.matchAll(FOCUS_COLOUR)]
        .map((match) => match[1] as string)
        .filter((colour) => !NOT_A_COLOUR.test(colour) && colour !== "focus")
        .map((colour) => `${path}: ${colour}`),
    );
    expect(offenders).toEqual([]);
  });
});
