// Whether each integration connection works (ADR-0270): its status, newest run and short log, and
// one test. Typed from the generated OpenAPI schema (ADR-0177); its own module, as `einvoices.ts`
// is, so `client.ts` stays inside its size baseline.

import { requestJson } from "./client";
import type { ConnectionHealth, IntegrationRun } from "./schemas";

const tenantQuery = (tenantId: string) => `tenant_id=${encodeURIComponent(tenantId)}`;

/** Each of the tenant's connections' health, in id order. */
export const integrationHealth = (tenantId: string): Promise<ConnectionHealth[]> =>
  requestJson<ConnectionHealth[]>("GET", `/admin/integrations/health?${tenantQuery(tenantId)}`);

/** Tests one connection ("Thử kết nối") and answers the run the cloud recorded. */
export const testConnection = (tenantId: string, id: string): Promise<IntegrationRun> =>
  requestJson<IntegrationRun>(
    "POST",
    `/admin/integrations/connections/${encodeURIComponent(id)}/test?${tenantQuery(tenantId)}`,
  );
