// Splitting by item and by seat on the pay screen (ADR-0128, `../screens/Pay.tsx`): pick the lines
// one guest is paying for and split them off into a bill of their own, and what is left stays open
// as the next bill. Behind a button rather than a list on every bill, because the list would push
// the tenders below the fold on a phone for every settle that never splits.

import { For, Show } from "solid-js";

import { t } from "../i18n";
import { Check, chosen } from "../kit/Chosen";
import { formatQuantity } from "../lib/money";
import { can } from "../state/permissions";
import { formatAmount, type OrderLine } from "../state/store";

/** The two ways into a split of lines: by item, and by seat where the store assigns them. */
export function SplitByItem(props: {
  /** How many lines the bill covers, or null until the edge has said. */
  readonly coveredCount: number | null;
  readonly picking: boolean;
  /** How many equal shares, or null outside an even split. */
  readonly ways: number | null;
  /** How many payments the bill has taken; a split is made before the first. */
  readonly takenCount: number;
  /** The bill's lines by seat, or null where a split by seat would split nothing. */
  readonly seatParts: string[][] | null;
  readonly splitByItem: () => void;
  readonly splitBySeat: () => void;
}) {
  return (
    <Show when={(props.coveredCount ?? 0) > 1 && !props.picking && can("billing.bill.split")}>
      <div class="mt-2 flex gap-2">
        <button
          type="button"
          class="min-h-touch flex-1 rounded-token border border-line bg-surface disabled:opacity-50"
          disabled={props.ways !== null || props.takenCount > 0}
          data-step="splitByItem"
          onClick={() => props.splitByItem()}
        >
          {t("pay.split_by_item")}
        </button>
        {/* By seat, where the store assigns them: the partition is already written on the
            lines, so it costs one tap and no picking. */}
        <Show when={props.seatParts}>
          {(parts) => (
            <button
              type="button"
              class="min-h-touch flex-1 rounded-token border border-line bg-surface disabled:opacity-50"
              disabled={props.ways !== null || props.takenCount > 0}
              data-step="splitBySeat"
              onClick={() => props.splitBySeat()}
            >
              {t("pay.split_by_seat", { count: parts().length })}
            </button>
          )}
        </Show>
      </div>
    </Show>
  );
}

/** The bill's lines, open for picking what one guest pays for, and the split that takes them off. */
export function SplitPicker(props: {
  readonly picking: boolean;
  /** The lines the bill covers, in a stable order. */
  readonly lines: OrderLine[];
  readonly picked: ReadonlySet<string>;
  /** Something picked and something left. */
  readonly canSplitOff: boolean;
  readonly pickLine: (lineId: string) => void;
  readonly splitOff: () => void;
  readonly setPicking: (open: boolean) => void;
}) {
  return (
    <Show when={props.picking}>
      <div class="mt-3 rounded-token border border-line bg-surface p-3">
        <p class="text-sm text-ink-muted">{t("pay.split_pick")}</p>
        <ul class="mt-2 flex list-none flex-col gap-2 p-0">
          <For each={props.lines}>
            {(line) => (
              <li>
                <button
                  type="button"
                  class={`flex min-h-touch w-full items-center justify-between gap-2 rounded-token border px-3 text-start ${chosen(props.picked.has(line.orderLineId))}`}
                  aria-pressed={props.picked.has(line.orderLineId)}
                  data-step="pickLine"
                  onClick={() => props.pickLine(line.orderLineId)}
                >
                  <span>
                    <Show when={props.picked.has(line.orderLineId)}><Check /> </Show>
                    {`${formatQuantity(line.quantityMilli)} × ${line.name}`}
                  </span>
                  <span class="tabular-nums">{formatAmount(line.lineTotal)}</span>
                </button>
              </li>
            )}
          </For>
        </ul>
        <button
          type="button"
          class="mt-3 min-h-touch w-full rounded-token bg-primary font-semibold text-primary-ink disabled:opacity-50"
          disabled={!props.canSplitOff}
          data-step="splitOff"
          onClick={() => props.splitOff()}
        >
          {t("pay.split_off", { count: props.picked.size })}
        </button>
        <button
          type="button"
          class="mt-2 min-h-touch w-full rounded-token border border-line text-sm text-ink-muted"
          onClick={() => props.setPicking(false)}
        >
          {t("common.cancel")}
        </button>
      </div>
    </Show>
  );
}
