// Asks that a store's closed days be held against its events now (ADR-0385 decision 9).

import { requestJson } from "./client";
import type { components } from "./generated/admin";

/** Makes every closed day of the store due, and says how many there are. */
export const checkReports = (tenant: string, store: string) =>
  requestJson<components["schemas"]["CheckAsked"]>(
    "POST",
    `/admin/stores/${encodeURIComponent(store)}/reports/check?tenant_id=${encodeURIComponent(tenant)}`,
  );
