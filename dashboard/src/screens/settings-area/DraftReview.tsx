// One node's saved draft in its Settings group (step 4.3; ADR-0331 decisions 3 and 5): who saved it
// and when, a warning when the node was published since, what applying it would change, Apply and
// Discard. A stale draft applies only once its change has been shown, and then accepts staleness;
// the pending-changes bar never does (`lib/pending-calls.ts`). A locale's Apply also fills its
// country's pack settings, as every locale apply does (`lib/country-pack.ts`).
//
// The change is read as soon as the group shows a draft, and again when the draft is saved again
// (step 4.9, ADR-0342), so Apply is one click after the group opens. A read that fails says why and
// offers Review changes to try again; until a read lands, a stale draft does not apply.

import { createEffect, createMemo, createSignal, For, on, Show } from "solid-js";

import { discardConfigDraft, type DraftNode, previewDraft, publishConfigDraft } from "../../api/config-drafts";
import type { AdminIdentity, ConfigDraft } from "../../api/schemas";
import { ConfirmDialog } from "../../components/kit";
import { toast } from "../../components/Toast";
import { Banner, Button, StatusBadge } from "../../components/ui";
import { t } from "../../i18n";
import { applyLocale, PACK_CALLS, type PackOutcome, toastPackOutcome } from "../../lib/country-pack";
import { apiMessage } from "../../lib/errors";
import { formatInstant } from "../../lib/format";
import { applyChoice, type DiffLine, diffLines, NODE_LABEL, savedByName } from "../../lib/node-groups";

type DraftProps = {
  tenant: string;
  store: string;
  node: DraftNode;
  draft: ConfigDraft | undefined;
  /** The dry run's merge patch, where the caller has just read it: the row then reads nothing. */
  known?: unknown;
};

/**
 * What applying the draft would change, read when the row shows a draft and again when it is saved
 * again. A drafts re-read that changes nothing reads nothing, and a read that lands after a newer
 * one (another store, a save) is dropped.
 */
function createDraftDiff(props: DraftProps) {
  const [lines, setLines] = createSignal<DiffLine[] | null>(null);
  const [failure, setFailure] = createSignal("");
  let reads = 0;
  const review = async () => {
    const read = ++reads;
    setFailure("");
    try {
      const preview = await previewDraft(props.tenant, props.store, props.node);
      if (read === reads) {
        setLines(preview.unchanged ? [] : diffLines(preview.diff));
      }
    } catch (caught) {
      if (read === reads) {
        setFailure(apiMessage(caught));
      }
    }
  };
  const readKey = createMemo(() =>
    props.draft === undefined ? null : [props.tenant, props.store, props.node, props.draft.save_time, String(props.draft.stale)].join("|"),
  );
  createEffect(
    on(readKey, (key) => {
      reads += 1;
      setLines(null);
      setFailure("");
      if (key !== null && props.known !== undefined) {
        setLines(diffLines(props.known));
      } else if (key !== null) {
        void review();
      }
    }),
  );
  return { lines, failure, review, clear: () => setLines(null) };
}

/** The row without a draft: that the node was just applied here, or that it holds no draft. */
function NoDraft(props: { applied: boolean; node: string }) {
  return (
    <Show when={props.applied} fallback={<p class="text-sm text-ink-muted">{t("settings.nodes.noDraft", { node: props.node })}</p>}>
      <p class="text-sm text-ink" role="status" data-outcome="draft-applied">
        {t("settings.nodes.applied", { node: props.node })}
      </p>
    </Show>
  );
}

export function DraftReview(props: DraftProps & { admins: readonly AdminIdentity[] | null; onChanged: () => void }) {
  const diff = createDraftDiff(props);
  const [busy, setBusy] = createSignal(false);
  const [discarding, setDiscarding] = createSignal(false);
  const [failure, setFailure] = createSignal("");
  const [applied, setApplied] = createSignal(false);
  const nodeLabel = () => t(NODE_LABEL[props.node]);
  // "Applied" belongs to the store and node it was said for, until the next draft there.
  createEffect(on(() => [props.tenant, props.store, props.node] as const, () => setApplied(false), { defer: true }));
  createEffect(on(() => props.draft?.save_time, (saved) => saved !== undefined && setApplied(false), { defer: true }));

  const run = async (action: () => Promise<unknown>, done: string) => {
    setFailure("");
    setBusy(true);
    try {
      await action();
      toast.ok(done);
      diff.clear();
      props.onChanged();
    } catch (caught) {
      setFailure(apiMessage(caught));
    } finally {
      setBusy(false);
      setDiscarding(false);
    }
  };
  const reviewed = () => diff.lines() !== null;
  // A locale fills its country's pack settings as it applies (`applyLocale`), and says what it did.
  const applyDraft = async (draft: ConfigDraft) => {
    const publish = () => publishConfigDraft(props.tenant, props.store, props.node, applyChoice(draft, reviewed()).acceptStale);
    let filled: PackOutcome | null = null;
    await run(
      async () => {
        if (props.node === "locale") {
          filled = await applyLocale(PACK_CALLS, props.tenant, props.store, draft.body, publish);
        } else {
          await publish();
        }
        setApplied(true);
      },
      t("settings.nodes.applied", { node: nodeLabel() }),
    );
    toastPackOutcome(filled);
  };

  return (
    <div class="flex flex-col gap-2" data-node-draft={props.node}>
      <Show when={props.draft} fallback={<NoDraft applied={applied()} node={nodeLabel()} />}>
        {(draft) => (
          <>
            <DraftStatus draft={draft()} node={nodeLabel()} admins={props.admins} />
            <DiffList lines={diff.lines()} />
            <Show when={failure() || diff.failure()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
            <div class="flex flex-wrap gap-2">
              <Show when={diff.failure() !== "" && !reviewed()}>
                <Button variant="secondary" size="sm" disabled={busy()} onClick={() => void diff.review()} data-step="reviewDraft">
                  {t("settings.nodes.review")}
                </Button>
              </Show>
              <Button
                size="sm"
                disabled={busy() || !applyChoice(draft(), reviewed()).allowed}
                title={applyChoice(draft(), reviewed()).allowed ? undefined : t("settings.nodes.reviewFirst")}
                onClick={() => void applyDraft(draft())}
                data-step="applyDraft"
              >
                {t("settings.nodes.apply")}
              </Button>
              <Button variant="danger-ghost" size="sm" disabled={busy()} onClick={() => setDiscarding(true)} data-step="discardDraft">
                {t("settings.nodes.discard")}
              </Button>
            </div>
            <ConfirmDialog
              open={discarding()}
              title={t("settings.nodes.discard")}
              message={t("settings.nodes.discardConfirm", { node: nodeLabel() })}
              confirmLabel={t("settings.nodes.discard")}
              cancelLabel={t("action.cancel")}
              closeLabel={t("action.close")}
              danger
              busy={busy()}
              onConfirm={() =>
                void run(() => discardConfigDraft(props.tenant, props.store, props.node), t("settings.nodes.discarded", { node: nodeLabel() }))
              }
              onCancel={() => setDiscarding(false)}
            />
          </>
        )}
      </Show>
    </div>
  );
}

/** Who saved the draft and when, and whether the node was applied another way since. */
function DraftStatus(props: { draft: ConfigDraft; node: string; admins: readonly AdminIdentity[] | null }) {
  return (
    <>
      <p class="flex flex-wrap items-center gap-2 text-sm text-ink">
        <StatusBadge tone="active" label={t("settings.nodes.draftBadge")} />
        <span data-draft-saved>
          {t("settings.nodes.savedBy", {
            node: props.node,
            who: savedByName(props.draft.saved_by, props.admins),
            when: formatInstant(Date.parse(props.draft.save_time)),
          })}
        </span>
      </p>
      <Show when={props.draft.stale}>
        <p role="alert" class="max-w-measure text-sm text-danger" data-draft-stale>
          {t("settings.nodes.stale", { node: props.node })}
        </p>
      </Show>
    </>
  );
}

/** What applying the draft would change, once reviewed. */
function DiffList(props: { lines: readonly DiffLine[] | null }) {
  return (
    <Show when={props.lines}>
      {(shown) => (
        <Show when={shown().length > 0} fallback={<p class="text-sm text-ink-muted">{t("settings.nodes.nothingChanges")}</p>}>
          <ul class="flex flex-col gap-1 rounded-token border border-line p-3 font-mono text-sm" data-draft-diff>
            <For each={shown()}>
              {(line) => (
                <li>
                  {line.path}: {line.value === null ? t("settings.nodes.removed") : line.value}
                </li>
              )}
            </For>
          </ul>
        </Show>
      )}
    </Show>
  );
}
