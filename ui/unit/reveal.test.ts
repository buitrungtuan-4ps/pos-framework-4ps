// `lib/reveal.ts` (ADR-0304 decision 3): a panel a tap opens is scrolled on screen in its first frame,
// by the least distance, and only once it is in the document.

import { afterEach, describe, expect, it, vi } from "vitest";

import { reveal } from "../src/lib/reveal";

afterEach(() => {
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

/** Holds the frame callback, so the test says when the frame comes. */
function holdFrame(): { run: () => void } {
  let frame: FrameRequestCallback | undefined;
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
    frame = callback;
    return 1;
  });
  return { run: () => frame?.(0) };
}

describe("a panel a tap opens", () => {
  it("is scrolled into view by the least distance, in the next frame", () => {
    const frame = holdFrame();
    const panel = document.createElement("div");
    const scrolled = vi.fn();
    panel.scrollIntoView = scrolled;
    reveal(panel);
    document.body.append(panel);
    expect(scrolled).not.toHaveBeenCalled();
    frame.run();
    expect(scrolled).toHaveBeenCalledOnce();
    expect(scrolled).toHaveBeenCalledWith({ block: "nearest", inline: "nearest" });
  });

  it("is left alone when it was closed again before the frame", () => {
    const frame = holdFrame();
    const panel = document.createElement("div");
    const scrolled = vi.fn();
    panel.scrollIntoView = scrolled;
    reveal(panel);
    frame.run();
    expect(scrolled).not.toHaveBeenCalled();
  });

  it("does nothing where there are no frames to wait for", () => {
    vi.stubGlobal("requestAnimationFrame", undefined);
    const panel = document.createElement("div");
    const scrolled = vi.fn();
    panel.scrollIntoView = scrolled;
    document.body.append(panel);
    expect(() => reveal(panel)).not.toThrow();
    expect(scrolled).not.toHaveBeenCalled();
  });
});
