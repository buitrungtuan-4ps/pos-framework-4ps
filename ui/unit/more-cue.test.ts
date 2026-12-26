// `lib/more-cue.ts`: a row that scrolls sideways names the edges with more past them in
// `data-more`, which `app.css` fades, and reads them again as it scrolls.

import { createRoot } from "solid-js";
import { afterEach, describe, expect, it } from "vitest";

import { moreCue } from "../src/lib/more-cue";

afterEach(() => {
  document.body.replaceChildren();
});

/** A row `shown` wide holding a track `track` wide, scrolled to `at` (negative right to left). */
function row(shown: number, track: number, at = 0): HTMLElement {
  const element = document.createElement("div");
  element.append(document.createElement("div"));
  Object.defineProperty(element, "clientWidth", { value: shown });
  Object.defineProperty(element, "scrollWidth", { value: track });
  Object.defineProperty(element, "scrollLeft", { value: at, writable: true });
  return element;
}

function cue(element: HTMLElement): string | undefined {
  createRoot(() => moreCue(element));
  return element.dataset.more;
}

describe("a row that scrolls sideways", () => {
  it("names no edge when all of it is shown", () => {
    expect(cue(row(400, 400))).toBe("");
  });

  it("names its end while more is past the end", () => {
    expect(cue(row(400, 900))).toBe("end");
  });

  it("names both edges in the middle, and the start alone at the end", () => {
    const element = row(400, 900, 200);
    expect(cue(element)).toBe("start end");
    element.scrollLeft = 500;
    element.dispatchEvent(new Event("scroll"));
    expect(element.dataset.more).toBe("start");
  });

  it("reads a right-to-left row's negative scroll the same way", () => {
    expect(cue(row(400, 900, -200))).toBe("start end");
  });
});
