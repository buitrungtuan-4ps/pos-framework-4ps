// One ticket on the kitchen's board (`docs/ui-ux.md` §3, kitchen display): a heading that names
// whose food it is, its age beside it, the dishes, and a foot. The whole card is one tap, because a
// cook in a rush hits a card, not a button on it, so nothing else on a ticket is a target.
//
// A late ticket wears the danger border and says so in `data-state`; the screen still draws the age
// as a number, because colour alone says "late" only to somebody who can see red. The screen keeps
// its replay marks: `data-step` and `data-outcome` pass straight through to the card. Each slot is
// read once, where it is drawn, as Solid compiles a JSX prop to a getter that builds it on read.

import type { JSX } from "solid-js";

export function Ticket(props: {
  /** Whose food: the table, or a counter order's number. */
  readonly heading: JSX.Element;
  /** How long the kitchen has had it, at the end side of the heading row. */
  readonly age?: JSX.Element;
  /** Waited past its station's threshold. */
  readonly late?: boolean;
  /** The dishes. */
  readonly children: JSX.Element;
  /** Under the dishes: what a tap does. */
  readonly foot?: JSX.Element;
  readonly onClick: () => void;
  /** Shown but answering no tap, for a person who may not act on it. */
  readonly disabled?: boolean;
  readonly "data-step"?: string;
  readonly "data-outcome"?: string;
}): JSX.Element {
  return (
    <button
      type="button"
      class="flex min-h-money flex-col items-start gap-1 rounded-token border bg-surface-raised p-4 text-start"
      classList={{ "border-line": props.late !== true, "border-danger": props.late === true }}
      disabled={props.disabled}
      data-state={props.late === true ? "late" : "waiting"}
      data-step={props["data-step"]}
      data-outcome={props["data-outcome"]}
      onClick={() => props.onClick()}
    >
      <span class="flex w-full items-baseline justify-between gap-3">
        {props.heading}
        {props.age}
      </span>
      {props.children}
      {props.foot}
    </button>
  );
}
