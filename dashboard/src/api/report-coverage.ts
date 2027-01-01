// How complete a report is, read beside its figures (ADR-0385).

import { requestJson } from "./client";
import type { components } from "./generated/admin";

export type Coverage = components["schemas"]["Coverage"];
export type StoreNotWhole = components["schemas"]["StoreNotWhole"];

/** The coverage of one store's report, or of the whole chain's, over a window. */
export const reportCoverage = (
  tenant: string,
  store: string | undefined,
  window: { from?: string | undefined; to?: string | undefined },
) => {
  const query = new URLSearchParams({ tenant_id: tenant });
  if (store) query.set("store_id", store);
  if (window.from) query.set("from", window.from);
  if (window.to) query.set("to", window.to);
  return requestJson<Coverage>("GET", `/admin/reports/coverage?${query.toString()}`);
};
