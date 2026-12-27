// `lib/more-cue.ts`: a row that scrolls sideways names the edges with more past them in
// `data-more`, which `app.css` fades, and reads them again as it scrolls; and keeps its chosen item
// in view, clear of the fade.

import { createRoot } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";

import { afterPaint } from "../src/lib/after-paint";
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

/** A box from `left` to `right`, for `getBoundingClientRect`. */
function box(left: number, right: number): () => DOMRect {
  return () => ({ left, right }) as DOMRect;
}

describe("a row's chosen item", () => {
  it("is scrolled into view by the least distance once painted, and again when another is chosen", async () => {
    const element = row(400, 900);
    const track = element.firstElementChild as HTMLElement;
    const near = document.createElement("button");
    const far = document.createElement("button");
    track.append(near, far);
    near.getBoundingClientRect = box(40, 80);
    far.getBoundingClientRect = box(380, 420);
    element.getBoundingClientRect = box(0, 400);
    const scrolled = vi.fn();
    element.scrollBy = scrolled as typeof element.scrollBy;
    document.body.append(element);

    far.setAttribute("aria-selected", "true");
    cue(element);
    await afterPaint();
    await afterPaint();
    expect(scrolled).toHaveBeenLastCalledWith({ left: 20 });

    scrolled.mockClear();
    far.setAttribute("aria-selected", "false");
    near.setAttribute("aria-pressed", "true");
    await afterPaint();
    await afterPaint();
    expect(scrolled).toHaveBeenLastCalledWith({ left: 0 });
  });

  it("is left alone when the row is gone before the paint, so nothing reads a removed row's layout", async () => {
    const element = row(400, 900);
    const chosen = document.createElement("button");
    chosen.setAttribute("aria-pressed", "true");
    (element.firstElementChild as HTMLElement).append(chosen);
    const scrolled = vi.fn();
    element.scrollBy = scrolled as typeof element.scrollBy;
    const styled = vi.spyOn(window, "getComputedStyle");
    document.body.append(element);

    cue(element);
    element.remove();
    await afterPaint();
    await afterPaint();
    expect(styled).not.toHaveBeenCalled();
    expect(scrolled).not.toHaveBeenCalled();
    styled.mockRestore();
  });
});
