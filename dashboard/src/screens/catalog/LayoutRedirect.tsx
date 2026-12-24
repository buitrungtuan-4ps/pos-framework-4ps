// The old Bố cục address (`/layout`) opens the Màn hình bán tab inside Thực đơn (UX Phase 5,
// ux-hq #14), so a bookmark, a "Cũng ở đây" link or a palette entry still lands on the layout.

import { Navigate } from "@solidjs/router";

import { screenHref } from "../../state/screens";
import { storeId, tenantId } from "../../state/session";

/** The query parameter naming the Thực đơn tab to open. */
export const CATALOG_TAB_PARAM = "tab";

/** The Thực đơn screen with its Màn hình bán tab open. */
export function layoutTabHref(tenant: string, store: string): string {
  const base = screenHref("catalog", tenant, store);
  return `${base}${base.includes("?") ? "&" : "?"}${CATALOG_TAB_PARAM}=layout`;
}

export function LayoutRedirect() {
  return <Navigate href={layoutTabHref(tenantId(), storeId())} />;
}
