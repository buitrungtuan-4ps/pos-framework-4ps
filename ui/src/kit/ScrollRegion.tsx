// The one thing in the till that scrolls (ADR-0321 decisions 1 and 3). It fills the rest of the
// flex column it sits in — the frame's screen row, a `Screen`'s body, a pane — and scrolls inside
// itself, so what is outside it (a header, an `ActionBar`) stays where it is however long it is.
//
// Given `changed`, it keeps the item last changed in view: each time it is told, the element inside
// it marked `data-changed` is brought into view by the least distance in the frame it is drawn
// (`../lib/changed-line.ts`), and again each time `shown` changes while one is marked, so a region
// that slides open shows its changed item rather than its top.

import type { JSX } from "solid-js";

import { keepChangedInView } from "../lib/changed-line";

/** What a screen's body adds: on a frame too short to bound, the page scrolls rather than the body. */
const BODY = "frame-short:flex-none frame-short:overflow-visible";

export function ScrollRegion(props: {
  /** The item last changed, told each time it changes; `undefined` while nothing is. */
  readonly changed?: string | undefined;
  /** A value that, when it changes, brings the changed item into view again. */
  readonly shown?: unknown;
  /**
   * Whether this is a screen's body, the region the frame's screen row holds. On a frame too short
   * to bound (`frame-short:`) a body does not scroll on its own and the page scrolls instead, as it
   * did before; a region inside the body (a bill's lines) scrolls whatever the frame.
   */
  readonly body?: boolean;
  /**
   * Whether the keyboard can stop on the region itself and scroll it: for one that may hold nothing
   * else to stop on, as a day's figures do (WCAG 2.1.1). Chromium does so by itself; not every
   * WebView does.
   */
  readonly focusable?: boolean;
  /** Placement only (`docs/ui-ux.md` §2): the classes a parent's layout gives its rows. */
  readonly class?: string;
  readonly children: JSX.Element;
}): JSX.Element {
  return (
    <div
      ref={(region) => keepChangedInView(region, () => props.changed, () => props.shown)}
      class={`min-h-0 flex-1 overflow-y-auto -outline-offset-2 ${props.body === true ? BODY : ""} ${props.class ?? ""}`}
      tabindex={props.focusable === true ? 0 : undefined}
      data-scroll-region=""
    >
      {props.children}
    </div>
  );
}
