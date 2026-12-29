// What one Áp dụng would apply, change by change (ADR-0262 decision 1; ADR-0331 decision 4): the
// store and the node, and what would differ there. A node waiting as a saved draft is the row the
// Settings area draws (`DraftReview`): who saved it and when, whether it is stale, and an Apply and a
// Discard of its own, so nobody applies another admin's unfinished draft without seeing it.

import { createMemo, createResource, For, Show } from "solid-js";

import { api } from "../../api/client";
import type { AdminIdentity } from "../../api/schemas";
import { t } from "../../i18n";
import { type DiffLine, diffLines } from "../../lib/node-groups";
import { isDraftNode, type PendingPair } from "../../lib/pending";
import { DraftReview } from "../../screens/settings-area/DraftReview";
import { Banner } from "../ui";

/** The most lines of one change shown: a menu's can run to thousands. */
const LINES_MAX = 40;

export function ChangeList(props: {
  tenant: string;
  pairs: readonly PendingPair[];
  nodeName: (pair: PendingPair) => string;
  storeName: (id: string) => string;
  /** Why the pair was not applied in the last Áp dụng, or `null`. */
  refusal: (pair: PendingPair) => string | null;
  onChanged: () => void;
}) {
  // Who saved a draft is a courtesy: a list that cannot be read costs the names, not the review.
  const [admins] = createResource(
    () => props.pairs.some((pair) => pair.draft !== undefined),
    () => api.listAdmins().catch(() => null),
  );
  return (
    <ul class="flex flex-col gap-2" data-testid="pending-list">
      <For each={props.pairs}>
        {(pair) => (
          <li class="flex flex-col gap-2 rounded-token border border-line p-2 text-sm">
            <div>
              <span class="font-medium text-ink">{props.nodeName(pair)}</span>
              <span class="text-ink-muted">
                {" "}· {props.storeName(pair.storeId)} · {t("pending.fields", { count: pair.fields })}
              </span>
            </div>
            <Show when={props.refusal(pair)}>{(reason) => <Banner tone="danger" message={reason()} />}</Show>
            <Change tenant={props.tenant} pair={pair} admins={admins() ?? null} onChanged={props.onChanged} />
          </li>
        )}
      </For>
    </ul>
  );
}

function Change(props: { tenant: string; pair: PendingPair; admins: readonly AdminIdentity[] | null; onChanged: () => void }) {
  const node = props.pair.node;
  if (isDraftNode(node)) {
    return (
      <DraftReview
        tenant={props.tenant}
        store={props.pair.storeId}
        node={node}
        draft={props.pair.draft}
        known={props.pair.diff}
        admins={props.admins}
        onChanged={props.onChanged}
      />
    );
  }
  // The settings are listed one by one above, each by its own name (`SettingsReview`).
  return <Show when={node !== "settings"}><Lines diff={props.pair.diff} /></Show>;
}

/** A compiled node's change, folded, since only somebody checking it needs the lines. */
function Lines(props: { diff: unknown }) {
  const lines = createMemo<readonly DiffLine[]>(() => diffLines(props.diff));
  return (
    <details>
      <summary class="cursor-pointer text-accent">{t("pending.showChange")}</summary>
      <ul class="mt-1 flex flex-col gap-1 break-all font-mono text-xs text-ink">
        <For each={lines().slice(0, LINES_MAX)}>
          {(line) => (
            <li>
              {line.path}: {line.value === null ? t("settings.nodes.removed") : line.value}
            </li>
          )}
        </For>
      </ul>
      <Show when={lines().length > LINES_MAX}>
        <p class="mt-1 text-ink-muted">{t("pending.moreLines", { count: lines().length - LINES_MAX })}</p>
      </Show>
    </details>
  );
}
