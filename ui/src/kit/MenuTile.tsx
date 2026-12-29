// A dish on the order screen's menu (`docs/ui-ux.md` §2, ADR-0321 decision 6, migration plan step
// 2.6): the most-tapped element on the till, so it is one `<button>` and nothing reactive beyond
// what it shows.
//
// - The dish's name, at most two lines and then an ellipsis, so a long Vietnamese name never makes
//   one tile taller than its row. Where the name and the price do not fit side by side, a phone's
//   narrow tile, the price wraps under the name rather than squeezing it.
// - What it costs, or why it will not sell, on its end side: `detail`, formatted by the caller.
// - A **count badge** ("×2") while the bill holds unsent units of the dish, so a repeat tap, which
//   raises the identical unsent line rather than adding one, is seen to land on the tile tapped.
//   Absent at zero; the badge is the caller's words.
// - `struck`: the name is struck through, for a dish the kitchen has run out of.
// - `pressed`: the tile is a toggle (marking dishes sold out), said as `aria-pressed`; on, it wears
//   the danger border, so a dish marked out reads at arm's length. Absent where the tile sells.
//
// The press is painted from `data-pressed` (`packages/ui-kit/src/press.ts`), as the kit's `Button`
// is. Pure: no store and no words of its own. The package's tile size (`../components/MenuGrid.tsx`)
// styles the button from the grid around it.

import { Show, type JSX } from "solid-js";

import { createPress } from "../../../packages/ui-kit/src/press";

export function MenuTile(props: {
  /** The dish's caption, in the operator's language. */
  label: string;
  /** The price, or why the dish will not sell, already formatted. */
  detail: JSX.Element;
  /** The unsent units on the bill, already worded ("×2"); omitted at zero. */
  badge?: string | undefined;
  struck?: boolean;
  /** Only for a tile that toggles; omitted where the tile sells. */
  pressed?: boolean | undefined;
  disabled?: boolean;
  "data-step"?: string;
  onClick: () => void;
}): JSX.Element {
  return (
    <button
      ref={createPress()}
      type="button"
      class={`flex min-h-touch flex-wrap items-center justify-between gap-x-2 gap-y-1 rounded-token border bg-surface px-3 py-2 text-start touch-manipulation data-pressed:bg-surface-raised disabled:opacity-50 ${
        props.pressed === true ? "border-2 border-danger" : "border-line"
      }`}
      disabled={props.disabled}
      aria-pressed={props.pressed}
      data-step={props["data-step"]}
      onClick={() => props.onClick()}
    >
      <span class={`line-clamp-2 ${props.struck === true ? "line-through" : ""}`}>{props.label}</span>
      <span class="ms-auto flex items-center gap-2">
        <Show when={props.badge}>
          {(badge) => (
            <span class="rounded-token bg-primary px-1.5 text-sm font-semibold tabular-nums text-primary-ink" data-outcome="tile-count">
              {badge()}
            </span>
          )}
        </Show>
        {props.detail}
      </span>
    </button>
  );
}
