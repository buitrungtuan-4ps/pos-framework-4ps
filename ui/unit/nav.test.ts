// The kit's nav draws only the destinations whose predicate holds (step 3.5). The predicates are the
// caller's, over the existing permission checks (`unit/status-bar-nav.test.ts` holds those); this
// holds the filter itself: order kept, an unconditional destination always offered. It also holds the
// mark on the screen shown, which a screen's own query does not take away.

import { createMemoryHistory, MemoryRouter, Route } from "@solidjs/router";
import { createComponent } from "solid-js";
import { render } from "solid-js/web";
import { describe, expect, it } from "vitest";

import { allowedDestinations, Nav } from "../src/kit/Nav";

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

describe("the screen shown", () => {
  it("is the one link marked, on a board opened for one station too", () => {
    const history = createMemoryHistory();
    history.set({ value: "/kds?station=grill" });
    const items = [
      { href: "/", label: "Floor" },
      { href: "/kds", label: "Kitchen" },
    ];
    const target = document.createElement("div");
    const component = () => createComponent(Nav, { label: "Screens", items });
    const dispose = render(
      () =>
        createComponent(MemoryRouter, {
          history,
          get children() {
            return createComponent(Route, { path: "*", component });
          },
        }),
      target,
    );
    const marked = [...target.querySelectorAll('a[aria-current="page"]')].map((link) => link.textContent);
    dispose();
    expect(marked).toEqual(["Kitchen"]);
  });
});
