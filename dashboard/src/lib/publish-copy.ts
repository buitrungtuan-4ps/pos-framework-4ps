// The three things a `PublishBar` can say, in the console's words.
//
// The kit decides *which* of the three a node is in (`publishState`); this turns that into a
// sentence. One function rather than three copies per screen, because thirteen screens saying the
// same thing three slightly different ways is the finding this wave is closing (F13), and a screen
// that wants its own wording can still pass its own `describe`.

import { api } from "../api/client";
import { type PublishState } from "../components/kit";
import { toast } from "../components/Toast";
import { t } from "../i18n";
import { apiMessage } from "./errors";
import { formatInstant } from "./format";
import type { NodePreview } from "../api/schemas";

/**
 * The query parameter that pre-ticks a node in the publish centre's new release
 * (`/releases?node=tax`). Publish bars no longer link there (UX Phase 5: Đợt phát hành is the one way
 * to push to many stores, opened from its own menu entry); an old link still pre-ticks its node.
 */
export const RELEASE_NODE_PARAM = "node";

/** The query parameter that aims a new release at a store group (`/releases?group=…`), from Store groups. */
export const RELEASE_GROUP_PARAM = "group";

/**
 * The `preview` prop for a bar publishing `node` — the dry run behind **Preview changes** (F11).
 *
 * `args` is that node's own publish body minus the `(tenant, store)`, so the preview asks for
 * exactly the document the Publish button beside it would write. A missing tenant or store answers
 * `null` and the dialog stays shut: there is no store to compare against, which is the same reason
 * the bar's Publish is disabled. A failure is reported here rather than thrown, because a dry run
 * that explodes is a worse answer than one that says what went wrong and changes nothing.
 */
export function previewNode(
  node: string,
  tenant: string,
  store: string,
  args?: unknown,
): () => Promise<NodePreview | null> {
  return async () => {
    if (!tenant || !store) {
      return null;
    }
    try {
      return await api.previewNode(tenant, store, node, args);
    } catch (caught) {
      toast.error(apiMessage(caught));
      return null;
    }
  };
}

/** The line under a publish control, for a node published at `publishedAtMs`. */
export function describePublish(state: PublishState, publishedAtMs: number | null): string {
  if (state === "never" || publishedAtMs === null) {
    return t("publish.never");
  }
  const when = formatInstant(publishedAtMs);
  return state === "stale" ? t("publish.stale", { when }) : t("publish.published", { when });
}
