// How a tenant's grants combine at a store (ADR-0296): read the rule, preview who would hold less
// under the other one, and switch, naming the preview it was decided on. Typed from the generated
// OpenAPI schema (ADR-0177); its own module, so `client.ts` stays inside its size baseline.

import { requestJson } from "./client";
import type { components } from "./generated/admin";

/** What the tenant runs. */
export type GrantResolutionView = components["schemas"]["GrantResolutionView"];
/** Everyone who would lose something under the previewed rule, and the digest a switch names. */
export type GrantResolutionPreview = components["schemas"]["GrantResolutionPreview"];
/** One person at one store who would hold less. */
export type GrantResolutionLoss = components["schemas"]["GrantResolutionLoss"];
/** What a switch answers: the rule now, and how each open store was published. */
export type GrantResolutionSet = components["schemas"]["GrantResolutionSet"];

export const UNION = "GRANT_RESOLUTION_UNION";
export const MOST_SPECIFIC = "GRANT_RESOLUTION_MOST_SPECIFIC";

const tenantQuery = (tenantId: string) => `tenant_id=${encodeURIComponent(tenantId)}`;

/** The tenant's rule (`console.people.read`): UNION until it switches. */
export const grantResolution = (tenantId: string): Promise<GrantResolutionView> =>
  requestJson<GrantResolutionView>("GET", `/admin/people/grant-resolution?${tenantQuery(tenantId)}`);

/** Every open store's roster compiled under `target`, and who would lose what (`console.people.read`). */
export const previewGrantResolution = (tenantId: string, target: string): Promise<GrantResolutionPreview> =>
  requestJson<GrantResolutionPreview>(
    "GET",
    `/admin/people/grant-resolution/preview?${tenantQuery(tenantId)}&grant_resolution=${encodeURIComponent(target)}`,
  );

/**
 * Switches to `target` (`console.people.manage`). `previewDigest` is the preview of that rule read
 * just before; one that no longer matches the tenant's people is refused `409 PREVIEW_STALE`.
 */
export const setGrantResolution = (tenantId: string, target: string, previewDigest: string): Promise<GrantResolutionSet> =>
  requestJson<GrantResolutionSet>("PUT", "/admin/people/grant-resolution", {
    tenant_id: tenantId,
    grant_resolution: target,
    preview_digest: previewDigest,
  });
