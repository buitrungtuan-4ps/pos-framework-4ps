// One row of a list the operator acts on (`docs/ui-ux.md` §2): a bill line. What the row is sits on
// the start side, in a column that takes the room left (the name, what was chosen, the note, and
// under them its figure and state), and its few controls on the end side, so the row stays as tall
// as a touch target however narrow the list. The row wraps: a `RowMenu`'s strip, drawn among the
// end controls, takes the full width under the row, in the flow, so it cannot open off the screen.
//
// The row last added or changed is marked `data-changed`, which is what its `ScrollRegion` keeps in
// view (ADR-0321 decision 3). Pure: the caller passes the content, the controls and the marks.

import type { JSX } from "solid-js";

export function ListRow(props: {
  /** What the row is, on the start side. */
  readonly children: JSX.Element;
  /** The row's controls, on the end side. */
  readonly end?: JSX.Element;
  /** This is the row a tap last added or changed. */
  readonly changed?: boolean;
  readonly "data-outcome"?: string;
}): JSX.Element {
  return (
    <li
      class="flex flex-wrap items-center gap-x-3 gap-y-2 rounded-token border border-line bg-surface p-3"
      data-outcome={props["data-outcome"]}
      data-changed={props.changed === true ? "" : undefined}
    >
      <span class="flex min-w-0 flex-1 flex-col">{props.children}</span>
      {props.end}
    </li>
  );
}
