// The store hub's integrations card (ADR-0270, ux-global #14): how many of the connections that
// serve this store work, "Tích hợp: 4/5 hoạt động tốt", and the first problem in words, linking to
// the Integrations screen. A broken e-invoice or delivery connection shows here, not at the till.
//
// A connection serves the store when it is the tenant's, the store's own, or its brand's, the same
// rule the cloud resolves a store's `integrations` node by (ADR-0153 decision 5). A switched-off
// connection is not counted.

import { createSignal } from "solid-js";

import { api } from "../../api/client";
import { integrationHealth } from "../../api/integration-health";
import type { Connection, ConnectionHealth } from "../../api/schemas";
import { t } from "../../i18n";
import { LOADING, type Panel, panelOf } from "../../lib/panel";
import { onScopedContext } from "../../lib/scoped";
import { healthCount, reasonWords } from "../integrations/health";
import { HubCard } from "./HubCard";
import { chainStores } from "../../lib/registry";

/** Whether `connection` serves `store` of `brand`. */
export function serves(connection: Connection, store: string, brand: string | null): boolean {
  switch (connection.scope_level) {
    case "CONNECTION_SCOPE_STORE":
      return connection.scope_id === store;
    case "CONNECTION_SCOPE_BRAND":
      return brand !== null && connection.scope_id === brand;
    default:
      return true;
  }
}

/** The health of the connections that serve `store`. */
async function storeHealth(tenant: string, store: string): Promise<ConnectionHealth[]> {
  const [health, connections, stores] = await Promise.all([
    integrationHealth(tenant),
    api.listConnections(tenant),
    chainStores(api, tenant),
  ]);
  const brand = stores.find((row) => row.store_id === store)?.brand_id ?? null;
  const serving = new Set(
    connections.filter((row) => serves(row, store, brand)).map((row) => row.connection_id),
  );
  return health.filter((row) => serving.has(row.connection_id));
}

export function IntegrationsCard() {
  const [panel, setPanel] = createSignal<Panel<ConnectionHealth[]>>(LOADING);
  onScopedContext("store", (tenant, store) => {
    setPanel(LOADING);
    void panelOf(storeHealth(tenant, store), setPanel);
  });
  return (
    <HubCard
      title={t("hub.integrations")}
      panel={panel()}
      link="integrations"
      linkLabel={t("hub.integrationsLink")}
      data-outcome="store-integrations"
    >
      {(rows) => {
        const { ok, of } = healthCount(rows);
        const failing = rows.find((row) => row.status === "INTEGRATION_HEALTH_ERROR");
        return {
          headline: of === 0 ? "—" : `${ok}/${of}`,
          tone: failing !== undefined ? "attention" : ok === of && of > 0 ? "ok" : "plain",
          support:
            of === 0
              ? t("hub.integrationsNone")
              : failing !== undefined
                ? reasonWords(failing.reason)
                : t("hub.integrationsCount", { ok, of }),
        };
      }}
    </HubCard>
  );
}
