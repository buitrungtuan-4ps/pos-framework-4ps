// The "QR ordering limits" group's editor (step 4.3; ADR-0331 decision 8): staff confirmation, the
// per-table limit over a rate window, and optional business hours, saved as the store's draft of
// `qr` with `publish: false`. It opens on the draft where there is one, else on what the store runs,
// else on the defaults. The switch itself is a capability flag, edited above it (`QrSwitchEditor`).
//
// The form is seeded from two reads that land when they land: the store's drafts (the area's) and
// what the store runs (this editor's). It stays read-only until the store's read has landed, so
// nobody types over defaults that are about to be replaced, and once someone has typed, a read that
// lands later (a drafts re-read, say) does not put the old values back over theirs: the form is
// theirs until they save it or switch store (`lib/seeded-form.ts`). Re-seeding on every read is how
// a typed limit used to be saved as the old one (#1936's replay run).

import { createSignal, Show } from "solid-js";

import { api } from "../../api/client";
import { saveNodeDraft } from "../../api/config-drafts";
import type { ConfigDraft, PublishedQr, QrGuardrails } from "../../api/schemas";
import { toast } from "../../components/Toast";
import { Banner, Button, Card, CheckboxField, TextField } from "../../components/ui";
import { t } from "../../i18n";
import { apiMessage } from "../../lib/errors";
import { draftOf } from "../../lib/node-groups";
import { hoursFormOf, qrFormOf, qrGuardrailsOf, type QrHoursForm } from "../../lib/qr-guardrails";
import { createAdminResource } from "../../lib/resource";
import { createSeededForm } from "../../lib/seeded-form";
import { storeId, storeName, tenantId } from "../../state/session";

export function QrEditor(props: { drafts: readonly ConfigDraft[]; onSaved: () => void }) {
  // A store that never published the node reads `null` and runs the defaults. A read that fails is
  // not that: it fails the resource, and the form stays shut.
  const read = createAdminResource((tenant, store) => api.readQrGuardrails(tenant, store), { scope: "store" });
  const [busy, setBusy] = createSignal(false);
  const [failure, setFailure] = createSignal("");
  // Read-only until what the store runs is known, and for good when it could not be read: a form
  // seeded from nothing would save "no restriction" over what the store runs.
  const unread = () => read.state().state === "failed";
  const loading = () => read.state().state !== "ready" || read.loading();
  const form = createSeededForm(() => {
    const seeded = qrFormOf((draftOf(props.drafts, "qr")?.body as PublishedQr | undefined) ?? read.value() ?? {});
    return { qr: seeded, hours: hoursFormOf(seeded) };
  }, () => !loading());
  const qr = () => form.value().qr;
  const hours = () => form.value().hours;
  const setQr = (next: QrGuardrails) => form.set({ ...form.value(), qr: next });
  const setHours = (next: QrHoursForm) => form.set({ ...form.value(), hours: next });
  const save = async () => {
    setFailure("");
    const body = qrGuardrailsOf(qr(), hours());
    if (typeof body === "string") {
      setFailure(t(body));
      return;
    }
    setBusy(true);
    try {
      await saveNodeDraft(tenantId(), storeId(), "qr", body);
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
  const number = (label: string, value: string, onInput: (text: string) => void) => (
    <TextField label={label} type="number" value={value} onInput={onInput} disabled={loading()} />
  );
  return (
    <div data-node-editor="qr">
      <Card title={t("channels.qrTitle")}>
        <div class="flex flex-col gap-3">
          <p class="text-sm text-ink-muted">{t("channels.qrHint")}</p>
          <Show when={unread()}>
            <Banner tone="danger" message={t("settings.nodes.unread")} />
          </Show>
          <Show when={failure()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
          <CheckboxField
            label={t("channels.qrStaffConfirm")}
            checked={qr().staff_confirmation_required}
            disabled={loading()}
            onChange={(on) => setQr({ ...qr(), staff_confirmation_required: on })}
          />
          <div class="grid gap-4 sm:grid-cols-2">
            {number(t("channels.qrPerTableLimit"), String(qr().per_table_limit), (text) => setQr({ ...qr(), per_table_limit: Number(text) }))}
            {number(t("channels.qrRateWindow"), String(qr().rate_window_secs), (text) => setQr({ ...qr(), rate_window_secs: Number(text) }))}
          </div>
          <CheckboxField label={t("channels.qrHoursOn")} checked={hours().on} disabled={loading()} onChange={(on) => setHours({ ...hours(), on })} />
          <Show when={hours().on}>
            <div class="grid gap-4 sm:grid-cols-3">
              {number(t("channels.qrOpenHour"), hours().open, (open) => setHours({ ...hours(), open }))}
              {number(t("channels.qrCloseHour"), hours().close, (close) => setHours({ ...hours(), close }))}
              {number(t("channels.qrOffset"), hours().offset, (offset) => setHours({ ...hours(), offset }))}
            </div>
          </Show>
          <Button class="self-start" disabled={busy() || loading()} onClick={() => void save()} data-step="saveDraft-qr">
            {t("settings.nodes.saveDraft")}
          </Button>
        </div>
      </Card>
    </div>
  );
}
