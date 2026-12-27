// A row that scrolls sideways says when more of it is out of view: every one-line row on the till
// that scrolls rather than wraps (ADR-0321 decision 7), the order screen's seat row, course strip
// and category tabs, the floor's area tabs, the kitchen board's station tabs, the pay screen's even
// split when it holds more counts than fit, and a terminal's status bar destinations
// (`docs/ui-ux.md` §3). Without a cue the last item a row cuts off at the edge looked like the end of
// the row, and finding it took a swipe on the chance.
//
// `ref={moreCue}` on the row keeps `data-more` naming the edges with more past them, `start`,
// `end` or both, and empty where nothing is hidden; `app.css` fades the row out at those
// edges. It is read again as the row scrolls and as the row or its one child, the track holding
// what it shows, changes size, so an item appearing or a pane resizing moves the cue with it. In a
// right-to-left language the row's start is on the right, and `scrollLeft` runs negative from 0.
//
// The row's chosen item (`aria-pressed` or `aria-selected` true) is kept in view, clear of the fade:
// when the row is drawn with one already chosen (a table reopened on seat 9, a kitchen board on its
// third station), and when a tap chooses one half under the fade. Once painted, as the status bar
// scrolls its shown screen into view (reading the layout inside the tap would lay it out twice,
// ADR-0208); by the least distance, clear of the fade (the row's scroll padding); and only the row,
// since `scrollIntoView` would also scroll the page where it scrolls (a phone on its side), moving
// the screen under a table just opened.

import { onCleanup } from "solid-js";

import { afterPaint } from "./after-paint";

/** Keeps `row`'s `data-more` naming the edges it has more past, and its chosen item in view. */
export function moreCue(row: HTMLElement): void {
  const mark = () => {
    const before = Math.abs(row.scrollLeft);
    const edges = `${before > 1 ? "start " : ""}${before + row.clientWidth < row.scrollWidth - 1 ? "end" : ""}`.trim();
    row.dataset.more = edges;
  };
  const show = () =>
    void afterPaint().then(() => {
      // The row may have gone before the paint: a screen left within the frame, or a test torn down.
      if (!row.isConnected) {
        return;
      }
      const chosen = row.querySelector('[aria-pressed="true"],[aria-selected="true"]');
      if (chosen) {
        const fade = parseFloat(getComputedStyle(row).scrollPaddingInlineStart) || 0;
        const shown = row.getBoundingClientRect();
        const at = chosen.getBoundingClientRect();
        row.scrollBy({ left: Math.min(0, at.left - shown.left - fade) || Math.max(0, at.right - shown.right + fade) });
      }
    });
  mark();
  show();
  row.addEventListener("scroll", mark, { passive: true });
  const picked = new MutationObserver(show);
  picked.observe(row, { subtree: true, attributeFilter: ["aria-pressed", "aria-selected"] });
  onCleanup(() => picked.disconnect());
  if (typeof ResizeObserver === "function") {
    const sized = new ResizeObserver(mark);
    sized.observe(row);
    if (row.firstElementChild) {
      sized.observe(row.firstElementChild);
    }
    onCleanup(() => sized.disconnect());
  }
}
