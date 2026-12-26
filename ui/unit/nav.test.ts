// The kit's nav draws only the destinations whose predicate holds (step 3.5). The predicates are the
// caller's, over the existing permission checks (`unit/status-bar-nav.test.ts` holds those); this
// holds the filter itself: order kept, an unconditional destination always offered.

import { describe, expect, it } from "vitest";

import { allowedDestinations } from "../src/kit/Nav";

describe("the nav's destinations", () => {
  it("keep the offered ones in their order and drop the others", () => {
    const items = [
      { href: "/", allowed: () => true },
      { href: "/kds", allowed: () => false },
      { href: "/today" },
      { href: "/devices", allowed: () => false },
      { href: "/shift", allowed: () => true },
    ];
    expect(allowedDestinations(items).map((item) => item.href)).toEqual(["/", "/today", "/shift"]);
  });

  it("offer nothing when no predicate holds", () => {
    expect(allowedDestinations([{ href: "/kds", allowed: () => false }])).toEqual([]);
  });
});
