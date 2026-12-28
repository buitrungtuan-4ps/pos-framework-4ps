// The "Allowed origins" group's editor (step 4.9; ADR-0343, the eighth draft node of ADR-0331): which
// other origins the store's edge answers (ADR-0111), saved as the store's draft of `origins` with
// `publish: false`. It opens on the draft where there is one, else on what the store runs.
//
// An absent node is not "no restriction" here: it means same-origin only, which is how every store
// behaved before ADR-0111, so the empty list is the truth and nothing is pre-filled. Saving an empty
// list is allowed and deliberate: applied, it withdraws every second origin. The serving origin is
// never listed: the edge compares it with the request's own Host.
//
// It reads what the store runs for the store in context and is read-only until that read lands, and
// for good when it fails; once someone has edited the list, a later read does not seed over it until
// it is saved or the store changes (`lib/seeded-form.ts`).

import { createSignal, For, Show } from "solid-js";

import { api } from "../../api/client";
import { saveNodeDraft } from "../../api/config-drafts";
import type { ConfigDraft } from "../../api/schemas";
import { toast } from "../../components/Toast";
import { Banner, Button, Card, TextField } from "../../components/ui";
import { t } from "../../i18n";
import { apiMessage } from "../../lib/errors";
import { draftList, draftOf } from "../../lib/node-groups";
import { createAdminResource } from "../../lib/resource";
import { createSeededForm } from "../../lib/seeded-form";
import { storeId, storeName, tenantId } from "../../state/session";

/**
 * The most origins a store may list, mirroring `pos_proto::origins::MAX_ORIGINS`. Enforced here only
 * so nobody builds a list the cloud refuses whole; the cloud's refusal is the authority.
 */
export const MAX_ORIGINS = 8;

/** The list as sent: each entry trimmed, a row left empty dropped (it was abandoned, not an origin). */
export function originsBody(rows: readonly string[]): string[] {
  return rows.map((row) => row.trim()).filter((row) => row.length > 0);
}

/**
 * One row of the list. A row is an object kept for as long as the row lives, and typing changes its
 * `value` in place, so the list re-renders without replacing the field being typed in (which would
 * take its focus away after every key).
 */
type OriginRow = { value: string };

export function OriginsEditor(props: { drafts: readonly ConfigDraft[]; onSaved: () => void }) {
  const read = createAdminResource((tenant, store) => api.readOrigins(tenant, store), { scope: "store" });
  const [busy, setBusy] = createSignal(false);
  const [failure, setFailure] = createSignal("");
  const unread = () => read.state().state === "failed";
  const loading = () => read.state().state !== "ready" || read.loading();
  const form = createSeededForm<readonly OriginRow[]>(
    () => (draftList(draftOf(props.drafts, "origins"), "allowed") ?? read.value()?.allowed ?? []).map((value) => ({ value })),
    () => !loading(),
  );
  const rows = form.value;
  const saveOrigins = async () => {
    setFailure("");
    const allowed = originsBody(rows().map((row) => row.value));
    setBusy(true);
    try {
      // Every entry is checked by the cloud against the rule the edge applies, so the refusal read
      // here is the one the edge would have logged.
      await saveNodeDraft(tenantId(), storeId(), "origins", { allowed });
      form.saved();
      toast.ok(t("settings.nodes.saved", { store: storeName() }));
      props.onSaved();
    } catch (caught) {
      setFailure(apiMessage(caught));
    } finally {
      setBusy(false);
    }
  };
  const locked = () => busy() || loading();
  return (
    <div data-node-editor="origins">
      <Card
        title={t("channels.originsTitle")}
        actions={
          <Button variant="secondary" disabled={locked() || rows().length >= MAX_ORIGINS} onClick={() => form.set([...rows(), { value: "" }])}>
            {t("channels.originAdd")}
          </Button>
        }
      >
        <div class="flex flex-col gap-3">
          <p class="text-sm text-ink-muted">{t("channels.originsHint")}</p>
          <Show when={unread()}>
            <Banner tone="danger" message={t("channels.readFailed")} />
          </Show>
          <Show when={failure()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
          <Show when={rows().length > 0} fallback={<p class="text-sm text-ink-muted">{t("channels.originsEmpty")}</p>}>
            <For each={rows()}>
              {(row) => (
                <div class="flex flex-wrap items-end gap-2 rounded-token border border-line bg-surface-raised p-3" data-origin-row>
                  <TextField
                    label={t("channels.originValue")}
                    value={row.value}
                    placeholder={t("channels.originPlaceholder")}
                    disabled={locked()}
                    onInput={(value) => {
                      row.value = value;
                      form.set([...rows()]);
                    }}
                  />
                  <Button variant="secondary" disabled={locked()} onClick={() => form.set(rows().filter((held) => held !== row))}>
                    {t("channels.originRemove")}
                  </Button>
                </div>
              )}
            </For>
          </Show>
          <Button class="self-start" disabled={locked()} onClick={() => void saveOrigins()} data-step="saveOrigins">
            {t("settings.nodes.saveDraft")}
          </Button>
        </div>
      </Card>
    </div>
  );
}
