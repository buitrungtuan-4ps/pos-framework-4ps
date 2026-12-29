// "Mở cửa hàng" (ADR-0262 decision 5, UX Phase 2): what the chosen store still lacks before it can
// sell, step by step in the order they must be done, each ✓ or ✗ with a link to the screen it is
// done on. Read-only: it reads what the store runs (its published nodes and its devices) and writes
// nothing; a step whose prerequisite is ✗ says what must come first. "Nhân sự" reads the store's
// permissions readiness and "Hóa đơn điện tử" its symbol and issue moment (ADR-0266 decision 5).

import { For, Show } from "solid-js";

import { api } from "../api/client";
import { Banner, Card, PageHeader } from "../components/ui";
import { t } from "../i18n";
import { readiness, type StoreFacts, symbolNeeded } from "../lib/open-store";
import { Waiting } from "../components/Region";
import { createAdminResource, failureOf } from "../lib/resource";
import { RequireContext } from "../lib/scoped";
import { placeHref } from "../lib/node-groups";
import { storeId, storeName, tenantId } from "../state/session";
import { readInvoicing } from "./EInvoices";

/** Whether an active person holds an active role at the store; `undefined` when it cannot be read. */
async function roleHeld(tenant: string, store: string): Promise<boolean | undefined> {
  try {
    const read = await api.permissionsReadiness(tenant, store);
    return read.roles.some((role) => role.people > 0);
  } catch {
    return undefined;
  }
}

/** Whether the store needs a symbol and has one; `undefined` when it cannot be read. */
async function invoicing(tenant: string, store: string): Promise<StoreFacts["invoicing"]> {
  try {
    const [effective, countries] = await Promise.all([api.effectiveConfig(tenant, store), api.listCountries()]);
    const published = readInvoicing(effective);
    const seeded = (code: string) => {
      const value = countries
        .find((country) => country.code === code)
        ?.setting_defaults.find((row) => row.setting_key === "einvoice.issue_moment")?.value;
      return typeof value === "string" ? value : null;
    };
    return {
      needsSymbol: symbolNeeded(published.issueMoment, published.country, seeded),
      symbol: published.symbol !== null,
    };
  } catch {
    return undefined;
  }
}

/** What the store runs, as the checklist reads it. */
async function storeFacts(tenant: string, store: string): Promise<StoreFacts> {
  const [nodes, devices, held, invoiced] = await Promise.all([
    api.configNodes(tenant, store),
    api.listDevices(tenant, store),
    roleHeld(tenant, store),
    invoicing(tenant, store),
  ]);
  return {
    published: new Set(nodes.nodes.map((row) => row.node)),
    devices: devices.filter((device) => device.status !== "archived").length,
    ...(held === undefined ? {} : { roleHeld: held }),
    ...(invoiced === undefined ? {} : { invoicing: invoiced }),
  };
}

export function OpenStore() {
  const facts = createAdminResource(storeFacts, { scope: "store" });
  const steps = () => {
    const read = facts.value();
    return read === null ? [] : readiness(read);
  };
  const doneCount = () => steps().filter((state) => state.done).length;
  return (
    <div>
      <PageHeader title={t("nav.openStore")} description={t("openStore.description")} />
      <RequireContext need="store">
        <Show when={failureOf(facts)}>{(message) => <Banner tone="danger" message={message()} />}</Show>
        <Show when={steps().length > 0} fallback={<Waiting of={facts} rows={8} />}>
          <Card title={t("openStore.ready", { store: storeName(), done: doneCount(), total: steps().length })}>
            <ol class="flex flex-col gap-2" data-testid="open-store">
              <For each={steps()}>
                {(state, index) => (
                  <li
                    data-step-done={state.done ? "" : undefined}
                    class="flex flex-wrap items-baseline gap-x-3 gap-y-1 rounded-token border border-line p-3"
                  >
                    <span
                      aria-label={state.done ? t("openStore.done") : t("openStore.todo")}
                      class={`w-5 shrink-0 text-center font-semibold ${state.done ? "text-ok" : "text-danger"}`}
                    >
                      {state.done ? "✓" : "✗"}
                    </span>
                    <a
                      href={placeHref(state.step, tenantId(), storeId())}
                      class="font-medium text-accent underline"
                    >
                      {index() + 1}. {t(state.step.key)}
                    </a>
                    <Show when={state.notApplicable}>
                      <span class="text-sm text-ink-muted">{t("openStore.notApplicable")}</span>
                    </Show>
                    <Show when={!state.done && state.waitsFor.length > 0}>
                      <span class="text-sm text-ink-muted">
                        {t("openStore.waitsFor", {
                          steps: state.waitsFor.map((earlier) => t(earlier.key)).join(", "),
                        })}
                      </span>
                    </Show>
                  </li>
                )}
              </For>
            </ol>
            <p class="mt-3 text-sm text-ink-muted">{t("openStore.hint")}</p>
          </Card>
        </Show>
      </RequireContext>
    </div>
  );
}
