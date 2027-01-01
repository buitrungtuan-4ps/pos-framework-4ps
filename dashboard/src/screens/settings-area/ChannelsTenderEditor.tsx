// The "Sales channels and payment methods" group's editor (step 4.3; ADR-0331 decision 8): which
// channels the store sells through and which payment methods it accepts, saved as the store's
// drafts with `publish: false`. It opens on a draft where there is one, else on what the store runs,
// else on everything allowed, which is what a store that never published either node behaves like.
// The QR channel follows the QR ordering switch (ADR-0160 decision 5), so it is shown as that switch
// stands, saved or in force, and not offered. Ticked from the list instead, it read as on for a new
// store, while saving turned it off.
//
// It reads what the store runs for the store in context and is read-only until that read has
// landed. Each node is its own form (they are saved one at a time): once someone has changed one, a
// later read (a drafts re-read after saving the other) does not seed over it until it is saved or
// the store changes (`lib/seeded-form.ts`).

import { For } from "solid-js";

import { api } from "../../api/client";
import { QR_ORDERING_SWITCH } from "../../api/types";
import { Card, CheckboxField } from "../../components/ui";
import { t } from "../../i18n";
import { CHANNEL_LABEL, type KnownSalesChannel, PAYMENT_METHODS, SALES_CHANNELS, TENDER_LABEL, toggled } from "../../lib/channels";
import { draftFlags } from "../../lib/capability-draft";
import { draftList, draftOf } from "../../lib/node-groups";
import { qrSwitchOf } from "../../lib/qr-guardrails";
import { createDraftEditor, type DraftEditorProps, DraftRefusals, SaveDraft } from "./draft-editor";

export function ChannelsTenderEditor(props: DraftEditorProps) {
  const editor = createDraftEditor(props, async (tenant, store) => {
    // A node the store never published reads as nothing published (`null`): it allows everything.
    const [channels, tender, config] = await Promise.all([
      api.readChannels(tenant, store),
      api.readTender(tenant, store),
      api.effectiveConfig(tenant, store),
    ]);
    return { channels: channels?.enabled ?? null, tender: tender?.accepted ?? null, qr: qrSwitchOf(config) };
  });
  const { loading } = editor;
  const channels = editor.form<readonly string[]>(
    () => draftList(draftOf(props.drafts, "channels"), "enabled") ?? editor.value()?.channels ?? [...SALES_CHANNELS],
  );
  const tender = editor.form<readonly string[]>(
    () => draftList(draftOf(props.drafts, "tender"), "accepted") ?? editor.value()?.tender ?? [...PAYMENT_METHODS],
  );
  const qrOn = () =>
    draftFlags(draftOf(props.drafts, "capabilities"))?.[QR_ORDERING_SWITCH] ?? editor.value()?.qr ?? false;
  const saveChannels = () => editor.saveNode(channels, "channels", { enabled: [...channels.value()] });
  const saveTender = () => editor.saveNode(tender, "tender", { accepted: [...tender.value()] });
  return (
    <div class="flex flex-col gap-4" data-node-editor="channels">
      <DraftRefusals of={editor} />
      <Card title={t("channels.channelsTitle")}>
        <div class="flex flex-col gap-3">
          <div class="flex flex-wrap gap-3">
            <For each={SALES_CHANNELS}>
              {(channel: KnownSalesChannel) => (
                <CheckboxField
                  label={t(CHANNEL_LABEL[channel])}
                  checked={channel === "SALES_CHANNEL_QR" ? qrOn() : channels.value().includes(channel)}
                  disabled={channel === "SALES_CHANNEL_QR" || loading()}
                  onChange={() => channels.set(toggled(channels.value(), channel))}
                />
              )}
            </For>
          </div>
          <p class="text-xs text-ink-muted">{t("channels.qrChannelFollows")}</p>
          <SaveDraft of={editor} onSave={saveChannels} step="saveDraft-channels" />
        </div>
      </Card>
      <Card title={t("channels.tenderTitle")}>
        <div class="flex flex-col gap-3">
          <div class="flex flex-wrap gap-3">
            <For each={PAYMENT_METHODS}>
              {(method) => (
                <CheckboxField
                  label={t(TENDER_LABEL[method] ?? "channels.tender.other")}
                  checked={tender.value().includes(method)}
                  disabled={loading()}
                  onChange={() => tender.set(toggled(tender.value(), method))}
                />
              )}
            </For>
          </div>
          <SaveDraft of={editor} onSave={saveTender} step="saveDraft-tender" />
        </div>
      </Card>
    </div>
  );
}
