// "Dành cho kỹ thuật viên" (UX Phase 2): what a technician needs to install the chosen store's
// server — a key scoped to the store, issued once, and the setup files built around it. It was
// steps 2 and 3 of the new-store wizard; HQ's wizard now asks only for the store's name, brand and
// country, and links here at its end.
//
// After the key is issued, the key and the files are on one screen: the key is shown once, above
// the files that already carry it, so the installer the operator downloads has the key in it.

import { createSignal, For, Show } from "solid-js";

import { api } from "../api/client";
import type { CreateApiKeyResponse, Store } from "../api/schemas";
import { Banner, Button, Card, CheckboxField, PageHeader } from "../components/ui";
import { WizardFiles } from "../components/WizardFiles";
import { type MessageKey, t } from "../i18n";
import { apiMessage } from "../lib/errors";
import { createAdminResource, failureOf } from "../lib/resource";
import { RequireContext } from "../lib/scoped";
import { storeId, tenantId } from "../state/session";
import { chainStores } from "../lib/registry";

const SCOPES: readonly { wire: string; key: MessageKey }[] = [
  { wire: "read_config", key: "scope.read_config" },
  { wire: "relay_orders", key: "scope.relay_orders" },
  { wire: "publish_events", key: "scope.publish_events" },
  { wire: "place_orders", key: "scope.place_orders" },
  { wire: "read_rollups", key: "scope.read_rollups" },
  { wire: "manage_devices", key: "scope.manage_devices" },
];

export function StoreTechnician() {
  const store = createAdminResource(
    async (tenant, chosen) => (await chainStores(api, tenant)).find((row) => row.store_id === chosen) ?? null,
    { scope: "store" },
  );
  return (
    <div>
      <PageHeader title={t("nav.storeTechnician")} description={t("technician.description")} />
      <RequireContext need="store">
        <Show when={failureOf(store)}>{(message) => <Banner tone="danger" message={message()} />}</Show>
        <Show when={store.value()}>{(found) => <KeyAndFiles store={found()} />}</Show>
      </RequireContext>
    </div>
  );
}

function KeyAndFiles(props: { store: Store }) {
  const [scopes, setScopes] = createSignal<string[]>(["read_config", "relay_orders", "place_orders"]);
  const [issued, setIssued] = createSignal<CreateApiKeyResponse | null>(null);
  const [skipped, setSkipped] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const toggle = (wire: string) =>
    setScopes((current) => (current.includes(wire) ? current.filter((s) => s !== wire) : [...current, wire]));

  const issueKey = async () => {
    if (scopes().length === 0) {
      setError(t("wizard.scopesRequired"));
      return;
    }
    setError("");
    setBusy(true);
    try {
      // Bound to this store: the store sync routes refuse a key that names another store or none.
      setIssued(await api.createApiKey(tenantId(), scopes(), storeId()));
    } catch (caught) {
      setError(apiMessage(caught));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div class="flex flex-col gap-6">
      <Show when={error()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
      <Card title={t("wizard.step2")}>
        <div class="flex flex-col gap-4">
          <p class="text-sm text-ink-muted">{t("wizard.step2Hint")}</p>
          <Show
            when={issued()}
            fallback={
              <Show when={!skipped()}>
                <fieldset class="flex flex-col gap-2">
                  <legend class="mb-1 text-sm font-medium text-ink">{t("wizard.scopes")}</legend>
                  <For each={SCOPES}>
                    {(scope) => (
                      <CheckboxField
                        label={t(scope.key)}
                        checked={scopes().includes(scope.wire)}
                        onChange={() => toggle(scope.wire)}
                      />
                    )}
                  </For>
                </fieldset>
                <div class="flex flex-wrap gap-2">
                  <Button data-step="issueKey" disabled={busy()} onClick={() => void issueKey()}>
                    {t("wizard.issueKey")}
                  </Button>
                  <Button variant="ghost" onClick={() => setSkipped(true)}>
                    {t("wizard.skipKey")}
                  </Button>
                </div>
                <p class="text-sm text-ink-muted">{t("wizard.skipKeyHint")}</p>
              </Show>
            }
          >
            {(key) => (
              <>
                <Banner tone="ok" message={t("technician.keyOnce")} />
                <div class="break-all rounded-token border border-line bg-surface-raised p-3 font-mono text-sm text-ink">
                  {key().token}
                </div>
              </>
            )}
          </Show>
        </div>
      </Card>
      <Show when={issued() !== null || skipped()}>
        <Card title={t("wizard.step3")}>
          <WizardFiles store={props.store} keyToken={issued()?.token ?? null} />
        </Card>
      </Show>
    </div>
  );
}
