// Two panes of one screen (`docs/ui-ux.md` §2, migration plan step 3.2): side by side from a
// terminal's width, and one column below it. The pay screen is its first user: the bill's figure,
// split and tip in the first pane, the tenders and their keypad in the second.
//
// **Below a terminal the panes dissolve** (`contents`): their blocks become one column in the
// order each block's `order-*` gives (placement, which the kit lets a caller set), so a phone keeps
// the order it always had (cash straight under the figure) while a terminal groups the same blocks
// into their two panes. Inside a pane the blocks keep that order too, so a caller numbers them in
// the order a phone reads them.
//
// The panes do not scroll on their own: the screen's body scrolls them both, and the screen's
// `ActionBar`, a sibling after this, stays at the body's foot (`./ActionBar.tsx`). A pane that
// scrolls inside itself needs a screen bounded to the frame, which a package's `screen_frame` is
// not.
//
// Pure: it reads no store and holds no words.

import type { JSX } from "solid-js";

/** One pane's column: below a terminal it is not a box at all, and its blocks join the screen's column. */
const PANE = "contents terminal:flex terminal:min-w-0 terminal:flex-col";

export function SplitPane(props: {
  /** The first pane, the start side on a terminal. */
  readonly start: JSX.Element;
  /** The second pane, the end side on a terminal. */
  readonly end: JSX.Element;
  /** Placement only (`docs/ui-ux.md` §2). */
  readonly class?: string;
}): JSX.Element {
  return (
    <div class={`flex min-w-0 flex-col terminal:grid terminal:grid-cols-2 terminal:items-start terminal:gap-6 ${props.class ?? ""}`} data-split-pane="">
      <div class={PANE} data-pane="start">
        {props.start}
      </div>
      <div class={PANE} data-pane="end">
        {props.end}
      </div>
    </div>
  );
}
