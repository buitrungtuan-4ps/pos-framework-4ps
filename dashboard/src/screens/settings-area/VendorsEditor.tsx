// The "Delivery app policies" group's editor (step 4.3; ADR-0331 decision 8): one policy per
// delivery marketplace (name, availability, prep minutes, enabled), saved as the store's draft of
// `vendors` with `publish: false`. It opens on the draft where there is one, else on what the store
// runs. A node holding ADR-0215's delivery connections instead of policies is Integrations' to edit,
// so the editor says so and saves nothing over it.

import { createEffect, createSignal, For, Show } from "solid-js";

import { api } from "../../api/client";
import { saveNodeDraft } from "../../api/config-drafts";
import type { ConfigDraft, VendorPolicy } from "../../api/schemas";
import { toast } from "../../components/Toast";
import { Banner, Button, Card, CheckboxField, SelectField, TextField } from "../../components/ui";
import { t } from "../../i18n";
import { apiMessage } from "../../lib/errors";
import { draftOf } from "../../lib/node-groups";
import { createAdminResource } from "../../lib/resource";
import { AVAILABILITY_LABEL, newVendorPolicy, policiesIn, VENDOR_AVAILABILITIES, vendorPoliciesBody } from "../../lib/vendors";
import { storeId, storeName, tenantId } from "../../state/session";

export function VendorsEditor(props: { drafts: readonly ConfigDraft[]; onSaved: () => void }) {
  const read = createAdminResource((tenant, store) => api.readVendorPolicies(tenant, store).catch(() => null));
  const [vendors, setVendors] = createSignal<VendorPolicy[]>([]);
  const [integrations, setIntegrations] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [failure, setFailure] = createSignal("");
  createEffect(() => {
    const found = policiesIn(draftOf(props.drafts, "vendors")?.body) ?? policiesIn(read.value());
    setIntegrations(found === "integrations");
    setVendors(Array.isArray(found) ? found.map((policy) => ({ ...policy })) : []);
  });
  const update = (index: number, patch: Partial<VendorPolicy>) =>
    setVendors((prev) => prev.map((policy, at) => (at === index ? { ...policy, ...patch } : policy)));
  const save = async () => {
    setFailure("");
    const policies = vendorPoliciesBody(vendors());
    if (typeof policies === "string") {
      setFailure(t(policies));
      return;
    }
    setBusy(true);
    try {
      await saveNodeDraft(tenantId(), storeId(), "vendors", { policies });
      toast.ok(t("settings.nodes.saved", { store: storeName() }));
      props.onSaved();
    } catch (caught) {
      setFailure(apiMessage(caught));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div data-node-editor="vendors">
      <Card
        title={t("channels.vendorsTitle")}
        actions={
          <Button variant="secondary" disabled={busy() || integrations()} onClick={() => setVendors((prev) => [...prev, newVendorPolicy()])}>
            {t("channels.vendorAdd")}
          </Button>
        }
      >
        <div class="flex flex-col gap-3">
          <p class="text-sm text-ink-muted">{t("channels.vendorsHint")}</p>
          <Show when={integrations()}>
            <Banner tone="danger" message={t("channels.vendorsFromIntegrations")} />
          </Show>
          <Show when={failure()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
          <Show when={vendors().length > 0} fallback={<p class="text-sm text-ink-muted">{t("channels.vendorsEmpty")}</p>}>
            <For each={vendors()}>
              {(policy, index) => (
                <div class="flex flex-wrap items-end gap-2 rounded-token border border-line bg-surface-raised p-3" data-vendor-row>
                  <TextField label={t("channels.vendorName")} value={policy.vendor} onInput={(vendor) => update(index(), { vendor })} />
                  <SelectField
                    label={t("channels.vendorAvailability")}
                    value={policy.availability ?? ""}
                    options={VENDOR_AVAILABILITIES.map((value) => ({ value, label: t(AVAILABILITY_LABEL[value]) }))}
                    onChange={(availability) => update(index(), { availability })}
                  />
                  <TextField
                    label={t("channels.vendorPrepMinutes")}
                    type="number"
                    value={String(policy.prep_minutes)}
                    onInput={(value) => update(index(), { prep_minutes: Number(value) })}
                  />
                  <CheckboxField label={t("channels.vendorEnabled")} checked={policy.enabled ?? false} onChange={(enabled) => update(index(), { enabled })} />
                  <Button variant="secondary" disabled={busy()} onClick={() => setVendors((prev) => prev.filter((_, at) => at !== index()))}>
                    {t("channels.vendorRemove")}
                  </Button>
                </div>
              )}
            </For>
          </Show>
          <Button class="self-start" disabled={busy() || integrations()} onClick={() => void save()} data-step="saveDraft-vendors">
            {t("settings.nodes.saveDraft")}
          </Button>
        </div>
      </Card>
    </div>
  );
}
