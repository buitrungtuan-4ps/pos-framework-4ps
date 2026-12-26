// The till's frame follows the soft keyboard (ADR-0321 decision 10, DS-16).
//
// `index.html` asks for `interactive-widget=resizes-content`: when the soft keyboard opens, a
// browser that honours it shrinks the layout viewport, so `#root`, which is the viewport's height,
// shrinks with it and a footer pinned to the frame sits above the keys. A WebView that ignores it
// leaves the layout viewport whole and lets the keyboard cover its bottom: only the *visual*
// viewport shrinks. There, and only there, this writes the visual viewport's height into
// `--frame-block` on the root, which `app.css` gives `#root` in place of `100%`.
//
// "Only there" is read from the two viewports themselves rather than from a user agent: the visual
// viewport is shorter than the layout viewport at a scale of 1. Pinch zoom also shrinks the visual
// viewport, but at a scale above 1, so a zoomed page keeps its frame. Whenever the two agree again
// (the keyboard closed, or the browser resized the layout itself) the property is removed, so a
// browser that honours the meta never sees it set.

/** The visual viewport, as much of it as is read here. */
export interface VisualViewportLike extends EventTarget {
  readonly height: number;
  readonly scale: number;
}

/** What `frameBlock` reads from the page: the two viewports' heights and the root to write on. */
export interface FrameHost {
  readonly visualViewport: VisualViewportLike | null;
  readonly innerHeight: number;
  readonly root: { style: Pick<CSSStyleDeclaration, "setProperty" | "removeProperty"> };
}

/** How much shorter the visual viewport must be before it is a keyboard and not rounding, in px. */
const SLACK_PX = 1;

/** The frame's height for these two viewports: the visual one's when the keyboard covers the layout. */
export function frameBlock(visual: Pick<VisualViewportLike, "height" | "scale"> | null, innerHeight: number): number | null {
  if (visual === null || visual.scale > 1 || visual.height >= innerHeight - SLACK_PX) {
    return null;
  }
  return Math.round(visual.height);
}

/** Writes `--frame-block` now and whenever the visual viewport resizes. Returns the stop. */
export function followFrameBlock(host: FrameHost): () => void {
  const apply = () => {
    const block = frameBlock(host.visualViewport, host.innerHeight);
    if (block === null) {
      host.root.style.removeProperty("--frame-block");
    } else {
      host.root.style.setProperty("--frame-block", `${block}px`);
    }
  };
  apply();
  host.visualViewport?.addEventListener("resize", apply);
  return () => host.visualViewport?.removeEventListener("resize", apply);
}
