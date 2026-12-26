// A screen of the till (ADR-0321 decision 1): a flex column as tall as the frame's screen row, its
// rows a header, a body and an action bar. The body is a `ScrollRegion` (or panes of them) and takes
// what the header and the bar leave; the header and the bar are its siblings and never scroll, so a
// primary action cannot be off the screen at any length of content.
//
// A screen that draws none of its own (every screen not yet moved onto the kit) gets the frame's
// default scrolling body instead (`../App.tsx`), and scrolls as it always has.

import { Show, type JSX } from "solid-js";

export function Screen(props: {
  /** Title, back, secondary acts: pinned above the body. */
  readonly header?: JSX.Element;
  /** The acts that end the screen, an `ActionBar`: pinned under the body. */
  readonly actions?: JSX.Element;
  /** The body: a `ScrollRegion`, or panes of them. */
  readonly children: JSX.Element;
}): JSX.Element {
  return (
    <div class="relative flex h-full min-h-0 flex-col" data-screen="">
      <Show when={props.header}>
        <div class="shrink-0">{props.header}</div>
      </Show>
      {props.children}
      {props.actions}
    </div>
  );
}
