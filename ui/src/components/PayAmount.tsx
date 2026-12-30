// What the bill on the pay screen owes (`../screens/Pay.tsx`): the edge's figure, large, and on a
// reduced bill the arithmetic around it. Nothing here is the till's own sum: every row is a field of
// the edge's check (ADR-0028). Until the check lands, a placeholder stands where the figure will be,
// rather than a guess the till has no means to make.
//
// Inside a `pay_layout` (ADR-0337) it is drawn in two parts: the amount owed on one line (`figure`),
// pinned at the head of the screen, and the arithmetic around it (`arithmetic`), which scrolls with
// its pane. Outside one it is drawn whole, the label, the arithmetic and the figure under it.

import { For, Show, useContext } from "solid-js";

import type { CheckResponse, FeeLine } from "../api/schemas";
import { t } from "../i18n";
import { PayLayoutContext } from "../package/pay-regions";
import { reduced } from "../state/pay-figures";
import { formatAmount } from "../state/store";
import { CheckRow } from "./ui";

export function PayAmount(props: {
  /** The pinned one-line `figure`; left out, the whole inside no `pay_layout` and the arithmetic inside one. */
  readonly part?: "figure";
  /** The edge's check for the bill on screen, or null until it lands. */
  readonly check: CheckResponse | null;
  /** Whether this fee may be waived here, now (ADR-0159 decision 5). */
  readonly canWaive: (fee: FeeLine) => boolean;
  /** A waive is already being reasoned about, so no fee offers another. */
  readonly waiving: boolean;
  readonly askWaiveFee: (fee: FeeLine) => void;
}) {
  const loading = () => <p class="h-8 w-40 animate-pulse rounded-token bg-surface-raised" role="status" aria-label={t("pay.amount_loading")} data-outcome="amount-loading" />;
  const figure = (totals: () => CheckResponse) => (
    <p class="text-2xl font-semibold tabular-nums" data-outcome="amount-due">
      {formatAmount(totals().total_due)}
    </p>
  );
  if (props.part === "figure") {
    return (
      // Side by side where both fit; where they do not (Japanese at the largest text on a phone) the
      // label goes above the figure, never down its side a character at a time.
      <div class="flex flex-wrap items-center justify-between gap-x-2 py-2">
        <p class="max-w-full text-sm text-ink-muted">{t("pay.amount_due")}</p>
        <div class="ms-auto whitespace-nowrap">
          <Show when={props.check} fallback={loading()}>
            {(totals) => figure(totals)}
          </Show>
        </div>
      </div>
    );
  }
  const whole = useContext(PayLayoutContext) === undefined;
  return (
    <>
      <Show when={whole}>
        <p class="mt-4 text-sm text-ink-muted">{t("pay.amount_due")}</p>
      </Show>
      <Show when={props.check} fallback={whole ? loading() : null}>
        {(totals) => (
          <>
            {/* A reduced bill says so and by how much. A total that simply came out smaller
                than the food on the table is the kind of figure a guest queries and nobody
                at the till can explain. Shown only when there is one, because a row of
                zeroes on every bill is noise the eye learns to skip. */}
            {/* And once it is reduced, the bill's own arithmetic around it: the lines before tax,
                what came off, each fee, and the tax the edge worked out again on what is left —
                so the figures add up to the total rather than leaving a gap nobody can explain
                (UX-11). The tax line is the edge's `tax_total`, never the till's. */}
            <Show when={reduced(totals())}>
              <CheckRow label={t("order.subtotal")} amount={formatAmount(totals().subtotal)} outcome="bill-subtotal" />
            </Show>
            <Show when={totals().discount_total.amount_minor > 0}>
              <div data-outcome="bill-discounted"><CheckRow label={t("pay.discount_applied")} amount={formatAmount(totals().discount_total)} minus /></div>
            </Show>
            <Show when={totals().comp_total.amount_minor > 0}>
              <CheckRow label={t("pay.comp_applied")} amount={formatAmount(totals().comp_total)} minus />
            </Show>
            {/* Each fee the bill carries, under its own name (ADR-0159). The figure below
                already includes them: the till shows the edge's arithmetic, never its own.
                A fee its rule lets staff waive carries **Waive** (decision 5). */}
            <For
              each={(totals().fee_lines ?? []).filter(
                (fee) => fee.amount.amount_minor !== 0,
              )}
            >
              {(fee) => (
                <p
                  class="flex items-center justify-between gap-2 text-sm text-ink-muted"
                  data-outcome="bill-fee"
                >
                  <span>{fee.display_name}</span>
                  <span class="flex items-center gap-2">
                    <span class="tabular-nums">{formatAmount(fee.amount)}</span>
                    <Show when={props.canWaive(fee) && !props.waiving}>
                      <button
                        type="button"
                        class="min-h-touch rounded-token border border-line px-3 text-sm"
                        data-step="askWaiveFee"
                        onClick={() => props.askWaiveFee(fee)}
                      >
                        {t("pay.waive_fee")}
                      </button>
                    </Show>
                  </span>
                </p>
              )}
            </For>
            <Show when={reduced(totals())}>
              <CheckRow label={t("order.tax")} amount={formatAmount(totals().tax_total)} outcome="bill-tax" />
            </Show>
            <Show when={whole}>{figure(totals)}</Show>
          </>
        )}
      </Show>
    </>
  );
}
