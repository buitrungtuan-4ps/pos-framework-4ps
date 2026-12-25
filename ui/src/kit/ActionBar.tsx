// The row of acts that end a screen or a pane (ADR-0321 decision 1, DS-19): a sibling of the body
// that scrolls, never inside it, so however long the body runs the bar stays on the screen. It holds
// a summary, at most two secondary acts and one primary, the primary at the end side.
//
// Where its pane is itself inside a scroller (a published `side` bill below a terminal's width) it
// sticks to that scroller's foot instead, so it is still under the thumb.

import type { JSX } from "solid-js";

export function ActionBar(props: {
  /** Placement only (`docs/ui-ux.md` §2): the classes the pane's layout gives its last row. */
  readonly class?: string;
  readonly children: JSX.Element;
}): JSX.Element {
  return (
    <div class={`sticky bottom-0 shrink-0 ${props.class ?? ""}`} data-action-bar="">
      {props.children}
    </div>
  );
}
