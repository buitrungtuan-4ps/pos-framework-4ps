// The "Delivery app policies" group's editor (step 4.3; ADR-0331 decision 8): one policy per
// delivery marketplace (name, availability, prep minutes, enabled), saved as the store's draft of
// `vendors` with `publish: false`. It opens on the draft where there is one, else on what the store
// runs. A node holding ADR-0215's delivery connections instead of policies is Integrations' to edit,
// so the editor says so and saves nothing over it.
//
// It reads what the store runs for the store in context and is read-only until that read has
// landed; once someone has changed a policy, a later read (a drafts re-read) does not seed over it
// until it is saved or the store changes (`lib/seeded-form.ts`).

import { createSignal, For, Show } from "solid-js";

import { api } from "../../api/client";
import { saveNodeDraft } from "../../api/config-drafts";
import type { ConfigDraft, VendorPolicy } from "../../api/schemas";
import { toast } from "../../components/Toast";
import { Banner, Button, Card, CheckboxField, SelectField, TextField } from "../../components/ui";
import { t } from "../../i18n";
import { apiMessage } from "../../lib/errors";
import { draftOf } from "../../lib/node-groups";
import { createAdminResource } from "../../lib/resource";
import { createSeededForm } from "../../lib/seeded-form";
import { AVAILABILITY_LABEL, newVendorPolicy, policiesIn, VENDOR_AVAILABILITIES, vendorPoliciesBody } from "../../lib/vendors";
import { storeId, storeName, tenantId } from "../../state/session";

export function VendorsEditor(props: { drafts: readonly ConfigDraft[]; onSaved: () => void }) {
  // A store with no policies reads `null`. A read that fails fails the resource, and the form stays shut.
  const read = createAdminResource((tenant, store) => api.readVendorPolicies(tenant, store), { scope: "store" });
  const [busy, setBusy] = createSignal(false);
  const [failure, setFailure] = createSignal("");
  // Read-only until what the store runs is known, and for good when it could not be read: a form
  // seeded from nothing would save "no restriction" over what the store runs.
  const unread = () => read.state().state === "failed";
  const loading = () => read.state().state !== "ready" || read.loading();
  const found = () => policiesIn(draftOf(props.drafts, "vendors")?.body) ?? policiesIn(read.value());
  // Whose node it is follows the reads; only the policies are the person's to edit.
  const integrations = () => found() === "integrations";
  const form = createSeededForm<readonly VendorPolicy[]>(() => {
    const policies = found();
    return Array.isArray(policies) ? policies.map((policy) => ({ ...policy })) : [];
  }, () => !loading());
  const vendors = form.value;
  const update = (index: number, patch: Partial<VendorPolicy>) =>
    form.set(vendors().map((policy, at) => (at === index ? { ...policy, ...patch } : policy)));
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
      // Saved: the drafts re-read that follows seeds the form with what was just saved.
      form.saved();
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
          <Button variant="secondary" disabled={busy() || loading() || integrations()} onClick={() => form.set([...vendors(), newVendorPolicy()])}>
            {t("channels.vendorAdd")}
          </Button>
        }
      >
        <div class="flex flex-col gap-3">
          <p class="text-sm text-ink-muted">{t("channels.vendorsHint")}</p>
          <Show when={integrations()}>
            <Banner tone="danger" message={t("channels.vendorsFromIntegrations")} />
          </Show>
          <Show when={unread()}>
            <Banner tone="danger" message={t("settings.nodes.unread")} />
          </Show>
          <Show when={failure()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
          <Show when={vendors().length > 0} fallback={<p class="text-sm text-ink-muted">{t("channels.vendorsEmpty")}</p>}>
            <For each={vendors()}>
              {(policy, index) => (
                <div class="flex flex-wrap items-end gap-2 rounded-token border border-line bg-surface-raised p-3" data-vendor-row>
                  <TextField label={t("channels.vendorName")} value={policy.vendor} disabled={loading()} onInput={(vendor) => update(index(), { vendor })} />
                  <SelectField
                    label={t("channels.vendorAvailability")}
                    value={policy.availability ?? ""}
                    options={VENDOR_AVAILABILITIES.map((value) => ({ value, label: t(AVAILABILITY_LABEL[value]) }))}
                    disabled={loading()}
                    onChange={(availability) => update(index(), { availability })}
                  />
                  <TextField
                    label={t("channels.vendorPrepMinutes")}
                    type="number"
                    value={String(policy.prep_minutes)}
                    disabled={loading()}
                    onInput={(value) => update(index(), { prep_minutes: Number(value) })}
                  />
                  <CheckboxField label={t("channels.vendorEnabled")} checked={policy.enabled ?? false} disabled={loading()} onChange={(enabled) => update(index(), { enabled })} />
                  <Button variant="secondary" disabled={busy() || loading()} onClick={() => form.set(vendors().filter((_, at) => at !== index()))}>
                    {t("channels.vendorRemove")}
                  </Button>
                </div>
              )}
            </For>
          </Show>
          <Button class="self-start" disabled={busy() || loading() || integrations()} onClick={() => void save()} data-step="saveDraft-vendors">
            {t("settings.nodes.saveDraft")}
          </Button>
        </div>
      </Card>
    </div>
  );
}
