// HTTPS on the store LAN, as the console reads it (ADR-0281 decisions 3 and 5): the deployment's
// store-LAN root by fingerprint, and each store's `store_lan_tls` mode, its intermediate's expiry and
// how many of its devices still use HTTP. Typed from the generated OpenAPI schema (ADR-0177).

import { requestJson } from "./client";
import type { components } from "./generated/admin";

/** A `store_lan_tls` mode, as the server names it. An unknown token reads as `OFF`. */
export type StoreLanTlsMode =
    | "STORE_LAN_TLS_MODE_UNSPECIFIED"
    | "STORE_LAN_TLS_MODE_OFF"
    | "STORE_LAN_TLS_MODE_OFFERED"
    | "STORE_LAN_TLS_MODE_REQUIRED";

/** `GET /admin/store-lan-tls`: the root (or `null`) and every store's standing. */
export type StoreLanTlsView = components["schemas"]["StoreLanTlsView"];
/** The deployment's store-LAN root, by fingerprint only. */
export type StoreLanRoot = components["schemas"]["StoreLanRootView"];
/** One store's standing; `device_counts_reported_time` is `null` until its server reports. */
export type StoreLanTlsStore = components["schemas"]["StoreLanTlsStoreView"];

/** Reads the root and every store's standing. */
export const readStoreLanTls = (tenantId: string): Promise<StoreLanTlsView> =>
    requestJson<StoreLanTlsView>(
        "GET",
        `/admin/store-lan-tls?tenant_id=${encodeURIComponent(tenantId)}`,
    );
