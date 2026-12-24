// An employee's roles at a scope (ADR-0294 decision 2, ADR-0296): list, grant and revoke. Typed from
// the generated OpenAPI schema (ADR-0177); its own module, so `client.ts` stays inside its size
// baseline. Reading needs `console.people.read`, writing `console.people.manage`; the server checks.

import { requestJson } from "./client";
import type { components } from "./generated/admin";

/** One active grant, ids only (ADR-0070). */
export type Grant = components["schemas"]["Grant"];
/** What a grant's create answers: its id, and how each store it reached was published. */
export type GrantCreated = components["schemas"]["GrantCreated"];
/** What a revoke answers: how each store it reached was published again. */
export type GrantRevoked = components["schemas"]["StoresPublished_PermissionsPublishResult"];
/** A new grant's role and scope; the tenant and the employee are added by the call. */
export type NewGrant = Omit<components["schemas"]["CreateGrantRequest"], "tenant_id" | "employee_id">;

const tenantQuery = (tenantId: string) => `tenant_id=${encodeURIComponent(tenantId)}`;

/** `employeeId`'s active grants in `tenantId`. */
export const listGrants = (tenantId: string, employeeId: string): Promise<Grant[]> =>
  requestJson<Grant[]>(
    "GET",
    `/admin/grants?${tenantQuery(tenantId)}&employee_id=${encodeURIComponent(employeeId)}`,
  );

/** Grants a role at a scope, published at once to every open store it reaches. */
export const createGrant = (tenantId: string, employeeId: string, grant: NewGrant): Promise<GrantCreated> =>
  requestJson<GrantCreated>("POST", "/admin/grants", { tenant_id: tenantId, employee_id: employeeId, ...grant });

/** Revokes a grant; the stores it reached are published again. */
export const revokeGrant = (tenantId: string, grantId: string): Promise<GrantRevoked> =>
  requestJson<GrantRevoked>("DELETE", `/admin/grants/${encodeURIComponent(grantId)}?${tenantQuery(tenantId)}`);
