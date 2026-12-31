// Adding a printer by its address. It is created pending, like one a store proposed, and approving it
// says how it is attached and what it prints.

import { requestJson } from "./client";
import type { ProposeDeviceResponse } from "./schemas";

export const addPrinter = (
  tenantId: string,
  storeId: string,
  name: string,
  address: string,
): Promise<ProposeDeviceResponse> =>
  requestJson<ProposeDeviceResponse>("POST", "/admin/devices/printers", {
    tenant_id: tenantId,
    store_id: storeId,
    name,
    address,
  });
