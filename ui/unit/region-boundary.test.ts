// The order screen's regions, each inside its own error boundary (`src/kit/Region.tsx`,
// `src/package/bounded-regions.tsx`, ADR-0320 decision 1, migration plan step 2.8): drawn through the
// default package's order screen, a region that throws shows its own error state with Try again,
// while the regions beside it stay on screen and keep updating; Try again draws it afresh.

import { afterEach, describe, expect, it, vi } from "vitest";
import { createSignal } from "solid-js";
import { render } from "solid-js/web";

import { PackageTree } from "../../packages/package-renderer/src/render";
import { RegionsContext, type Regions } from "../../packages/package-renderer/src/regions";
import { bounded } from "../src/package/bounded-regions";
import { IMPLEMENTATIONS } from "../src/package/registry";
import { defaultScreen, NO_ACTS } from "../src/package/screen";
import { TILL_WORDS } from "../src/package/words";

// What the boundary counted, in place of the request a minute (`unit/region-errors.test.ts`).
const counted = vi.hoisted((): string[] => []);
vi.mock("../src/lib/region-errors", () => ({ countRegionError: (id: string) => void counted.push(id) }));

let dispose: (() => void) | undefined;

afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.body.replaceChildren();
});

function marked(name: string, text: () => string): HTMLElement {
  const element = document.createElement("p");
  element.dataset["drawn"] = name;
  element.textContent = text();
  return element;
}

function draw(regions: Regions): HTMLElement {
  const screen = defaultScreen("order");
  if (screen === undefined) {
    throw new Error("the default package has no order screen");
  }
  const target = document.createElement("div");
  document.body.append(target);
  dispose = render(
    () =>
      RegionsContext.Provider({
        value: bounded(regions),
        get children() {
          return PackageTree({ root: screen.root, host: NO_ACTS, implementations: IMPLEMENTATIONS, words: TILL_WORDS, fallback: "own screen" });
        },
      }),
    target,
  );
  return target;
}

describe("a region's error boundary on the order screen", () => {
  it("shows a throwing region's error state while the others keep working, and draws it again on Try again", () => {
    const [broken, setBroken] = createSignal(true);
    const target = draw({
      order_header: () => marked("order_header", () => "Table 4"),
      order_bill: () => marked("order_bill", () => "2 dishes"),
      menu_buttons: () => {
        if (broken()) {
          throw new Error("the menu could not be drawn");
        }
        return marked("menu_buttons", () => "Margherita");
      },
    });

    const failed = target.querySelector<HTMLElement>('[data-region-error="menu_buttons"]');
    expect(failed?.getAttribute("role")).toBe("alert");
    expect(failed?.textContent).toContain("This part of the screen could not be shown.");
    expect(target.querySelector('[data-drawn="menu_buttons"]')).toBeNull();
    // The rest of the screen is still drawn, and only the menu says it failed.
    expect(target.querySelector('[data-drawn="order_header"]')?.textContent).toBe("Table 4");
    expect(target.querySelector('[data-drawn="order_bill"]')?.textContent).toBe("2 dishes");
    expect(target.querySelectorAll("[data-region-error]")).toHaveLength(1);

    // Try again, once the fault has passed, draws the menu in its place.
    setBroken(false);
    target.querySelector<HTMLButtonElement>('[data-outcome="region-retry"]')?.click();
    expect(target.querySelector('[data-drawn="menu_buttons"]')?.textContent).toBe("Margherita");
    expect(target.querySelector("[data-region-error]")).toBeNull();
  });

  it("keeps a working region updating after another has failed", () => {
    const [total, setTotal] = createSignal("2 dishes");
    const bill = document.createElement("p");
    bill.dataset["drawn"] = "order_bill";
    const target = draw({
      order_bill: () => {
        bill.textContent = total();
        return bill;
      },
      menu_buttons: () => {
        throw new Error("the menu could not be drawn");
      },
    });
    expect(target.querySelector('[data-region-error="menu_buttons"]')).not.toBeNull();
    setTotal("3 dishes");
    expect(target.querySelector('[data-drawn="order_bill"]')?.textContent).toBe("3 dishes");
  });
});

describe("a region's error state, counted", () => {
  it("counts each showing of the error state under the region's component id (ADR-0335)", () => {
    counted.length = 0;
    draw({
      order_bill: () => marked("order_bill", () => "2 dishes"),
      menu_buttons: () => {
        throw new Error("the menu could not be drawn");
      },
    });
    expect(counted).toEqual(["menu_buttons"]);
  });
});
