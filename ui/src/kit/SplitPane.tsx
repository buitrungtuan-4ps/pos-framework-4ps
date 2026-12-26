// Two panes of one screen (`docs/ui-ux.md` §2, migration plan steps 2.5 and 3.2): side by side from
// a terminal's width, and one column below it. The pay screen splits its flow in two equal panes;
// the order screen puts its bill and its menu in them (ADR-0321 decisions 1 and 5).
//
// **Below a terminal the panes dissolve** (`contents`): their blocks become one column in the
// order each block's `order-*` gives (placement, which the kit lets a caller set), so a phone keeps
// the order it always had (cash straight under the figure) while a terminal groups the same blocks
// into their two panes. Inside a pane the blocks keep that order too, so a caller numbers them in
// the order a phone reads them.
//
// **How wide each pane is** comes from the caller (`startWidth`, `endWidth`), one of the layout's
// pane widths (the size tokens `--size-bill-*`, `packages/shared/styles/scale.css`), so the order
// screen's bill column is the package's `bill_width` (`../package/order-look.ts`) and nothing here
// fixes a layout. A pane given no width takes the room left; given neither, the two split evenly.
//
// **Unbounded** (the default), the panes do not scroll on their own: the screen's body scrolls them
// both, and the screen's `ActionBar`, a sibling after this, stays at the body's foot
// (`./ActionBar.tsx`). **Bounded**, on a terminal the split is its parent's height and each pane
// scrolls inside itself, so one long pane never carries the other off the screen; a pane whose own
// last row is an `ActionBar` keeps it pinned under what scrolls. Bounding needs a parent bounded to
// the frame, as the order screen's body is.
//
// Pure: it reads no store and holds no words.

import type { JSX } from "solid-js";

/** A pane's width on a terminal: one of the layout's size tokens (20, 24 and 28rem). */
export type PaneWidth = "narrow" | "medium" | "wide";

/** Each width as its token's utility, written out whole so the stylesheet carries it. */
const WIDTH: Readonly<Record<PaneWidth, string>> = {
  narrow: "terminal:w-(--size-bill-narrow) terminal:shrink-0",
  medium: "terminal:w-(--size-bill-medium) terminal:shrink-0",
  wide: "terminal:w-(--size-bill-wide) terminal:shrink-0",
};

/** One pane's column: below a terminal it is not a box at all, and its blocks join the screen's column. */
const PANE = "contents terminal:flex terminal:min-w-0 terminal:flex-col";

/** What bounding adds to a pane on a terminal: it is no taller than the split, and scrolls. */
const BOUNDED_PANE = "terminal:min-h-0 terminal:overflow-y-auto";

export function SplitPane(props: {
  /** The first pane, the start side on a terminal. */
  readonly start: JSX.Element;
  /** The second pane, the end side on a terminal. */
  readonly end: JSX.Element;
  /** The start pane's width on a terminal; unset, it takes the room left. */
  readonly startWidth?: PaneWidth | undefined;
  /** The end pane's width on a terminal; unset, it takes the room left. */
  readonly endWidth?: PaneWidth | undefined;
  /** On a terminal, the split fills its parent's height and each pane scrolls on its own. */
  readonly bounded?: boolean;
  /** Placement only (`docs/ui-ux.md` §2). */
  readonly class?: string;
}): JSX.Element {
  const bounded = () => props.bounded === true;
  // Sized, the panes are a row, a sized pane its token's width and the other the rest; even, two
  // equal grid columns.
  const sized = () => props.startWidth !== undefined || props.endWidth !== undefined;
  const split = () => (sized() ? "terminal:flex-row" : `terminal:grid terminal:grid-cols-2 ${bounded() ? "terminal:grid-rows-1" : ""}`);
  const pane = (width: PaneWidth | undefined) => {
    const size = !sized() ? "" : width === undefined ? "terminal:flex-1" : WIDTH[width];
    return `${PANE} ${size} ${bounded() ? BOUNDED_PANE : ""}`;
  };
  return (
    <div
      class={`flex min-w-0 flex-col ${split()} ${bounded() ? "terminal:h-full" : "terminal:items-start"} terminal:gap-6 ${props.class ?? ""}`}
      data-split-pane=""
    >
      <div class={pane(props.startWidth)} data-pane="start">
        {props.start}
      </div>
      <div class={pane(props.endWidth)} data-pane="end">
        {props.end}
      </div>
    </div>
  );
}
