// Splitting the bill evenly on the pay screen (the till review's first gap, ADR-0220,
// `../screens/Pay.tsx`). A row of guest counts rather than a button that opens one, so a split costs
// one tap before the guests' own: a screen that asked "split?" first would make every split a tap
// longer and every other settle no shorter.

import { For, Show } from "solid-js";

import { t } from "../i18n";
import { moreCue } from "../lib/more-cue";
import { can } from "../state/permissions";
import { splitWays } from "../state/store";

// How many guest counts fit the even split's row as five equal columns: two to six, the row every
// store had before it could set its own most (ADR-0160 decision 2). More than that and the row
// scrolls sideways instead, like the kitchen board's station tabs. A second row for the rarer larger
// party would push the tenders below the fold on a phone for every bill, split or not. Scrolling,
// the edge with counts past it fades, and the chosen count is kept in view (`../lib/more-cue.ts`).
const SPLIT_COLUMNS = 5;

export function SplitEvenly(props: {
  /** How many equal shares, or null outside an even split. */
  readonly ways: number | null;
  /** How many payments the bill has taken; a split is chosen before the first. */
  readonly takenCount: number;
  /** Whether the lines are open for a split by item. */
  readonly picking: boolean;
  readonly splitEvenly: (n: number) => void;
}) {
  return (
    <Show when={can("billing.payment.take") && splitWays().length > 0}>
      <h2 class="mt-6 mb-2 text-sm font-semibold text-ink-muted">{t("pay.split")}</h2>
      <div ref={moreCue} class={splitWays().length > SPLIT_COLUMNS ? "-mx-1 overflow-x-auto px-1 pb-1" : ""}>
        <div class={splitWays().length > SPLIT_COLUMNS ? "flex w-max gap-2" : "grid grid-cols-5 gap-2"}>
          <For each={splitWays()}>
            {(n) => (
              <button
                type="button"
                class="min-h-touch rounded-token border border-line bg-surface tabular-nums disabled:opacity-50"
                classList={{
                  "border-accent": props.ways === n,
                  "min-w-touch shrink-0": splitWays().length > SPLIT_COLUMNS,
                }}
                aria-pressed={props.ways === n}
                aria-label={t("pay.split_ways", { count: n })}
                disabled={props.takenCount > 0 || props.picking}
                data-step="splitEvenly"
                onClick={() => props.splitEvenly(n)}
              >
                {n}
              </button>
            )}
          </For>
        </div>
      </div>
    </Show>
  );
}
