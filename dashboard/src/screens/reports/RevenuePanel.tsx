// The Revenue tab of Reports (UX Phase 2): the window's takings by day, the tax by component and
// the fees, each with its CSV export. Moved here whole from the screen; what they show is unchanged.

import { createMemo, For, Show } from "solid-js";

import { api } from "../../api/client";
import type { DailyRevenue, FeeTotal, TaxComponentTotal } from "../../api/schemas";
import { Button, Card } from "../../components/ui";
import { t } from "../../i18n";
import { percentText } from "../../lib/fees";
import { formatCount } from "../../lib/format";
import { formatAmount } from "../../state/money";
import { storeId, tenantId } from "../../state/session";
import { BarChart } from "./BarChart";

/** A minor-unit amount in a currency, read as money for the active locale (ADR-0135). */
function money(minor: number, currency: string): string {
  return formatAmount({ amount_minor: minor, currency_code: currency || "" });
}

/** The window's takings, day by day, with the chart and the CSV. */
function RevenueByDay(props: { revenue: readonly DailyRevenue[]; window: () => { from?: string; to?: string } }) {
  const revenue = () => props.revenue;
  const win = props.window;
  return (
    <>
      {/* Revenue */}
      <Card
        title={t("reports.revenueTitle")}
        actions={
          <Button
            variant="secondary"
                        onClick={() => void api.exportRevenueCsv(tenantId(), storeId(), win())}
          >
            {t("reports.exportCsv")}
          </Button>
        }
      >
        <Show
          when={revenue().length > 0}
          fallback={<p class="text-sm text-ink-muted">{t("reports.revenueEmpty")}</p>}
        >
          <BarChart data={revenue().map((day) => day.net)} label={t("reports.revenueChart")} />
          <div class="mt-3 overflow-x-auto">
            <table class="w-full text-start text-sm">
              <thead>
                <tr class="border-b border-line text-ink-muted">
                  <th class="py-2 pe-4 font-medium">{t("reports.date")}</th>
                  <th class="py-2 pe-4 font-medium">{t("reports.bills")}</th>
                  <th class="py-2 pe-4 font-medium">{t("reports.tax")}</th>
                  <th class="py-2 font-medium">{t("reports.net")}</th>
                </tr>
              </thead>
              <tbody>
                <For each={revenue()}>
                  {(day) => (
                    <tr class="border-b border-line text-ink">
                      <td class="py-2 pe-4 font-mono">{day.business_date}</td>
                      <td class="py-2 pe-4">{formatCount(day.bills)}</td>
                      <td class="py-2 pe-4">{money(day.tax, day.currency_code)}</td>
                      <td class="py-2 font-medium">{money(day.net, day.currency_code)}</td>
                    </tr>
                  )}
                </For>
              </tbody>
            </table>
          </div>
        </Show>
      </Card>
    </>
  );
}

/** The window's tax by component and rate (ADR-0168), drawn only when one was recorded. */
function TaxByComponent(props: { revenue: readonly DailyRevenue[]; window: () => { from?: string; to?: string } }) {
  const revenue = () => props.revenue;
  const win = props.window;
  const revenueCurrency = () => revenue().find((day) => day.currency_code)?.currency_code ?? "";
  // Each tax component over the window, by name and rate (ADR-0168 decision 5): the days' tax
  // summed, in name-then-rate order as the export lists them. No total: a bill settled before its
  // store recorded components is in the day's tax and under none, so a sum here is not the tax.
  const taxComponentTotals = createMemo(() => {
    const totals = new Map<string, TaxComponentTotal>();
    for (const day of revenue()) {
      for (const part of day.by_tax_component ?? []) {
        const key = `${part.component_name} ${part.rate_basis_points}`;
        const held = totals.get(key)?.tax ?? 0;
        totals.set(key, { ...part, tax: held + part.tax });
      }
    }
    const byName = (a: TaxComponentTotal, b: TaxComponentTotal) =>
      a.component_name < b.component_name ? -1 : a.component_name > b.component_name ? 1 : 0;
    return [...totals.values()].sort(
      (a, b) => byName(a, b) || a.rate_basis_points - b.rate_basis_points,
    );
  });

  return (
    <>
      {/* Tax by component (ADR-0168), under the day's tax. Unlike the Fees card, it is not
          drawn at all for a window that recorded no component, rather than drawn empty: a
          store whose tax table names none, as every Vietnamese and Japanese one, never will,
          and an empty card on every visit would be clutter. */}
      <Show when={taxComponentTotals().length > 0}>
        <Card
          title={t("reports.taxComponentsTitle")}
          actions={
            <Button
              variant="secondary"
                            onClick={() => void api.exportRevenueTaxCsv(tenantId(), storeId(), win())}
            >
              {t("reports.exportCsv")}
            </Button>
          }
        >
          <div class="overflow-x-auto">
            <table class="w-full text-start text-sm">
              <thead>
                <tr class="border-b border-line text-ink-muted">
                  <th class="py-2 pe-4 font-medium">{t("reports.taxComponent")}</th>
                  <th class="py-2 pe-4 font-medium">{t("reports.taxComponentRate")}</th>
                  <th class="py-2 font-medium">{t("reports.tax")}</th>
                </tr>
              </thead>
              <tbody>
                <For each={taxComponentTotals()}>
                  {(part) => (
                    <tr class="border-b border-line text-ink">
                      <td class="py-2 pe-4 font-mono">{part.component_name}</td>
                      <td class="py-2 pe-4">
                        {t("reports.taxComponentPercent", {
                          rate: percentText({
                            numerator: part.rate_basis_points,
                            denominator: 10_000,
                          }),
                        })}
                      </td>
                      <td class="py-2 font-medium">{money(part.tax, revenueCurrency())}</td>
                    </tr>
                  )}
                </For>
              </tbody>
            </table>
          </div>
          <p class="mt-2 text-sm text-ink-muted">{t("reports.taxComponentsHint")}</p>
        </Card>
      </Show>
    </>
  );
}

/** The window's fees by code (ADR-0159). */
function FeesByCode(props: { revenue: readonly DailyRevenue[]; window: () => { from?: string; to?: string } }) {
  const revenue = () => props.revenue;
  const win = props.window;
  const revenueCurrency = () => revenue().find((day) => day.currency_code)?.currency_code ?? "";
  // Each fee over the window, by code (ADR-0159): the days' totals summed, under the latest day's
  // name, and in code order as the export lists them.
  const feeTotals = createMemo(() => {
    const totals = new Map<string, FeeTotal & { code: string }>();
    for (const day of revenue()) {
      for (const [code, fee] of Object.entries(day.by_fee)) {
        const held = totals.get(code);
        totals.set(code, {
          code,
          name: fee.name || (held?.name ?? ""),
          bills: (held?.bills ?? 0) + fee.bills,
          amount: (held?.amount ?? 0) + fee.amount,
          tax: (held?.tax ?? 0) + fee.tax,
        });
      }
    }
    return [...totals.values()].sort((a, b) => (a.code < b.code ? -1 : a.code > b.code ? 1 : 0));
  });

  return (
    <>
      {/* Fees by code (ADR-0159) */}
      <Card
        title={t("reports.feesTitle")}
        actions={
          <Button
            variant="secondary"
                        onClick={() => void api.exportRevenueFeesCsv(tenantId(), storeId(), win())}
          >
            {t("reports.exportCsv")}
          </Button>
        }
      >
        <Show
          when={feeTotals().length > 0}
          fallback={<p class="text-sm text-ink-muted">{t("reports.feesEmpty")}</p>}
        >
          <div class="overflow-x-auto">
            <table class="w-full text-start text-sm">
              <thead>
                <tr class="border-b border-line text-ink-muted">
                  <th class="py-2 pe-4 font-medium">{t("reports.feeName")}</th>
                  <th class="py-2 pe-4 font-medium">{t("reports.feeCode")}</th>
                  <th class="py-2 pe-4 font-medium">{t("reports.bills")}</th>
                  <th class="py-2 pe-4 font-medium">{t("reports.feeAmount")}</th>
                  <th class="py-2 font-medium">{t("reports.tax")}</th>
                </tr>
              </thead>
              <tbody>
                <For each={feeTotals()}>
                  {(fee) => (
                    <tr class="border-b border-line text-ink">
                      <td class="py-2 pe-4">{fee.name}</td>
                      <td class="py-2 pe-4 font-mono">{fee.code}</td>
                      <td class="py-2 pe-4">{formatCount(fee.bills)}</td>
                      <td class="py-2 pe-4 font-medium">
                        {money(fee.amount, revenueCurrency())}
                      </td>
                      <td class="py-2">{money(fee.tax, revenueCurrency())}</td>
                    </tr>
                  )}
                </For>
              </tbody>
            </table>
          </div>
        </Show>
        <p class="mt-2 text-sm text-ink-muted">{t("reports.feesHint")}</p>
      </Card>
    </>
  );
}

export function RevenuePanel(props: {
  revenue: readonly DailyRevenue[];
  window: () => { from?: string; to?: string };
}) {
  return (
    <div class="flex flex-col gap-6">
      <RevenueByDay revenue={props.revenue} window={props.window} />
      <TaxByComponent revenue={props.revenue} window={props.window} />
      <FeesByCode revenue={props.revenue} window={props.window} />
    </div>
  );
}
