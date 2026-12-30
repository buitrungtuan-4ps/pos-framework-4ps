// QR ordering's one switch (ADR-0160 decision 5), in the Settings area's QR ordering group since step
// 4.9, above the limits it governs. It is the capability flag `qr_ordering_enabled`: the cloud's guest
// intake and the edge read it, and the cloud makes `qr.enabled` and the QR sales channel follow it
// whenever it is published. The capability form leaves it out (`lib/capability-form.ts`), so a
// preset cannot switch QR ordering off.
//
// It is saved into the store's draft of `capabilities`, the one the Features group writes, by merging
// it into the flags that draft holds (`lib/capability-draft.ts`), so neither editor overwrites the
// other's switches. The group shows that draft beside the QR limits' one, and its Apply applies every
// switch saved there, which the card says.
//
// It opens on the draft's switch where the draft names it, else on what the store runs (off where
// the store's document does not set it, whatever `qr.enabled` says), and stays shut until that read
// lands, or for good if it fails: a switch seeded from nothing would save "off".

import { Show } from "solid-js";

import { api } from "../../api/client";
import { QR_ORDERING_SWITCH } from "../../api/types";
import { Banner, Card, SwitchField } from "../../components/ui";
import { t } from "../../i18n";
import { draftFlags, saveCapabilityFlags } from "../../lib/capability-draft";
import { draftOf } from "../../lib/node-groups";
import { qrPriced, qrSwitchOf } from "../../lib/qr-guardrails";
import { storeId, tenantId } from "../../state/session";
import { createDraftEditor, type DraftEditorProps, DraftRefusals, SaveDraft } from "./draft-editor";

export function QrSwitchEditor(props: DraftEditorProps) {
  const editor = createDraftEditor(props, (tenant, store) => api.effectiveConfig(tenant, store));
  const { loading } = editor;
  const form = editor.form(
    () => draftFlags(draftOf(props.drafts, "capabilities"))?.[QR_ORDERING_SWITCH] ?? qrSwitchOf(editor.value() ?? null),
  );
  const saveQrSwitch = () =>
    editor.save(form, () => saveCapabilityFlags(tenantId(), storeId(), { [QR_ORDERING_SWITCH]: form.value() }));
  return (
    <div data-node-editor="qr-switch">
      <Card title={t("channels.qrSwitchTitle")}>
        <div class="flex flex-col gap-3">
          <p class="text-sm text-ink-muted">{t("channels.qrSwitchHint")}</p>
          <p class="text-sm text-ink-muted">{t("settings.nodes.qrSwitchDraft")}</p>
          <DraftRefusals of={editor} unread="channels.readFailed" />
          <SwitchField
            label={t("channels.qrSwitch")}
            checked={form.value()}
            onChange={form.set}
            onLabel={t("channels.qrSwitchOn")}
            offLabel={t("channels.qrSwitchOff")}
            disabled={editor.locked()}
          />
          <Show when={form.value() && !loading() && !qrPriced(editor.value() ?? null)}>
            <Banner tone="danger" message={t("channels.qrNoPrices")} />
          </Show>
          <SaveDraft of={editor} onSave={saveQrSwitch} step="saveQrSwitch" />
        </div>
      </Card>
    </div>
  );
}
