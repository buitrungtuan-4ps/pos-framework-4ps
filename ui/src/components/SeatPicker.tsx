// Whose dish the next items are (`../screens/Order.tsx`). Chosen before the items, as
// `docs/ui-ux.md` §3 asks, and sticky: a server orders a whole seat's worth at once, so making it
// per-item would be one extra tap per dish. Tapping the chosen seat again clears it, which is how
// "this one is for the table" is said without a second control.
//
// The screen draws it only where the store assigns seats and said how many this table has: the edge
// refuses a seat when the capability is off, and offering an act that can only be refused teaches an
// operator the till is unreliable.

import { For } from "solid-js";

import { t } from "../i18n";

export function SeatPicker(props: {
  /** How many seats the published floor plan gives this table. */
  readonly count: number;
  /** The seat the next items are for, if one is chosen. */
  readonly chosen: number | undefined;
  readonly chooseSeat: (seat: number) => void;
}) {
  return (
    <div class="mb-3 flex flex-wrap items-center gap-2">
      <span class="text-sm text-ink-muted">{t("order.seat_for")}</span>
      <For each={Array.from({ length: props.count }, (_, index) => index + 1)}>
        {(seat) => (
          <button
            type="button"
            class="min-h-touch w-11 rounded-token border border-line tabular-nums"
            classList={{
              "bg-primary text-primary-ink": props.chosen === seat,
              "text-ink": props.chosen !== seat,
            }}
            aria-pressed={props.chosen === seat}
            data-step="chooseSeat"
            onClick={() => props.chooseSeat(seat)}
          >
            {seat}
          </button>
        )}
      </For>
    </div>
  );
}
