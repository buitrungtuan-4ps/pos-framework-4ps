// The kit's two panes (`src/kit/SplitPane.tsx`, migration plan step 3.2): two columns from a
// terminal's width, and below it no boxes of their own, so the blocks join one column in the order
// their `order-*` numbers give.

import { afterEach, describe, expect, it } from "vitest";
import { render } from "solid-js/web";

import { SplitPane } from "../src/kit/SplitPane";

let dispose: (() => void) | undefined;

afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.body.replaceChildren();
});

function block(text: string): HTMLElement {
  const element = document.createElement("p");
  element.textContent = text;
  return element;
}

describe("the split pane", () => {
  it("is two columns on a terminal and one column of the panes' blocks below it", () => {
    const target = document.createElement("div");
    document.body.append(target);
    dispose = render(() => SplitPane({ start: block("figure"), end: block("tenders") }) as Node, target);
    const split = target.querySelector<HTMLElement>("[data-split-pane]");
    expect(split?.className).toContain("flex-col");
    expect(split?.className).toContain("terminal:grid-cols-2");
    const panes = [...(split?.children ?? [])] as HTMLElement[];
    expect(panes.map((pane) => pane.dataset["pane"])).toEqual(["start", "end"]);
    expect(panes.map((pane) => pane.textContent)).toEqual(["figure", "tenders"]);
    for (const pane of panes) {
      // Below a terminal a pane is not a box, so its blocks are the column's own items.
      expect(pane.className.split(" ")).toContain("contents");
      expect(pane.className).toContain("terminal:flex-col");
    }
  });
});
