// Store activity (UX Phase 2, under Kỹ thuật): how many events each trading day carried, and of
// which kinds, with the CSV of the daily rollups. It used to be the first card on Reports; it is a
// health signal for an engineer, not a figure HQ reads, so it moved here. Same read, same export.

import { createSignal, For, Show } from "solid-js";

import { api } from "../api/client";
import type { DailyRollup } from "../api/schemas";
import { Banner, Button, Card, PageHeader } from "../components/ui";
import { DateRange } from "../components/kit";
import { t } from "../i18n";
import { followReports } from "../lib/follow-reports";
import { formatCount } from "../lib/format";
import { createAdminResource, failureOf } from "../lib/resource";
import { RequireContext } from "../lib/scoped";
import { storeId, tenantId } from "../state/session";
import { ReportCoverage } from "./reports/ReportCoverage";
import { BarChart } from "./reports/BarChart";

/** The three kinds a day carried most of, as "kind count, …". */
function topTypes(row: DailyRollup): string {
  return Object.entries(row.by_type)
    .sort(([, a], [, b]) => b - a)
    .slice(0, 3)
    .map(([type, count]) => `${type} ${formatCount(count)}`)
    .join(", ");
}

export function Activity() {
  const [from, setFrom] = createSignal("");
  const [to, setTo] = createSignal("");
  const win = () => ({ from: from() || undefined, to: to() || undefined });
  const rollups = createAdminResource((tenant, store) => api.dailyRollups(tenant, store, win()), {
    scope: "store",
  });
  followReports("store", rollups.refetch);
  const rows = (): DailyRollup[] => rollups.value() ?? [];
  const busy = () => rollups.state().state === "loading";
  return (
    <div>
      <PageHeader title={t("nav.activity")} description={t("activity.description")} />
      <RequireContext need="store">
        <div class="flex flex-col gap-6">
          <Show when={failureOf(rollups)}>{(message) => <Banner tone="danger" message={message()} />}</Show>
          <Card title={t("reports.window")}>
            <div class="flex flex-wrap items-end gap-4">
              <DateRange
                fromLabel={t("reports.from")}
                toLabel={t("reports.to")}
                from={from()}
                to={to()}
                onChange={(nextFrom, nextTo) => {
                  setFrom(nextFrom);
                  setTo(nextTo);
                }}
              />
              <Button disabled={busy()} onClick={() => void rollups.refetch()}>
                {t("reports.applyWindow")}
              </Button>
            </div>
          </Card>
          {/* Events per trading day */}
          <Card
            title={t("reports.activityTitle")}
            actions={
              <Button
                variant="secondary"
                disabled={busy()}
                onClick={() => void api.exportRollupsCsv(tenantId(), storeId(), win())}
              >
                {t("reports.exportCsv")}
              </Button>
            }
          >
            <Show
              when={rows().length > 0}
              fallback={<p class="text-sm text-ink-muted">{t("reports.empty")}</p>}
            >
              <ReportCoverage of="store" window={win} />
              <BarChart data={rows().map((row) => row.total_events)} label={t("reports.activityChart")} />
              <div class="mt-3 overflow-x-auto">
                <table class="w-full text-start text-sm">
                  <thead>
                    <tr class="border-b border-line text-ink-muted">
                      <th class="py-2 pe-4 font-medium">{t("reports.date")}</th>
                      <th class="py-2 pe-4 font-medium">{t("reports.events")}</th>
                      <th class="py-2 font-medium">{t("reports.byType")}</th>
                    </tr>
                  </thead>
                  <tbody>
                    <For each={rows()}>
                      {(row) => (
                        <tr class="border-b border-line text-ink">
                          <td class="py-2 pe-4 font-mono">{row.business_date}</td>
                          <td class="py-2 pe-4">{formatCount(row.total_events)}</td>
                          <td class="py-2 text-ink-muted">{topTypes(row)}</td>
                        </tr>
                      )}
                    </For>
                  </tbody>
                </table>
              </div>
            </Show>
          </Card>
        </div>
      </RequireContext>
    </div>
  );
}
