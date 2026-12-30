// The "QR ordering limits" group's editor (step 4.3; ADR-0331 decision 8): staff confirmation, the
// per-table limit over a rate window, saved as the store's draft of
// `qr` with `publish: false`. It opens on the draft where there is one, else on what the store runs,
// else on the defaults. The switch itself is a capability flag, edited above it (`QrSwitchEditor`).
//
// The form is seeded from two reads that land when they land: the store's drafts (the area's) and
// what the store runs (this editor's). It stays read-only until the store's read has landed, so
// nobody types over defaults that are about to be replaced, and once someone has typed, a read that
// lands later (a drafts re-read, say) does not put the old values back over theirs: the form is
// theirs until they save it or switch store (`lib/seeded-form.ts`). Re-seeding on every read is how
// a typed limit used to be saved as the old one (#1936's replay run).

import { Show } from "solid-js";

import { api } from "../../api/client";
import type { PublishedQr, QrGuardrails } from "../../api/schemas";
import { Card, CheckboxField, TextField } from "../../components/ui";
import { t } from "../../i18n";
import { draftOf } from "../../lib/node-groups";
import { openHoursOf, qrFormOf, qrGuardrailsOf } from "../../lib/qr-guardrails";
import { createDraftEditor, type DraftEditorProps, DraftRefusals, SaveDraft } from "./draft-editor";

export function QrEditor(props: DraftEditorProps) {
  // A store that never published the node reads `null` and runs the defaults.
  const editor = createDraftEditor(props, (tenant, store) => api.readQrGuardrails(tenant, store));
  const { loading } = editor;
  const form = editor.form(() => qrFormOf((draftOf(props.drafts, "qr")?.body as PublishedQr | undefined) ?? editor.value() ?? {}));
  const qr = () => form.value();
  const setQr = (next: QrGuardrails) => form.set(next);
  const openHours = () => openHoursOf(editor.value() ?? {});
  const save = () => editor.saveNode(form, "qr", qrGuardrailsOf(qr()));
  const number = (label: string, value: string, onInput: (text: string) => void) => (
    <TextField label={label} type="number" value={value} onInput={onInput} disabled={loading()} />
  );
  return (
    <div data-node-editor="qr">
      <Card title={t("channels.qrTitle")}>
        <div class="flex flex-col gap-3">
          <p class="text-sm text-ink-muted">{t("channels.qrHint")}</p>
          <DraftRefusals of={editor} />
          {/* The hours are two settings of this group (ADR-0369): what they come to at this store. */}
          <Show when={!loading()}>
            <p class="text-sm" data-qr-hours>
              {openHours() === null ? t("channels.qrHoursAlways") : t("channels.qrHours", openHours() ?? {})}
            </p>
          </Show>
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
          <SaveDraft of={editor} onSave={save} step="saveDraft-qr" />
        </div>
      </Card>
    </div>
  );
}
