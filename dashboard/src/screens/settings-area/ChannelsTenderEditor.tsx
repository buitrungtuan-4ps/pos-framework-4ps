// The "Sales channels and payment methods" group's editor (step 4.3; ADR-0331 decision 8): which
// channels the store sells through and which payment methods it accepts, saved as the store's
// drafts with `publish: false`. It opens on a draft where there is one, else on what the store runs,
// else on everything allowed, which is what a store that never published either node behaves like.
// The QR channel follows the QR ordering switch (ADR-0160 decision 5), so it is shown, not offered.

import { createEffect, createSignal, For, type JSX, Show } from "solid-js";

import { api } from "../../api/client";
import { saveNodeDraft } from "../../api/config-drafts";
import type { ConfigDraft } from "../../api/schemas";
import { toast } from "../../components/Toast";
import { Banner, Button, Card, CheckboxField } from "../../components/ui";
import { t } from "../../i18n";
import { CHANNEL_LABEL, type KnownSalesChannel, PAYMENT_METHODS, SALES_CHANNELS, TENDER_LABEL, toggled } from "../../lib/channels";
import { apiMessage } from "../../lib/errors";
import { draftList, draftOf } from "../../lib/node-groups";
import { createAdminResource } from "../../lib/resource";
import { storeId, storeName, tenantId } from "../../state/session";

export function ChannelsTenderEditor(props: { drafts: readonly ConfigDraft[]; onSaved: () => void }) {
  const read = createAdminResource(async (tenant, store) => {
    // A node the store never published reads as nothing published, which allows everything.
    const [channels, tender] = await Promise.all([
      api.readChannels(tenant, store).catch(() => null),
      api.readTender(tenant, store).catch(() => null),
    ]);
    return { channels: channels?.enabled ?? null, tender: tender?.accepted ?? null };
  });
  const [channels, setChannels] = createSignal<string[]>([]);
  const [tender, setTender] = createSignal<string[]>([]);
  const [busy, setBusy] = createSignal(false);
  const [failure, setFailure] = createSignal("");
  createEffect(() => {
    const runs = read.value();
    setChannels(draftList(draftOf(props.drafts, "channels"), "enabled") ?? runs?.channels ?? [...SALES_CHANNELS]);
    setTender(draftList(draftOf(props.drafts, "tender"), "accepted") ?? runs?.tender ?? [...PAYMENT_METHODS]);
  });
  const save = async (node: "channels" | "tender") => {
    setFailure("");
    setBusy(true);
    try {
      await saveNodeDraft(tenantId(), storeId(), node, node === "channels" ? { enabled: channels() } : { accepted: tender() });
      toast.ok(t("settings.nodes.saved", { store: storeName() }));
      props.onSaved();
    } catch (caught) {
      setFailure(apiMessage(caught));
    } finally {
      setBusy(false);
    }
  };
  const saveButton = (node: "channels" | "tender"): JSX.Element => (
    <Button class="self-start" disabled={busy() || read.value() === null} onClick={() => void save(node)} data-step={`saveDraft-${node}`}>
      {t("settings.nodes.saveDraft")}
    </Button>
  );
  return (
    <div class="flex flex-col gap-4" data-node-editor="channels">
      <Show when={failure()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
      <Card title={t("channels.channelsTitle")}>
        <div class="flex flex-col gap-3">
          <div class="flex flex-wrap gap-3">
            <For each={SALES_CHANNELS}>
              {(channel: KnownSalesChannel) => (
                <CheckboxField
                  label={t(CHANNEL_LABEL[channel])}
                  checked={channels().includes(channel)}
                  disabled={channel === "SALES_CHANNEL_QR"}
                  onChange={() => setChannels((prev) => toggled(prev, channel))}
                />
              )}
            </For>
          </div>
          <p class="text-xs text-ink-muted">{t("channels.qrChannelFollows")}</p>
          {saveButton("channels")}
        </div>
      </Card>
      <Card title={t("channels.tenderTitle")}>
        <div class="flex flex-col gap-3">
          <div class="flex flex-wrap gap-3">
            <For each={PAYMENT_METHODS}>
              {(method) => (
                <CheckboxField
                  label={t(TENDER_LABEL[method] ?? "channels.tender.other")}
                  checked={tender().includes(method)}
                  onChange={() => setTender((prev) => toggled(prev, method))}
                />
              )}
            </For>
          </div>
          {saveButton("tender")}
        </div>
      </Card>
    </div>
  );
}
