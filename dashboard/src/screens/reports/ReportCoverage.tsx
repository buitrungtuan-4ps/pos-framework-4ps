// How complete the figures beside it are (ADR-0385 decisions 5 and 6): the time up to which every store in
// the report has reported, or which stores are not whole and why. A coverage that cannot be read says so:
// silence would read as "complete".

import { For, Match, Show, Switch } from "solid-js";

import { reportCoverage, type StoreNotWhole } from "../../api/report-coverage";
import { t, type MessageKey } from "../../i18n";
import { ageAt } from "../../lib/clock";
import { followReports } from "../../lib/follow-reports";
import { formatCount, formatInstant, formatRelativeAge } from "../../lib/format";
import { createAdminResource } from "../../lib/resource";

/** A coverage is about time, so it is read again even when no figure moved. */
const READ_AGAIN_MS = 60_000;

const REASON: Record<string, MessageKey> = {
  BEHIND: "reports.notWhole.behind",
  OFFLINE: "reports.notWhole.offline",
  COUNTING: "reports.notWhole.counting",
  EVENTS_MISSING: "reports.notWhole.eventsMissing",
  FIGURES_DIFFER: "reports.notWhole.figuresDiffer",
};

function NotWholeRow(props: { store: StoreNotWhole }) {
  const reason = () => t(REASON[props.store.reason] ?? "reports.notWhole.behind");
  return (
    <li>
      <span class="font-medium">{props.store.name}</span>
      {": "}
      {reason()}
      <Show when={props.store.reported_until_ms}>
        {(until) => ` (${t("reports.reportedUntil", { when: formatRelativeAge(ageAt(until())) })})`}
      </Show>
    </li>
  );
}

export function ReportCoverage(props: {
  readonly of: "store" | "chain";
  readonly window?: () => { from?: string | undefined; to?: string | undefined };
}) {
  const read = createAdminResource(
    (tenant, store) => reportCoverage(tenant, props.of === "store" ? store : undefined, props.window?.() ?? {}),
    { scope: props.of === "store" ? "store" : "tenant", intervalMs: READ_AGAIN_MS },
  );
  followReports(props.of, read.refetch, { alsoTime: true });
  const unread = () => read.state().state === "failed" || read.notRefreshed() !== null;
  return (
    <div role="status" class="text-sm" data-testid="report-coverage">
      <Switch>
        <Match when={unread()}>
          <p class="text-danger">{t("reports.coverageUnread")}</p>
        </Match>
        <Match when={read.value()} keyed>
          {(coverage) => (
            <Show
              when={!coverage.complete}
              fallback={
                <p class="text-ink-muted">
                  {coverage.reported_until_ms === null
                    ? t("reports.noStoreYet")
                    : t("reports.completeUntil", { when: formatInstant(coverage.reported_until_ms) })}
                </p>
              }
            >
              <details class="rounded-token border border-danger p-3 text-ink">
                <summary class="cursor-pointer font-medium text-danger">
                  {props.of === "store"
                    ? t("reports.notCompleteStore")
                    : t("reports.notCompleteChain", {
                        count: formatCount(coverage.not_whole_total),
                        stores: formatCount(coverage.stores),
                      })}
                </summary>
                <ul class="mt-2 flex flex-col gap-1">
                  <For each={coverage.not_whole}>{(store) => <NotWholeRow store={store} />}</For>
                </ul>
                <Show when={coverage.not_whole_total > coverage.not_whole.length}>
                  <p class="mt-1 text-ink-muted">
                    {t("reports.notWholeMore", {
                      count: formatCount(coverage.not_whole_total - coverage.not_whole.length),
                    })}
                  </p>
                </Show>
              </details>
            </Show>
          )}
        </Match>
      </Switch>
    </div>
  );
}
