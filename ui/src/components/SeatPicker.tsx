// Whose dish the next items are (`../screens/Order.tsx`). Chosen before the items, as
// `docs/ui-ux.md` §3 asks, and sticky: a server orders a whole seat's worth at once, so making it
// per-item would be one extra tap per dish. Tapping the chosen seat again clears it, which is how
// "this one is for the table" is said without a second control.
//
// The screen draws it only where the store assigns seats and said how many this table has: the edge
// refuses a seat when the capability is off, and offering an act that can only be refused teaches an
// operator the till is unreliable.
//
// Where it is drawn, it is pinned above the bill's lines whenever the bill shows, the closed bill
// bar included (ADR-0321 decision 7), so choosing the seat stays the first of the two taps from
// any state of the bill. It is one line however many seats the table has: it scrolls sideways
// rather than wrapping, so a twelve-seat table costs the bill no more height than a two-seat one.
// The edge with seats past it fades (`../lib/more-cue.ts`), and the chosen seat is scrolled into
// view, so a table reopened on seat 9 shows seat 9.

import { createEffect, For } from "solid-js";

import { t } from "../i18n";
import { afterPaint } from "../lib/after-paint";
import { moreCue } from "../lib/more-cue";

export function SeatPicker(props: {
  /** How many seats the published floor plan gives this table. */
  readonly count: number;
  /** The seat the next items are for, if one is chosen. */
  readonly chosen: number | undefined;
  readonly chooseSeat: (seat: number) => void;
}) {
  let held: HTMLElement | undefined;
  const row = (element: HTMLElement) => {
    held = element;
    moreCue(element);
  };
  // The chosen seat in view: when a table is opened again with its seat still chosen, and when a
  // tap chooses one half under the fade. Once painted, as the status bar scrolls its shown screen
  // into view (reading the layout inside the tap would lay it out twice, ADR-0208); by the least
  // distance, clear of the fade (the row's scroll padding); and only the row, since
  // `scrollIntoView` would also scroll the page where it scrolls (a phone on its side), moving the
  // screen under a table just opened.
  createEffect(() => {
    if (props.chosen !== undefined) {
      void afterPaint().then(() => {
        const seat = held?.querySelector('[aria-pressed="true"]');
        if (held && seat) {
          const fade = parseFloat(getComputedStyle(held).scrollPaddingInlineStart) || 0;
          const shown = held.getBoundingClientRect();
          const at = seat.getBoundingClientRect();
          held.scrollBy({ left: Math.min(0, at.left - shown.left - fade) || Math.max(0, at.right - shown.right + fade) });
        }
      });
    }
  });
  return (
    <div ref={row} class="mb-3 shrink-0 overflow-x-auto">
      <div class="flex w-max items-center gap-2">
        <span class="whitespace-nowrap text-sm text-ink-muted">{t("order.seat_for")}</span>
        <For each={Array.from({ length: props.count }, (_, index) => index + 1)}>
          {(seat) => (
            <button
              type="button"
              class={`min-h-touch w-11 rounded-token border border-line tabular-nums ${props.chosen === seat ? "bg-primary text-primary-ink" : "text-ink"}`}
              aria-pressed={props.chosen === seat}
              data-step="chooseSeat"
              onClick={() => props.chooseSeat(seat)}
            >
              {seat}
            </button>
          )}
        </For>
      </div>
    </div>
  );
}
