// The store's day on its hub: the activity and the revenue its cards read, at first and again whenever the
// store's reports change (ADR-0385), so that a sale shows without a reload.

import { type Accessor, createSignal } from "solid-js";

import { api } from "../../api/client";
import type { DailyRevenue, DailyRollup } from "../../api/schemas";
import { followReports } from "../../lib/follow-reports";
import { LOADING, type Panel, panelOf } from "../../lib/panel";
import { onScopedContext } from "../../lib/scoped";
import { storeId, tenantId } from "../../state/session";

export type StoreDay = {
  readonly activity: Accessor<Panel<DailyRollup[]>>;
  readonly revenue: Accessor<Panel<DailyRevenue[]>>;
};

/** The last `activityDays` of activity, and the newest day's revenue for a role that may read money. */
export function createStoreDay(activityDays: number, mayReadRevenue: () => boolean): StoreDay {
  const [activity, setActivity] = createSignal<Panel<DailyRollup[]>>(LOADING);
  const [revenue, setRevenue] = createSignal<Panel<DailyRevenue[]>>(LOADING);
  const read = async (tenant: string, store: string) => {
    // An answer for a store no longer in context is dropped.
    const here = () => tenant === tenantId() && store === storeId();
    await Promise.all([
      panelOf(api.dailyRollups(tenant, store, { limit: activityDays }), (panel) => here() && setActivity(panel)),
      mayReadRevenue()
        ? panelOf(api.dailyRevenue(tenant, store, { limit: 1 }), (panel) => here() && setRevenue(panel))
        : undefined,
    ]);
  };
  onScopedContext("store", (tenant, store) => {
    setActivity(LOADING);
    setRevenue(LOADING);
    void read(tenant, store);
  });
  followReports("store", () => read(tenantId(), storeId()));
  return { activity, revenue };
}
