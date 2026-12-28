// One node's saved draft in its Settings group (step 4.3; ADR-0331 decisions 3 and 5): who saved it
// and when, a warning when the node was published since, what applying it would change, Apply and
// Discard. A stale draft applies only once its change has been shown, and then accepts staleness;
// the pending-changes bar never does (`lib/pending-calls.ts`). A locale's Apply also fills its
// country's pack settings, as every locale apply does (`lib/country-pack.ts`).

import { createSignal, For, Show } from "solid-js";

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

export function DraftReview(props: {
  tenant: string;
  store: string;
  node: DraftNode;
  draft: ConfigDraft | undefined;
  admins: readonly AdminIdentity[] | null;
  onChanged: () => void;
}) {
  const [lines, setLines] = createSignal<DiffLine[] | null>(null);
  const [busy, setBusy] = createSignal(false);
  const [discarding, setDiscarding] = createSignal(false);
  const [failure, setFailure] = createSignal("");
  const nodeLabel = () => t(NODE_LABEL[props.node]);

  const run = async (action: () => Promise<unknown>, done: string) => {
    setFailure("");
    setBusy(true);
    try {
      await action();
      toast.ok(done);
      setLines(null);
      props.onChanged();
    } catch (caught) {
      setFailure(apiMessage(caught));
    } finally {
      setBusy(false);
      setDiscarding(false);
    }
  };
  const review = async () => {
    setFailure("");
    try {
      const preview = await previewDraft(props.tenant, props.store, props.node);
      setLines(preview.unchanged ? [] : diffLines(preview.diff));
    } catch (caught) {
      setFailure(apiMessage(caught));
    }
  };
  // A locale fills its country's pack settings as it applies (`applyLocale`), and says what it did.
  const apply = async (draft: ConfigDraft) => {
    const publish = () => publishConfigDraft(props.tenant, props.store, props.node, applyChoice(draft, lines() !== null).acceptStale);
    let filled: PackOutcome | null = null;
    await run(
      async () => {
        if (props.node === "locale") {
          filled = await applyLocale(PACK_CALLS, props.tenant, props.store, draft.body, publish);
        } else {
          await publish();
        }
      },
      t("settings.nodes.applied", { node: nodeLabel() }),
    );
    toastPackOutcome(filled);
  };

  return (
    <div class="flex flex-col gap-2" data-node-draft={props.node}>
      <Show
        when={props.draft}
        fallback={<p class="text-sm text-ink-muted">{t("settings.nodes.noDraft", { node: nodeLabel() })}</p>}
      >
        {(draft) => (
          <>
            <DraftStatus draft={draft()} node={nodeLabel()} admins={props.admins} />
            <DiffList lines={lines()} />
            <Show when={failure()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
            <div class="flex flex-wrap gap-2">
              <Button variant="secondary" size="sm" disabled={busy()} onClick={() => void review()} data-step="reviewDraft">
                {t("settings.nodes.review")}
              </Button>
              <Button
                size="sm"
                disabled={busy() || !applyChoice(draft(), lines() !== null).allowed}
                title={applyChoice(draft(), lines() !== null).allowed ? undefined : t("settings.nodes.reviewFirst")}
                onClick={() => void apply(draft())}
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
