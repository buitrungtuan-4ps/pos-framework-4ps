// The till's frame (ADR-0321 decision 1, `docs/ui-ux.md` §1 principle 9): the viewport's height
// and no more, so the document never scrolls. Its rows are the status bar, the banners, and the
// screen, which takes what is left; only a `ScrollRegion` inside the screen scrolls.
//
// The height is `#root`'s, which is the viewport's, or `--frame-block` where a WebView leaves the
// soft keyboard over the page (`../app.css`), so the frame's last row sits above the keys. A frame
// too short to hold the status bar, a screen's pinned rows and some of its body (`frame-short:`, a
// phone on its side) is not bounded: the page scrolls, as it did before, the status bar with it.

import type { JSX } from "solid-js";

export function AppFrame(props: {
  /** The status bar, pinned at the top. */
  readonly status: JSX.Element;
  /** Page-level system state (offline, superseded, version), under the status bar. */
  readonly banners: JSX.Element;
  /** Whether nothing in the frame can be reached, as under the idle lock. */
  readonly inert?: boolean;
  /** The screen row: a flex column of the space left, whose body is a `ScrollRegion`. */
  readonly children: JSX.Element;
}): JSX.Element {
  return (
    <div
      class="flex h-full flex-col overflow-hidden frame-short:h-auto frame-short:min-h-full frame-short:overflow-visible"
      inert={props.inert === true ? true : undefined}
      data-frame=""
    >
      <div class="shrink-0">{props.status}</div>
      <div class="shrink-0">{props.banners}</div>
      {props.children}
    </div>
  );
}
