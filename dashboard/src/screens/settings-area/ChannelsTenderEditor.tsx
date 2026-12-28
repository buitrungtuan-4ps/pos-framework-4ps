// The "Sales channels and payment methods" group's editor (step 4.3; ADR-0331 decision 8): which
// channels the store sells through and which payment methods it accepts, saved as the store's
// drafts with `publish: false`. It opens on a draft where there is one, else on what the store runs,
// else on everything allowed, which is what a store that never published either node behaves like.
// The QR channel follows the QR ordering switch (ADR-0160 decision 5), so it is shown, not offered.
//
// It reads what the store runs for the store in context and is read-only until that read has
// landed. Each node is its own form (they are saved one at a time): once someone has changed one, a
// later read (a drafts re-read after saving the other) does not seed over it until it is saved or
// the store changes (`lib/seeded-form.ts`).

import { createSignal, For, type JSX, Show } from "solid-js";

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
import { createSeededForm } from "../../lib/seeded-form";
import { storeId, storeName, tenantId } from "../../state/session";

export function ChannelsTenderEditor(props: { drafts: readonly ConfigDraft[]; onSaved: () => void }) {
  const read = createAdminResource(async (tenant, store) => {
    // A node the store never published reads as nothing published (`null`), which allows
    // everything. A read that fails is not that: it fails the resource, and the form stays shut.
    const [channels, tender] = await Promise.all([api.readChannels(tenant, store), api.readTender(tenant, store)]);
    return { channels: channels?.enabled ?? null, tender: tender?.accepted ?? null };
  }, { scope: "store" });
  const [busy, setBusy] = createSignal(false);
  const [failure, setFailure] = createSignal("");
  // Read-only until what the store runs is known, and for good when it could not be read: a form
  // seeded from nothing would save "no restriction" over what the store runs.
  const unread = () => read.state().state === "failed";
  const loading = () => read.state().state !== "ready" || read.loading();
  const channels = createSeededForm<readonly string[]>(
    () => draftList(draftOf(props.drafts, "channels"), "enabled") ?? read.value()?.channels ?? [...SALES_CHANNELS],
    () => !loading(),
  );
  const tender = createSeededForm<readonly string[]>(
    () => draftList(draftOf(props.drafts, "tender"), "accepted") ?? read.value()?.tender ?? [...PAYMENT_METHODS],
    () => !loading(),
  );
  const save = async (node: "channels" | "tender") => {
    setFailure("");
    setBusy(true);
    try {
      await saveNodeDraft(tenantId(), storeId(), node, node === "channels" ? { enabled: [...channels.value()] } : { accepted: [...tender.value()] });
      // Saved: the drafts re-read that follows seeds this node's form with what was just saved.
      (node === "channels" ? channels : tender).saved();
      toast.ok(t("settings.nodes.saved", { store: storeName() }));
      props.onSaved();
    } catch (caught) {
      setFailure(apiMessage(caught));
    } finally {
      setBusy(false);
    }
  };
  const saveButton = (node: "channels" | "tender"): JSX.Element => (
    <Button class="self-start" disabled={busy() || loading()} onClick={() => void save(node)} data-step={`saveDraft-${node}`}>
      {t("settings.nodes.saveDraft")}
    </Button>
  );
  return (
    <div class="flex flex-col gap-4" data-node-editor="channels">
      <Show when={unread()}>
        <Banner tone="danger" message={t("settings.nodes.unread")} />
      </Show>
      <Show when={failure()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
      <Card title={t("channels.channelsTitle")}>
        <div class="flex flex-col gap-3">
          <div class="flex flex-wrap gap-3">
            <For each={SALES_CHANNELS}>
              {(channel: KnownSalesChannel) => (
                <CheckboxField
                  label={t(CHANNEL_LABEL[channel])}
                  checked={channels.value().includes(channel)}
                  disabled={channel === "SALES_CHANNEL_QR" || loading()}
                  onChange={() => channels.set(toggled(channels.value(), channel))}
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
                  checked={tender.value().includes(method)}
                  disabled={loading()}
                  onChange={() => tender.set(toggled(tender.value(), method))}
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
