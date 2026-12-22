// A partner's API key: issued with who holds it and the networks it may be used from, and rotated
// with an overlap (ADR-0287). Typed from the generated OpenAPI schema (ADR-0177) rather than by hand.

import { requestJson } from "./client";
import type { components } from "./generated/admin";

type CreateApiKeyResponse = components["schemas"]["CreateApiKeyResponse"];
/** The replacement, shown once, and when the old key stops. */
export type RotateApiKeyResponse = components["schemas"]["RotateApiKeyResponse"];

/** What a new key is: its scopes, its store or `""` for chain-wide, its partner and its networks. */
export type NewPartnerKey = {
  scopes: string[];
  storeId: string;
  label: string;
  allowedNetworks: string[];
};

/** `POST /admin/api-keys` with the partner and networks. The token in the answer is shown once. */
export const createPartnerKey = (tenantId: string, key: NewPartnerKey) =>
  requestJson<CreateApiKeyResponse>("POST", "/admin/api-keys", {
    tenant_id: tenantId,
    scopes: key.scopes,
    ...(key.storeId === "" ? {} : { store_id: key.storeId }),
    label: key.label,
    allowed_networks: key.allowedNetworks,
  });

/** `POST /admin/api-keys/{id}/rotate`: the old key keeps working for `overlapHours`. */
export const rotateApiKey = (id: string, overlapHours: number) =>
  requestJson<RotateApiKeyResponse>("POST", `/admin/api-keys/${encodeURIComponent(id)}/rotate`, {
    overlap_hours: overlapHours,
  });
