// The kitchen's board (`docs/ui-ux.md` §3, kitchen display): tickets in columns, oldest first in
// reading order, 12px apart, and 16px (`gap-kds`, the kitchen's density set) on a device published as
// a kitchen display (ADR-0321 decision 4). One column on a phone, two from a tablet,
// and on a terminal-wide panel as many as the screen asks for: the board fits four tickets across,
// the pass three, because a pass ticket holds a whole table.
//
// The children are the tickets, and the screen's own empty-board sentence as a `<For>` fallback.

import type { JSX } from "solid-js";

// Whole class lists, so Tailwind finds every one of them in the source.
const COLUMNS = {
  3: "grid grid-cols-1 gap-3 kds:gap-kds tablet:grid-cols-2 terminal:grid-cols-3",
  4: "grid grid-cols-1 gap-3 kds:gap-kds tablet:grid-cols-2 terminal:grid-cols-4",
} as const;

export function Board(props: {
  /** How many tickets sit side by side on a terminal-wide panel. */
  readonly columns: keyof typeof COLUMNS;
  readonly children: JSX.Element;
}): JSX.Element {
  return (
    <div class={COLUMNS[props.columns]} data-board="">
      {props.children}
    </div>
  );
}
