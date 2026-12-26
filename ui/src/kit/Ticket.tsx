// One ticket on the kitchen's board (`docs/ui-ux.md` §3, kitchen display): a heading that names
// whose food it is, its age beside it, the dishes, and a foot. The whole card is one tap, because a
// cook in a rush hits a card, not a button on it, so nothing else on a ticket is a target. The one
// exception is a ticket with no tap of its own (the pass's, whose act is "All away"): it is a plain
// card and its act is the one button in its foot.
//
// A late ticket wears the danger border and says so in `data-state`; the screen still draws the age
// as a number, because colour alone says "late" only to somebody who can see red. The screen keeps
// its replay marks: `data-step` and `data-outcome` pass straight through to the card. Each slot is
// read once, where it is drawn, as Solid compiles a JSX prop to a getter that builds it on read.

import { Show, type JSX } from "solid-js";

const SURFACE = "flex min-h-money flex-col items-start gap-1 rounded-token border bg-surface-raised p-4 text-start";

export function Ticket(props: {
  /** Whose food: the table, or a counter order's number. */
  readonly heading: JSX.Element;
  /** How long the kitchen has had it, at the end side of the heading row. */
  readonly age?: JSX.Element;
  /** Waited past its station's threshold. */
  readonly late?: boolean;
  /** The dishes. */
  readonly children: JSX.Element;
  /** Under the dishes: what a tap does, or the ticket's one act when the card is not itself a tap. */
  readonly foot?: JSX.Element;
  /** The whole card's tap. Without it the card is not a button, and its act sits in `foot`. */
  readonly onClick?: () => void;
  /** Shown but answering no tap, for a person who may not act on it. */
  readonly disabled?: boolean;
  readonly "data-step"?: string;
  readonly "data-outcome"?: string;
}): JSX.Element {
  const parts = () => (
    <>
      <span class="flex w-full items-baseline justify-between gap-3">
        {props.heading}
        {props.age}
      </span>
      {props.children}
      {props.foot}
    </>
  );
  const border = () => ({ "border-line": props.late !== true, "border-danger": props.late === true });
  const state = () => (props.late === true ? "late" : "waiting");
  return (
    <Show
      when={props.onClick}
      fallback={
        <div class={SURFACE} classList={border()} data-state={state()} data-outcome={props["data-outcome"]}>
          {parts()}
        </div>
      }
    >
      <button
        type="button"
        class={SURFACE}
        classList={border()}
        disabled={props.disabled}
        data-state={state()}
        data-step={props["data-step"]}
        data-outcome={props["data-outcome"]}
        onClick={() => props.onClick?.()}
      >
        {parts()}
      </button>
    </Show>
  );
}
