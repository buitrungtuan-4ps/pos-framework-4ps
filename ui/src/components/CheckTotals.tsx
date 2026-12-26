// What the table owes, on the screen the order is taken on (`../screens/Order.tsx`).
// `docs/ui-ux.md` §8 asks for the total to be the largest thing on a money screen, and asking a
// guest's question should not change the order's state, so this shows the figure without opening a
// bill.
//
// The lines are the edge's, not a sum this app made: one calculation, in the domain (ADR-0028). A
// read that has not landed shows a dash rather than a zero, because a zero is a number and "I do not
// know yet" is not.

import { For, Show } from "solid-js";

import type { CheckResponse, FeeLine } from "../api/schemas";
import { t } from "../i18n";
import { formatAmount } from "../state/store";

export function CheckTotals(props: {
  /** The edge's figure for the table, or undefined until it has priced it. */
  readonly check: CheckResponse | undefined;
  /** Whether the tablet's bar is closed, which hides the figure under it. */
  readonly barClosed: boolean;
  /** Whether this fee carries **Waive** now. */
  readonly canWaive: (fee: FeeLine) => boolean;
  readonly askWaiveFee: (fee: FeeLine) => void;
}) {
  return (
    <div
      class="mt-4 rounded-token border border-line bg-surface p-3"
      classList={{ "bill-bar:hidden": props.barClosed }}
      data-outcome="check-total"
    >
      <Show
        when={props.check}
        fallback={<p class="text-right text-2xl font-semibold tabular-nums">{"—"}</p>}
      >
        {(totals) => (
          <>
            <div class="flex justify-between text-sm text-ink-muted">
              <span>{t("order.subtotal")}</span>
              <span class="tabular-nums">{formatAmount(totals().subtotal)}</span>
            </div>
            {/* Each fee under its own name, as the receipt prints it (ADR-0159): one that
                charged nothing is left off, as it is on paper. A fee its rule lets staff
                waive carries **Waive** once a bill is open to waive it on (decision 5). */}
            <For
              each={(totals().fee_lines ?? []).filter(
                (fee) => fee.amount.amount_minor !== 0,
              )}
            >
              {(fee) => (
                <div
                  class="flex items-center justify-between gap-2 text-sm text-ink-muted"
                  data-outcome="check-fee"
                >
                  <span>{fee.display_name}</span>
                  <span class="flex items-center gap-2">
                    <span class="tabular-nums">{formatAmount(fee.amount)}</span>
                    <Show when={props.canWaive(fee)}>
                      <button
                        type="button"
                        class="min-h-touch rounded-token border border-line px-3 text-sm"
                        data-step="askWaiveFee"
                        onClick={() => props.askWaiveFee(fee)}
                      >
                        {t("order.waive_fee")}
                      </button>
                    </Show>
                  </span>
                </div>
              )}
            </For>
            <div class="flex justify-between text-sm text-ink-muted">
              <span>{t("order.tax")}</span>
              <span class="tabular-nums">{formatAmount(totals().tax_total)}</span>
            </div>
            <div class="mt-1 flex items-baseline justify-between">
              <span class="text-sm font-semibold">{t("order.total")}</span>
              <span class="text-2xl font-semibold tabular-nums">
                {formatAmount(totals().total_due)}
              </span>
            </div>
          </>
        )}
      </Show>
    </div>
  );
}
