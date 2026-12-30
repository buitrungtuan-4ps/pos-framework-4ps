// The chain's stores compared by what they took. Prices are T2, so the route is behind
// console.reports.revenue, as each store's own revenue is.

import { requestJson } from "./client";
import type { PageRequest } from "./queries";
import type { Page, StoreRevenue } from "./schemas";

/** A window of trading days; an absent end is open. */
export type RevenueWindow = { readonly from: string | undefined; readonly to: string | undefined };

/** One page of the tenant's active stores by revenue in `window`, the highest first. */
export const revenueByStore = (tenantId: string, window: RevenueWindow, page: PageRequest) => {
  const query = new URLSearchParams({ tenant_id: tenantId, limit: String(page.limit), offset: String(page.offset ?? 0) });
  if (window.from) query.set("from", window.from);
  if (window.to) query.set("to", window.to);
  return requestJson<Page<StoreRevenue>>("GET", `/admin/reports/revenue-by-store?${query.toString()}`);
};
