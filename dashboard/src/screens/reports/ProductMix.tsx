// The product mix over the window, in two columns (ADR-0261 decision 3): "Ordered" ("Đã gọi"), every
// item as ordered, voided bills' included, as it always read; and "Sold" ("Đã bán"), the items of the
// bills that settled and stayed paid, which agrees with revenue. The top ten by ordered value.

import { For, Show } from "solid-js";

import type { DailyRevenue } from "../../api/schemas";
import { t } from "../../i18n";
import { formatMilli } from "../../lib/custom-data";
import { formatAmount } from "../../state/money";

/** One item over the window: its name, and what was ordered and sold of it. */
export type MixRow = {
  name: string;
  orderedQtyMilli: number;
  orderedValue: number;
  soldQtyMilli: number;
  soldValue: number;
};

/** The window's days summed by item, under the latest name, the top `limit` by ordered value. */
export function productMixRows(days: readonly DailyRevenue[], limit = 10): MixRow[] {
  const totals = new Map<string, MixRow>();
  for (const day of days) {
    for (const [id, mix] of Object.entries(day.by_item)) {
      const row = totals.get(id) ?? { name: mix.name, orderedQtyMilli: 0, orderedValue: 0, soldQtyMilli: 0, soldValue: 0 };
      row.name = mix.name || row.name;
      row.orderedQtyMilli += mix.ordered_qty_milli;
      row.orderedValue += mix.ordered_value;
      row.soldQtyMilli += mix.sold_qty_milli ?? 0;
      row.soldValue += mix.sold_value ?? 0;
      totals.set(id, row);
    }
  }
  return [...totals.values()].sort((a, b) => b.orderedValue - a.orderedValue).slice(0, limit);
}

function Figure(props: { qtyMilli: number; value: number; currency: string }) {
  return (
    <td class="text-right tabular-nums">
      {formatMilli(props.qtyMilli)} · {formatAmount({ amount_minor: props.value, currency_code: props.currency })}
    </td>
  );
}

export function ProductMix(props: { days: readonly DailyRevenue[]; currency: string }) {
  const rows = () => productMixRows(props.days);
  return (
    <Show
      when={rows().length > 0}
      fallback={<p class="text-sm text-ink-muted">{t("reports.productMixEmpty")}</p>}
    >
      <table class="w-full text-sm" data-outcome="product-mix">
        <thead>
          <tr class="text-left text-ink-muted">
            <th>{t("reports.productMixItem")}</th>
            <th class="text-right">{t("reports.productMixOrdered")}</th>
            <th class="text-right">{t("reports.productMixSold")}</th>
          </tr>
        </thead>
        <tbody>
          <For each={rows()}>
            {(row) => (
              <tr>
                <td class="truncate text-ink">{row.name}</td>
                <Figure qtyMilli={row.orderedQtyMilli} value={row.orderedValue} currency={props.currency} />
                <Figure qtyMilli={row.soldQtyMilli} value={row.soldValue} currency={props.currency} />
              </tr>
            )}
          </For>
        </tbody>
      </table>
      <p class="mt-2 text-sm text-ink-muted">{t("reports.productMixHint")}</p>
    </Show>
  );
}
