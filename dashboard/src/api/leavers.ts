// The people who have left, and how long their names are kept (ADR-0362). Their own module, so
// `client.ts` stays inside its size baseline and the console's entry inside its own.

import { requestJson } from "./client";
import type { LeaversToMask } from "./schemas";

/** How many people a period of `days` would mask now (console.subjects.manage). Nobody is named. */
export const countLeavers = (tenantId: string, days: number): Promise<LeaversToMask> =>
  requestJson<LeaversToMask>(
    "GET",
    `/admin/people/leavers?tenant_id=${encodeURIComponent(tenantId)}&archived_kept_days=${days}`,
  );
