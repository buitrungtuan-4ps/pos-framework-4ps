// The chain's stores side by side by what they took in the window: one read, a page at a time.
//
// It runs when asked and not on every load, because it is the one figure here about the whole chain.
// The cloud adds each store's days up and orders them, so a thousand stores cost the browser a page.

import { createSignal, Show } from "solid-js";

import type { StoreRevenue } from "../../api/schemas";
import { revenueByStore, type RevenueWindow } from "../../api/store-revenue";
import { type Column, DataTable } from "../../components/kit";
import { Banner, Button, Card } from "../../components/ui";
import { t } from "../../i18n";
import { followReports } from "../../lib/follow-reports";
import { failureOf } from "../../lib/resource";
import { createServerTable } from "../../lib/server-table";
import { formatAmount } from "../../state/money";
import { ReportCoverage } from "./ReportCoverage";

const columns = (): Column<StoreRevenue>[] => [
  { key: "store", header: t("reports.crossStoreStore"), cell: (row) => row.name },
  {
    key: "net",
    header: t("reports.crossStoreNet"),
    cell: (row) => <span class="font-medium">{formatAmount({ amount_minor: row.net, currency_code: row.currency_code })}</span>,
  },
];

function Comparison(props: { window: RevenueWindow }) {
  const table = createServerTable<StoreRevenue>((tenant, page) => revenueByStore(tenant, props.window, page));
  followReports("chain", table.resource.refetch);
  return (
    <>
      <ReportCoverage of="chain" window={() => props.window} />
      <Show when={failureOf(table.resource)}>{(message) => <Banner tone="danger" message={message()} />}</Show>
      <Show when={table.resource.value()}>
        {(loaded) => (
          <DataTable
            columns={columns()}
            rows={loaded().items}
            serverTotal={loaded().total}
            pageSize={table.asks.pageSize}
            onPage={table.onPage}
            onSort={table.asks.onSort}
            empty={<p class="text-sm text-ink-muted">{t("reports.revenueEmpty")}</p>}
          />
        )}
      </Show>
    </>
  );
}

export function CompareStores(props: { window: () => RevenueWindow }) {
  // The window as it was when the comparison was asked for; asking again reads the one composed now.
  const [asked, setAsked] = createSignal<RevenueWindow | null>(null);
  return (
    <Card
      title={t("reports.crossStoreTitle")}
      actions={
        <Button variant="secondary" onClick={() => setAsked(props.window())}>
          {t("reports.crossStoreLoad")}
        </Button>
      }
    >
      <p class="mb-3 text-sm text-ink-muted">{t("reports.crossStoreHint")}</p>
      <Show when={asked()} keyed>
        {(window) => <Comparison window={window} />}
      </Show>
    </Card>
  );
}
