// The till's frame follows the soft keyboard where the WebView ignores `resizes-content`
// (ADR-0321 decision 10): `--frame-block` is the visual viewport's height only while the keyboard
// covers the layout viewport, and is gone again once the two agree.

import { describe, expect, it } from "vitest";

import { followFrameBlock, frameBlock, type FrameHost } from "../src/lib/frame-block";

/** A visual viewport whose size a test sets, as a keyboard opening and closing would. */
class FakeVisualViewport extends EventTarget {
  height = 844;
  scale = 1;

  resize(height: number, scale = 1): void {
    this.height = height;
    this.scale = scale;
    this.dispatchEvent(new Event("resize"));
  }
}

function host(visual: FakeVisualViewport | null, innerHeight = 844): FrameHost & { block: () => string } {
  const root = document.createElement("div");
  return {
    visualViewport: visual,
    innerHeight,
    root,
    block: () => root.style.getPropertyValue("--frame-block"),
  };
}

describe("frameBlock", () => {
  it("is the visual viewport's height only while it is shorter than the layout viewport at scale 1", () => {
    expect(frameBlock({ height: 844, scale: 1 }, 844)).toBeNull();
    expect(frameBlock({ height: 843.5, scale: 1 }, 844)).toBeNull();
    expect(frameBlock({ height: 507.6, scale: 1 }, 844)).toBe(508);
    expect(frameBlock({ height: 400, scale: 2 }, 844)).toBeNull();
    expect(frameBlock(null, 844)).toBeNull();
  });
});

describe("followFrameBlock", () => {
  it("sets the property while the keyboard covers the page and removes it when it closes", () => {
    const visual = new FakeVisualViewport();
    const page = host(visual);
    const stop = followFrameBlock(page);
    expect(page.block()).toBe("");
    visual.resize(508);
    expect(page.block()).toBe("508px");
    visual.resize(844);
    expect(page.block()).toBe("");
    stop();
    visual.resize(508);
    expect(page.block()).toBe("");
  });

  it("leaves a browser that honours resizes-content alone: both viewports shrink together", () => {
    const visual = new FakeVisualViewport();
    let innerHeight = 844;
    const root = document.createElement("div");
    followFrameBlock({
      visualViewport: visual,
      get innerHeight() {
        return innerHeight;
      },
      root,
    });
    innerHeight = 508;
    visual.resize(508);
    expect(root.style.getPropertyValue("--frame-block")).toBe("");
  });

  it("keeps the frame under pinch zoom, and does nothing where there is no visual viewport", () => {
    const visual = new FakeVisualViewport();
    const zoomed = host(visual);
    followFrameBlock(zoomed);
    visual.resize(422, 2);
    expect(zoomed.block()).toBe("");
    const none = host(null);
    expect(() => followFrameBlock(none)()).not.toThrow();
    expect(none.block()).toBe("");
  });
});
