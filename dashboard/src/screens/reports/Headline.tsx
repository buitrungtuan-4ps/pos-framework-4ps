// The four figures at the top of Reports (UX Phase 2): Doanh thu, Số hóa đơn, TB/hóa đơn and Thuế
// over the window, each with the same figure for the period just before it. The previous period is
// one more read of the same revenue route.

import { createMemo, createResource, For, Show } from "solid-js";

import { api } from "../../api/client";
import type { DailyRevenue } from "../../api/schemas";
import { t, type MessageKey } from "../../i18n";
import { formatCount } from "../../lib/format";
import { change, headline, previousWindow, shownWindow } from "../../lib/report-headline";
import { formatAmount } from "../../state/money";
import { storeId, tenantId } from "../../state/session";

type Figure = { key: MessageKey; now: number | null; before: number | null; money: boolean };

export function Headline(props: { days: readonly DailyRevenue[]; from: string; to: string }) {
  const window = () => shownWindow(props.from, props.to, props.days);
  const previous = () => {
    const shown = window();
    return shown === null ? null : previousWindow(shown);
  };
  // Compared by what it says: the days are read again while a store sells, and the period before them is not.
  const asked = createMemo(
    () => {
      const range = previous();
      return range === null ? null : { tenant: tenantId(), store: storeId(), ...range };
    },
    null,
    { equals: (a, b) => JSON.stringify(a) === JSON.stringify(b) },
  );
  const [before] = createResource(
    asked,
    (range) => api.dailyRevenue(range.tenant, range.store, { from: range.from, to: range.to }),
  );
  const now = () => headline(props.days);
  const then = () => {
    const days = before.error ? undefined : before();
    return days === undefined ? null : headline(days);
  };
  const figures = (): Figure[] => [
    { key: "reports.headRevenue", now: now().revenue, before: then()?.revenue ?? null, money: true },
    { key: "reports.headBills", now: now().bills, before: then()?.bills ?? null, money: false },
    { key: "reports.headAverage", now: now().average, before: then()?.average ?? null, money: true },
    { key: "reports.headTax", now: now().tax, before: then()?.tax ?? null, money: true },
  ];
  const show = (value: number | null, isMoney: boolean) =>
    value === null
      ? "—"
      : isMoney
        ? formatAmount({ amount_minor: value, currency_code: now().currency || then()?.currency || "" })
        : formatCount(value);
  return (
    <section aria-label={t("reports.headLabel")} class="grid grid-cols-2 gap-3 lg:grid-cols-4">
      <For each={figures()}>
        {(figure) => (
          <div class="rounded-token border border-line bg-surface-raised p-4" data-testid="report-figure">
            <p class="text-sm text-ink-muted">{t(figure.key)}</p>
            <p class="mt-1 text-2xl font-semibold tabular-nums text-ink">{show(figure.now, figure.money)}</p>
            <p class="mt-1 text-xs text-ink-muted">
              <Show when={figure.before !== null} fallback={t("reports.headNoPrevious")}>
                {t("reports.headPrevious", { value: show(figure.before, figure.money) })}
                <Show when={change(figure.now, figure.before)}>{(delta) => ` (${delta()})`}</Show>
              </Show>
            </p>
          </div>
        )}
      </For>
    </section>
  );
}
