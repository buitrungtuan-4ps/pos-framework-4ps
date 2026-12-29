// Reports & analytics for the store in context (ADR-0081, Track O4). A windowed view over the
// materialised rollups: activity counts (everyone), and — for Owner/Admin, because prices are T2 —
// revenue, its tax by component, its fees by code, product mix ordered and sold, an X/Z report, and a cross-store
// comparison. Charts are hand-rolled inline SVG (no chart library, so nothing to load past the
// CSP). The operator sets the tenant/store in the top bar; the date-range window defaults to the
// server's most recent 90 trading days.
//
// The X/Z report's cash is the store's, and below it each drawer's where the day kept more than the
// store's one (ADR-0167 decision 13), under the till names the cloud read from the store's devices.

import { createSignal, For, Match, Show, Switch } from "solid-js";

import { api } from "../api/client";
import { t } from "../i18n";
import { createAdminResource, failureOf } from "../lib/resource";
import { RequireContext } from "../lib/scoped";
import { formatAmount } from "../state/money";
import { actingAdmin, tenantId } from "../state/session";
import { Banner, Button, Card, PageHeader } from "../components/ui";
import { DateRange, Tabs } from "../components/kit";
import { ProductMix } from "./reports/ProductMix";
import { DeliveryReconciliation } from "./reports/Delivery";
import { Headline } from "./reports/Headline";
import { RevenuePanel } from "./reports/RevenuePanel";
import { XzPanel } from "./reports/XzPanel";
import { apiMessage } from "../lib/errors";
import type { DailyRevenue, Store } from "../api/schemas";

/** Owner/Admin see money (revenue is T2); the server re-checks, so this only hides what would 403. */
function canReadRevenue(): boolean {
  const role = actingAdmin()?.role;
  return role === "owner" || role === "admin";
}

/** A minor-unit amount in a currency, read as money for the active locale (ADR-0135). */
function money(minor: number, currency: string): string {
  return formatAmount({ amount_minor: minor, currency_code: currency || "" });
}

/** The tabs under the four figures (UX Phase 2), in the order HQ reads them. */
type ReportTab = "revenue" | "mix" | "xz" | "delivery";

export function Reports() {
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [from, setFrom] = createSignal("");
  const [to, setTo] = createSignal("");
  const [tab, setTab] = createSignal<ReportTab>("revenue");
  const [cross, setCross] = createSignal<{ name: string; net: number; currency: string }[] | null>(
    null,
  );

  const win = () => ({ from: from() || undefined, to: to() || undefined });

  const fail = (caught: unknown) => setError(apiMessage(caught));

  /**
   * The windowed revenue read, for a role that may see money.
   *
   * On `createAdminResource` for the reasons every other screen is (D5): the read re-runs on a
   * context change, `loading` / `ready` / `failed` stay apart so a window that could not be read is
   * not drawn as a window with no trading in it, and `refetch()` is what the Apply button calls. It
   * reads `win()` inside the closure, so a refetch runs the window the operator has composed *now*.
   * The daily event counts it also used to read are on the Store activity screen (UX Phase 2).
   */
  const windowed = createAdminResource(
    async (tenant, store) => (canReadRevenue() ? await api.dailyRevenue(tenant, store, win()) : []),
    { scope: "store" },
  );

  const revenue = (): DailyRevenue[] => windowed.value() ?? [];

  // Cross-store: for each of the tenant's active stores, its total net over the window. N reads, run
  // on demand (not on every load) since a tenant can have many stores.
  const loadCrossStore = async () => {
    setBusy(true);
    try {
      const stores = (await api.listStores(tenantId())).filter(
        (store: Store) => store.status === "active",
      );
      const totals = await Promise.all(
        stores.map(async (store) => {
          const days = await api.dailyRevenue(tenantId(), store.store_id, win());
          const net = days.reduce((sum, day) => sum + day.net, 0);
          const currency = days.find((day) => day.currency_code)?.currency_code ?? "";
          return { name: store.name, net, currency };
        }),
      );
      totals.sort((a, b) => b.net - a.net);
      setCross(totals);
    } catch (caught) {
      fail(caught);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div>
      <PageHeader title={t("reports.title")} description={t("reports.description")} />
      <RequireContext need="tenant">
        <div class="flex flex-col gap-6">
          <Show when={error()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
          <Show when={failureOf(windowed)}>
            {(message) => <Banner tone="danger" message={message()} />}
          </Show>

          {/* Window */}
          <Card title={t("reports.window")}>
            <div class="flex flex-wrap items-end gap-4">
              {/* One control, not two fields that can be given backwards (V20). A window from the
                  30th to the 1st was an accepted query that returned nothing and explained
                  nothing; the pair clamps instead. */}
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
              {/* Not the Refresh button D5 killed, and it is relabelled here to stop reading like
                  one. Those thirty buttons existed because a screen had no idea how to re-read what
                  it had changed; this one runs the query the operator has just composed in the two
                  date fields beside it. A window nobody has changed needs no button, and does not
                  get one — the read above re-runs on its own when the shop changes. */}
              <Button
                disabled={windowed.loading()}
                onClick={() => void windowed.refetch()}
              >
                {t("reports.applyWindow")}
              </Button>
            </div>
            <p class="mt-2 text-sm text-ink-muted">{t("reports.windowHint")}</p>
          </Card>

          {/* Four figures first, then one tab at a time (UX Phase 2). */}
          <Show
            when={canReadRevenue()}
            fallback={<p class="text-sm text-ink-muted">{t("reports.needsRevenue")}</p>}
          >
            <RequireContext need="store">
              <Headline days={revenue()} from={from()} to={to()} />
            </RequireContext>
            <Tabs
              label={t("reports.tabsLabel")}
              tabs={[
                { key: "revenue", label: t("reports.tabRevenue") },
                { key: "mix", label: t("reports.tabMix") },
                { key: "xz", label: t("reports.tabXz") },
                { key: "delivery", label: t("reports.tabDelivery") },
              ]}
              active={tab()}
              onSelect={setTab}
            />
            <Switch>
              <Match when={tab() === "revenue"}>
                <RequireContext need="store">
                  <RevenuePanel revenue={revenue()} window={win} />
                </RequireContext>
                {/* Cross-store comparison — the tenant's shops side by side, no store context needed. */}
                <Show when={canReadRevenue()}>
                  <Card
                    title={t("reports.crossStoreTitle")}
                    actions={
                      <Button variant="secondary" disabled={busy()} onClick={() => void loadCrossStore()}>
                        {t("reports.crossStoreLoad")}
                      </Button>
                    }
                  >
                    <p class="mb-3 text-sm text-ink-muted">{t("reports.crossStoreHint")}</p>
                    <Show when={cross()}>
                      {(stores) => (
                        <Show
                          when={stores().length > 0}
                          fallback={<p class="text-sm text-ink-muted">{t("reports.revenueEmpty")}</p>}
                        >
                          <div class="overflow-x-auto">
                            <table class="w-full text-start text-sm">
                              <thead>
                                <tr class="border-b border-line text-ink-muted">
                                  <th class="py-2 pe-4 font-medium">{t("reports.crossStoreStore")}</th>
                                  <th class="py-2 font-medium">{t("reports.crossStoreNet")}</th>
                                </tr>
                              </thead>
                              <tbody>
                                <For each={stores()}>
                                  {(store) => (
                                    <tr class="border-b border-line text-ink">
                                      <td class="py-2 pe-4">{store.name}</td>
                                      <td class="py-2 font-medium">{money(store.net, store.currency)}</td>
                                    </tr>
                                  )}
                                </For>
                              </tbody>
                            </table>
                          </div>
                        </Show>
                      )}
                    </Show>
                  </Card>
                </Show>
              </Match>
              <Match when={tab() === "mix"}>
                <RequireContext need="store">
                  <Card title={t("reports.productMixTitle")}>
                    <ProductMix days={revenue()} currency={revenue().find((day) => day.currency_code)?.currency_code ?? ""} />
                  </Card>
                </RequireContext>
              </Match>
              <Match when={tab() === "xz"}>
                <RequireContext need="store">
                  <XzPanel />
                </RequireContext>
              </Match>
              <Match when={tab() === "delivery"}>
                <RequireContext need="store">
                  <DeliveryReconciliation window={win} />
                </RequireContext>
              </Match>
            </Switch>
          </Show>
        </div>
      </RequireContext>
    </div>
  );
}
