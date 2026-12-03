// "Mở cửa hàng" (ADR-0262 decision 5, UX Phase 2): what the chosen store still lacks before it can
// sell, step by step in the order they must be done, each ✓ or ✗ with a link to the screen it is
// done on. Read-only: it reads what the store runs (its published nodes and its devices) and writes
// nothing; a step whose prerequisite is ✗ says what must come first.

import { For, Show } from "solid-js";

import { api } from "../api/client";
import { Banner, Card, PageHeader } from "../components/ui";
import { t } from "../i18n";
import { readiness } from "../lib/open-store";
import { createAdminResource, failureOf } from "../lib/resource";
import { RequireContext } from "../lib/scoped";
import { screenHref } from "../state/screens";
import { storeId, storeName, tenantId } from "../state/session";

export function OpenStore() {
  const facts = createAdminResource(
    async (tenant, store) => {
      const [nodes, devices] = await Promise.all([
        api.configNodes(tenant, store),
        api.listDevices(tenant, store),
      ]);
      return {
        published: new Set(nodes.nodes.map((row) => row.node)),
        devices: devices.filter((device) => device.status !== "archived").length,
      };
    },
    { scope: "store" },
  );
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
        <Show when={steps().length > 0}>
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
                      href={screenHref(state.step.screen, tenantId(), storeId())}
                      class="font-medium text-accent underline"
                    >
                      {index() + 1}. {t(state.step.key)}
                    </a>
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
