// A row that scrolls sideways says when more of it is out of view: the order screen's seat row and
// course strip (`../components/SeatPicker.tsx`, `../components/CourseSends.tsx`), each one line
// whatever it holds (ADR-0321 decision 7). Without a cue the last seat or course a row cuts off at
// the edge looked like the end of the row, and finding it took a swipe on the chance.
//
// `ref={moreCue}` on the row keeps `data-more` naming the edges with more past them, `start`,
// `end` or both, and empty where nothing is hidden; `app.css` fades the row out at those
// edges. It is read again as the row scrolls and as the row or its one child, the track holding
// what it shows, changes size, so a course appearing or a pane resizing moves the cue with it. In a
// right-to-left language the row's start is on the right, and `scrollLeft` runs negative from 0.

import { onCleanup } from "solid-js";

/** Keeps `row`'s `data-more` naming the edges it has more past (see the top). */
export function moreCue(row: HTMLElement): void {
  const mark = () => {
    const before = Math.abs(row.scrollLeft);
    const edges = `${before > 1 ? "start " : ""}${before + row.clientWidth < row.scrollWidth - 1 ? "end" : ""}`.trim();
    row.dataset.more = edges;
  };
  mark();
  row.addEventListener("scroll", mark, { passive: true });
  if (typeof ResizeObserver === "function") {
    const sized = new ResizeObserver(mark);
    sized.observe(row);
    if (row.firstElementChild) {
      sized.observe(row.firstElementChild);
    }
    onCleanup(() => sized.disconnect());
  }
}
