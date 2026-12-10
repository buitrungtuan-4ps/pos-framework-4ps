// Moving a store to checking each person's own permissions, and pausing it (ADR-0272): the only
// writes of `permissions.enforced`, which `PUT /admin/settings` refuses. The first is refused with
// `PERMISSIONS_NOT_READY` until the store's readiness read is ready. Their own module, so
// `client.ts` stays inside its size baseline.

import { requestJson } from "./client";

/** "Bật kiểm tra quyền từng người": the store checks each person's permissions from now on. */
export const enforcePermissions = (tenantId: string, storeId: string): Promise<unknown> =>
  requestJson<unknown>(
    "POST",
    `/admin/stores/${encodeURIComponent(storeId)}/permissions/enforce`,
    { tenant_id: tenantId },
  );

/** "Tạm dừng kiểm tra quyền": the recorded way back for a store that turned out not ready. */
export const pausePermissions = (tenantId: string, storeId: string): Promise<unknown> =>
  requestJson<unknown>(
    "POST",
    `/admin/stores/${encodeURIComponent(storeId)}/permissions/pause`,
    { tenant_id: tenantId },
  );
