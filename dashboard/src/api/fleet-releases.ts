// The release each store of a chain last reported (`GET /admin/fleet/releases`), and nothing else of the
// fleet: what a screen asks a whole chain to say which stores are too old for a setting.

import { requestJson } from "./client";
import type { FleetReleases } from "./schemas";

/** Each release some store runs, with the stores that run it. A store that reported none is under none. */
export const fleetReleases = (tenantId: string): Promise<FleetReleases> =>
  requestJson<FleetReleases>("GET", `/admin/fleet/releases?tenant_id=${encodeURIComponent(tenantId)}`);
