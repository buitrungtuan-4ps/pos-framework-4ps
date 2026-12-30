// What the editors of a store's draft nodes have in common (step 4.3; ADR-0331 decision 8): each reads
// what the store runs, is read-only until that read lands, saves with `publish: false`, and says what
// was refused. The fields, and what they are seeded from, are each editor's own.

import { createSignal, Show } from "solid-js";

import { type DraftNode, saveNodeDraft } from "../../api/config-drafts";
import type { ConfigDraft } from "../../api/schemas";
import { toast } from "../../components/Toast";
import { Banner, Button } from "../../components/ui";
import { type MessageKey, t } from "../../i18n";
import { apiMessage } from "../../lib/errors";
import { createAdminResource } from "../../lib/resource";
import { createSeededForm, type SeededForm } from "../../lib/seeded-form";
import { storeId, storeName, tenantId } from "../../state/session";

export type DraftEditorProps = { drafts: readonly ConfigDraft[]; onSaved: () => void };

/** `runs` reads what the store runs; a node the store never published reads as nothing, not as a failure. */
export function createDraftEditor<T>(props: DraftEditorProps, runs: (tenant: string, store: string) => Promise<T>) {
  const read = createAdminResource((tenant, store) => runs(tenant, store), { scope: "store" });
  const [busy, setBusy] = createSignal(false);
  const [failure, setFailure] = createSignal("");
  // Read-only until what the store runs is known, and for good when it could not be read: a form
  // seeded from nothing would save "no restriction" over what the store runs.
  const loading = () => read.state().state !== "ready" || read.loading();
  /** Saves with `write`, or shows why the form cannot be saved where it is a message. */
  const save = async (form: Pick<SeededForm<unknown>, "saved">, write: MessageKey | (() => Promise<unknown>)) => {
    setFailure("");
    if (typeof write === "string") {
      setFailure(t(write));
      return;
    }
    setBusy(true);
    try {
      await write();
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
  return {
    /** What the store runs, `null` until it is read. */
    value: read.value,
    unread: () => read.state().state === "failed",
    failure,
    loading,
    locked: () => busy() || loading(),
    form: <F,>(seed: () => F) => createSeededForm(seed, () => !loading()),
    save,
    saveNode: (form: Pick<SeededForm<unknown>, "saved">, node: DraftNode, body: MessageKey | object) =>
      save(form, typeof body === "string" ? body : () => saveNodeDraft(tenantId(), storeId(), node, body)),
  };
}

type DraftEditor = Pick<ReturnType<typeof createDraftEditor>, "unread" | "failure" | "locked">;

/** Two refusals, kept apart: what the store runs could not be read, and the save was refused. */
export function DraftRefusals(props: { of: DraftEditor; unread?: MessageKey }) {
  return (
    <>
      <Show when={props.of.unread()}>
        <Banner tone="danger" message={t(props.unread ?? "settings.nodes.unread")} />
      </Show>
      <Show when={props.of.failure()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
    </>
  );
}

export function SaveDraft(props: { of: DraftEditor; onSave: () => Promise<void>; step: string; disabled?: boolean }) {
  return (
    <Button class="self-start" disabled={props.of.locked() || props.disabled} onClick={() => void props.onSave()} data-step={props.step}>
      {t("settings.nodes.saveDraft")}
    </Button>
  );
}
