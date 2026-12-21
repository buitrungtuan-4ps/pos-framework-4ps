// HTTPS on the store LAN, as the console reads it (ADR-0281 decisions 3 and 5): the deployment's
// store-LAN root by fingerprint, and each store's `store_lan_tls` mode, its intermediate's expiry and
// how many of its devices still use HTTP.

import { requestJson } from "./client";

/** A `store_lan_tls` mode, as the server names it. An unknown token reads as `OFF`. */
export type StoreLanTlsMode =
    | "STORE_LAN_TLS_MODE_UNSPECIFIED"
    | "STORE_LAN_TLS_MODE_OFF"
    | "STORE_LAN_TLS_MODE_OFFERED"
    | "STORE_LAN_TLS_MODE_REQUIRED";

/** The deployment's store-LAN root, by fingerprint only. */
export interface StoreLanRoot {
    /** 8 groups of 4 hex digits: what a person compares with the till. */
    fingerprint: string;
    /** All 32 bytes, colon hex: for MDM and pinning. */
    fingerprint_sha256: string;
    created_time: number;
    not_after_time: number;
}

/** One store's standing. */
export interface StoreLanTlsStore {
    store_id: string;
    mode: StoreLanTlsMode;
    intermediate_expiry_time: number | null;
    http_device_count: number;
    https_device_count: number;
    /** `null` until the store server has reported its device counts. */
    device_counts_reported_time: number | null;
}

/** `GET /admin/store-lan-tls`. */
export interface StoreLanTlsView {
    root: StoreLanRoot | null;
    stores: StoreLanTlsStore[];
}

/** Reads the root and every store's standing. */
export const readStoreLanTls = (tenantId: string): Promise<StoreLanTlsView> =>
    requestJson<StoreLanTlsView>(
        "GET",
        `/admin/store-lan-tls?tenant_id=${encodeURIComponent(tenantId)}`,
    );
