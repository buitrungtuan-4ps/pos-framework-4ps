// The Két/ca (X/Z) tab of Reports (UX Phase 2): the X for today or the Z for a past day, its cash,
// its voided bills and its drawers. Moved here whole from the screen.

import { createSignal, Show } from "solid-js";

import { api } from "../../api/client";
import type { XzReport } from "../../api/schemas";
import { Button, Card } from "../../components/ui";
import { DateField, Toolbar } from "../../components/kit";
import { t } from "../../i18n";
import { apiMessage } from "../../lib/errors";
import { followReports } from "../../lib/follow-reports";
import { formatCount } from "../../lib/format";
import { onScopedContext } from "../../lib/scoped";
import { formatAmount } from "../../state/money";
import { storeId, tenantId } from "../../state/session";
import { Banner } from "../../components/ui";
import { DrawerTable } from "./DrawerTable";
import { XzCash } from "./XzCash";
import { XzChannels } from "./XzChannels";

/** A minor-unit amount in a currency, read as money for the active locale (ADR-0135). */
function money(minor: number, currency: string): string {
  return formatAmount({ amount_minor: minor, currency_code: currency || "" });
}

/**
 * The bills voided after payment on the X/Z report's day, with what their guests had paid and the
 * cash handed back (ADR-0184 decision 9): per store, never per person. Drawn only on a day with
 * one, then the drawers.
 */
function XzExtras(props: { report: XzReport }) {
  const voided = () => props.report.revenue.voided_after_payment;
  const cash = (minor: number) => money(minor, props.report.revenue.currency_code);
  return (
    <>
      <Show when={voided()}>
        {(day) => (
          <dl class="mt-4 grid grid-cols-2 gap-x-6 gap-y-2 text-sm sm:grid-cols-3">
            <div>
              <dt class="text-ink-muted">{t("reports.voidedAfterPayment")}</dt>
              <dd class="font-medium text-ink">
                {t("reports.voidedBills", { count: day().bills, amount: cash(day().amount) })}
              </dd>
            </div>
            <div>
              <dt class="text-ink-muted">{t("reports.voidedCash")}</dt>
              <dd class="text-ink">{cash(props.report.cash.voided_cash ?? 0)}</dd>
            </div>
          </dl>
        )}
      </Show>
      <DrawerTable report={props.report} />
    </>
  );
}

export function XzPanel() {
  const [error, setError] = createSignal("");
  const [xz, setXz] = createSignal<XzReport | null>(null);
  const [xzDate, setXzDate] = createSignal("");
  const loadXz = async () => {
    try {
      setXz(await api.xzReport(tenantId(), storeId(), xzDate() || undefined));
      setError("");
    } catch (caught) {
      setError(apiMessage(caught));
    }
  };
  onScopedContext("store", () => void loadXz());
  // The day on screen, not one being typed into the field and not yet asked for.
  followReports("store", async () => {
    const shown = xz();
    if (shown === null || shown.business_date === (xzDate() || shown.business_date)) await loadXz();
  });
  return (
    <div class="flex flex-col gap-3">
      <Show when={error()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
      {/* X/Z report */}
      <Card title={t("reports.xzTitle")}>
        <p class="mb-3 text-sm text-ink-muted">{t("reports.xzHint")}</p>
        <Toolbar
          trailing={
            <Button variant="secondary" onClick={() => void loadXz()}>
              {t("reports.xzView")}
            </Button>
          }
        >
          {/* The kit's date field, like the window above it (V20): the same control, in the
              same shape, on the two date questions this screen asks. */}
          <DateField label={t("reports.xzDate")} value={xzDate()} onChange={setXzDate} />
        </Toolbar>
        <Show when={xz()} fallback={<p class="text-sm text-ink-muted">{t("reports.empty")}</p>}>
          {(report) => (
            <dl class="grid grid-cols-2 gap-x-6 gap-y-2 text-sm sm:grid-cols-3">
              <div>
                <dt class="text-ink-muted">{t("reports.xzKind")}</dt>
                <dd class="font-medium text-ink">
                  {report().kind === "Z" ? t("reports.xzKindZ") : t("reports.xzKindX")}
                  {" · "}
                  <span class="font-mono">{report().business_date}</span>
                </dd>
              </div>
              <div>
                <dt class="text-ink-muted">{t("reports.net")}</dt>
                <dd class="font-medium text-ink">
                  {money(report().revenue.net, report().revenue.currency_code)}
                </dd>
              </div>
              <div>
                <dt class="text-ink-muted">{t("reports.bills")}</dt>
                <dd class="text-ink">{formatCount(report().revenue.bills)}</dd>
              </div>
              <XzCash report={report()} />
            </dl>
          )}
        </Show>
        <Show when={xz()}>{(report) => <XzExtras report={report()} />}</Show>
        <Show when={xz()}>{(report) => <XzChannels report={report()} />}</Show>
      </Card>
    </div>
  );
}
