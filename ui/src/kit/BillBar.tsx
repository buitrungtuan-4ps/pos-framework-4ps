// The order screen's bill where the package puts it as a bar (`bill: bar`, ADR-0312; ADR-0321
// decisions 1 and 5; `docs/ui-ux.md` §2). Closed, it is the collapsed bill at the foot of the
// screen: a row saying what is on the bill, and under it whatever the caller keeps there (the two
// buttons that end the screen), so sending and paying stay one tap away. Open, it is the whole
// bill over the menu, the row at its top to close it, the caller's footer still at its foot. The
// geometry is the kit's, as the frame's positioning is (`bill-bar:`, `../app.css`), fixed to the
// page on a frame too short to bound.
//
// Where the package puts the bill beside the menu (`bill: side`), the element is no box at all
// (`contents`) and the row is not drawn: the bill and its footer are rows of whatever holds them,
// on a terminal the bill's pane of the order screen's `SplitPane`, which bounds it, scrolls its
// lines and keeps the footer under them (`./SplitPane.tsx`). Pure: the caller passes the summary in
// words, the open state and the bill.

import type { JSX } from "solid-js";

export function BillBar(props: {
  /** What is on the bill, one string with its total inside it ("3 items · 245.000₫"): the row is on the page on every class, hidden off the bar, and a figure of its own would be a second copy of the total. */
  readonly summary: string;
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  /** The bill and its footer. */
  readonly children: JSX.Element;
  /** The summary row's replay mark. */
  readonly "data-outcome"?: string;
}): JSX.Element {
  return (
    <div class="contents bill-bar:@container/bill bill-bar:absolute bill-bar:frame-short:fixed bill-bar:inset-x-0 bill-bar:bottom-0 bill-bar:z-(--z-bar) bill-bar:flex bill-bar:max-h-[85%] bill-bar:flex-col bill-bar:rounded-t-token bill-bar:border-t bill-bar:border-line bill-bar:bg-canvas bill-bar:px-4 bill-bar:pb-4 bill-bar:shadow-overlay">
      <button
        type="button"
        class="mb-3 hidden min-h-touch w-full shrink-0 items-center justify-between gap-3 bg-canvas py-2 text-start bill-bar:flex"
        aria-expanded={props.open}
        data-outcome={props["data-outcome"]}
        onClick={() => props.onOpenChange(!props.open)}
      >
        <span class="text-lg font-semibold tabular-nums">{props.summary}</span>
        <span aria-hidden="true">{props.open ? "▾" : "▴"}</span>
      </button>
      {props.children}
    </div>
  );
}
