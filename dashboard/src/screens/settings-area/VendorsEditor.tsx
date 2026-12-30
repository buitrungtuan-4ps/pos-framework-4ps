// The "Delivery app policies" group's editor (step 4.3; ADR-0331 decision 8): one policy per
// delivery marketplace (name, availability, prep minutes, enabled), saved as the store's draft of
// `vendors` with `publish: false`. It opens on the draft where there is one, else on what the store
// runs. A node holding ADR-0215's delivery connections instead of policies is Integrations' to edit,
// so the editor says so and saves nothing over it.
//
// It reads what the store runs for the store in context and is read-only until that read has
// landed; once someone has changed a policy, a later read (a drafts re-read) does not seed over it
// until it is saved or the store changes (`lib/seeded-form.ts`).

import { For, Show } from "solid-js";

import { api } from "../../api/client";
import type { VendorPolicy } from "../../api/schemas";
import { Banner, Button, Card, CheckboxField, SelectField, TextField } from "../../components/ui";
import { t } from "../../i18n";
import { draftOf } from "../../lib/node-groups";
import { AVAILABILITY_LABEL, newVendorPolicy, policiesIn, VENDOR_AVAILABILITIES, vendorPoliciesBody } from "../../lib/vendors";
import { createDraftEditor, type DraftEditorProps, DraftRefusals, SaveDraft } from "./draft-editor";

export function VendorsEditor(props: DraftEditorProps) {
  // A store with no policies reads `null`.
  const editor = createDraftEditor(props, (tenant, store) => api.readVendorPolicies(tenant, store));
  const { loading } = editor;
  const found = () => policiesIn(draftOf(props.drafts, "vendors")?.body) ?? policiesIn(editor.value());
  // Whose node it is follows the reads; only the policies are the person's to edit.
  const integrations = () => found() === "integrations";
  const form = editor.form<readonly VendorPolicy[]>(() => {
    const policies = found();
    return Array.isArray(policies) ? policies.map((policy) => ({ ...policy })) : [];
  });
  const vendors = form.value;
  const update = (index: number, patch: Partial<VendorPolicy>) =>
    form.set(vendors().map((policy, at) => (at === index ? { ...policy, ...patch } : policy)));
  const save = () => {
    const policies = vendorPoliciesBody(vendors());
    return editor.saveNode(form, "vendors", typeof policies === "string" ? policies : { policies });
  };
  return (
    <div data-node-editor="vendors">
      <Card
        title={t("channels.vendorsTitle")}
        actions={
          <Button variant="secondary" disabled={editor.locked() || integrations()} onClick={() => form.set([...vendors(), newVendorPolicy()])}>
            {t("channels.vendorAdd")}
          </Button>
        }
      >
        <div class="flex flex-col gap-3">
          <p class="text-sm text-ink-muted">{t("channels.vendorsHint")}</p>
          <Show when={integrations()}>
            <Banner tone="danger" message={t("channels.vendorsFromIntegrations")} />
          </Show>
          <DraftRefusals of={editor} />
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
                  <Button variant="secondary" disabled={editor.locked()} onClick={() => form.set(vendors().filter((_, at) => at !== index()))}>
                    {t("channels.vendorRemove")}
                  </Button>
                </div>
              )}
            </For>
          </Show>
          <SaveDraft of={editor} onSave={save} step="saveDraft-vendors" disabled={integrations()} />
        </div>
      </Card>
    </div>
  );
}
