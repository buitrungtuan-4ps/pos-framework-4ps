// The Settings area's node groups (step 4.3; ADR-0331 decision 8): a list beside the register's
// groups, and a group's page with each node's saved draft (`DraftReview.tsx`) above the node's
// editor, which saves with `publish: false`. A node's old screen says where it moved
// (`MovedToSettings`).

import { A } from "@solidjs/router";
import { For, type JSX, Show } from "solid-js";

import { api } from "../../api/client";
import type { ConfigDraft } from "../../api/schemas";
import { Banner, Button, Skeleton, StatusBadge } from "../../components/ui";
import { type MessageKey, t } from "../../i18n";
import { draftCount, draftOf, GROUP_LABEL, NODE_GROUPS, type NodeGroup, nodeGroupHref } from "../../lib/node-groups";
import { createAdminResource } from "../../lib/resource";
import { screenHref } from "../../state/screens";
import { storeId, tenantId } from "../../state/session";
import { ChannelsTenderEditor } from "./ChannelsTenderEditor";
import { CapabilitiesEditor } from "./CapabilitiesEditor";
import { DraftReview } from "./DraftReview";
import { OriginsEditor } from "./OriginsEditor";
import { QrEditor } from "./QrEditor";
import { QrSwitchEditor } from "./QrSwitchEditor";
import { StoreProfileEditor } from "./StoreProfileEditor";
import { VendorsEditor } from "./VendorsEditor";
import { FOCUS_RING, GROUP_LINK } from "./GroupList";

/**
 * After a group's link is followed, focus moves to the group's heading, so a keyboard or a screen
 * reader lands on what opened rather than staying in the list. It is also the click the console
 * step gate counts as opening a group (`scripts/step-tasks.mjs`).
 */
function openNodeGroup(id: string) {
  requestAnimationFrame(() => document.querySelector<HTMLElement>(`[data-node-detail="${id}"] h2`)?.focus());
}

/** Why the store's drafts could not be read (again), and how to try once more. */
export type DraftsUnread = { readonly reason: string; readonly retry: () => void };

/** The node groups as links, each saying how many of its nodes hold a draft. */
export function NodeGroupList(props: {
  current: string | undefined;
  drafts: readonly ConfigDraft[] | null;
  unread?: DraftsUnread | null;
  hrefOf: (id: string) => string;
}) {
  return (
    <nav aria-label={t("settings.nodes.groups")}>
      <Show when={props.unread}>
        <p class="mb-2 text-sm text-danger" data-drafts-unread="list">{t("settings.nodes.draftsUnreadList")}</p>
      </Show>
      <ul class="flex flex-col divide-y divide-line rounded-token border border-line bg-surface" data-node-groups>
        <For each={NODE_GROUPS}>
          {(group) => (
            <li>
              <A
                href={props.hrefOf(group.id)}
                data-node-group={group.id}
                data-step="openNodeGroup"
                data-step-value={group.id}
                onClick={() => openNodeGroup(group.id)}
                aria-current={props.current === group.id ? "page" : undefined}
                class={GROUP_LINK}
              >
                <span class="font-medium">{t(GROUP_LABEL[group.id] ?? "settings.nodes.groups")}</span>
                <Show when={draftCount(group, props.drafts) > 0}>
                  <span class="flex flex-wrap gap-2 text-sm">
                    <StatusBadge tone="active" label={t("settings.nodes.draftCount", { count: draftCount(group, props.drafts) })} />
                  </span>
                </Show>
              </A>
            </li>
          )}
        </For>
        <li>
          <A href={screenHref("config", tenantId(), storeId())} data-settings-advanced class={GROUP_LINK}>
            <span class="font-medium">{t("settings.nodes.advanced")}</span>
            <span class="text-sm text-ink-muted">{t("settings.nodes.advancedHint")}</span>
          </A>
        </li>
      </ul>
    </nav>
  );
}

/**
 * A group's editor, saving drafts.
 *
 * `drafts` is an accessor, read inside the editor, so a drafts read landing re-seeds the editor
 * (which keeps what was typed) rather than mounting a new one. Passed as a value, every read that
 * landed (the first one included, and the one after each save) threw the editor away with whatever
 * had been typed into it.
 */
function editorOf(group: NodeGroup, drafts: () => readonly ConfigDraft[], onSaved: () => void): JSX.Element {
  switch (group.id) {
    case "channels":
      return <ChannelsTenderEditor drafts={drafts()} onSaved={onSaved} />;
    case "qr":
      return (
        <>
          <QrSwitchEditor drafts={drafts()} onSaved={onSaved} />
          <QrEditor drafts={drafts()} onSaved={onSaved} />
        </>
      );
    case "vendors":
      return <VendorsEditor drafts={drafts()} onSaved={onSaved} />;
    case "capabilities":
      return <CapabilitiesEditor drafts={drafts()} onSaved={onSaved} />;
    case "origins":
      return <OriginsEditor drafts={drafts()} onSaved={onSaved} />;
    default:
      return <StoreProfileEditor drafts={drafts()} onSaved={onSaved} />;
  }
}

/**
 * A node group's page: each node's draft, then the editor.
 *
 * The editor is shut while the drafts are not read, first or again: it would be open on what the store
 * runs, and a save would replace a draft nobody was shown. Shut, it keeps what was typed.
 */
export function NodeGroupDetail(props: {
  group: NodeGroup;
  drafts: readonly ConfigDraft[] | null;
  unread?: DraftsUnread | null;
  onChanged: () => void;
  backHref: string | undefined;
}) {
  // Who saved a draft is a courtesy: a list that cannot be read costs the names, not the review.
  const admins = createAdminResource(() => api.listAdmins().catch(() => null), { scope: "tenant" });
  const shut = () => props.drafts === null || Boolean(props.unread);
  return (
    <section aria-labelledby="settings-node-group" class="flex flex-col gap-4" data-node-detail={props.group.id}>
      <Show when={props.backHref}>
        {(href) => (
          <A href={href()} data-settings-back class={`inline-flex min-h-touch items-center self-start text-accent underline ${FOCUS_RING}`}>
            {t("settings.area.back")}
          </A>
        )}
      </Show>
      <h2 id="settings-node-group" tabindex="-1" class="text-lg font-semibold text-ink">
        {t(GROUP_LABEL[props.group.id] ?? "settings.nodes.groups")}
      </h2>
      <Show when={storeId()} fallback={<p class="max-w-measure text-sm text-ink-muted">{t("settings.nodes.needsStore")}</p>}>
        {(store) => (
          <>
            <p class="max-w-measure text-sm text-ink-muted">{t("settings.nodes.howItWorks")}</p>
            <Show when={props.unread} fallback={<Show when={props.drafts === null}><Skeleton label={t("common.loading")} rows={3} /></Show>}>
              {(unread) => (
                <div class="flex flex-col items-start gap-2" data-drafts-unread="group">
                  <Banner tone="danger" message={t("settings.nodes.draftsUnread", { reason: unread().reason })} />
                  <Button variant="secondary" size="sm" onClick={() => unread().retry()}>
                    {t("app.tryAgain")}
                  </Button>
                </div>
              )}
            </Show>
            <Show when={!shut()}>
              <For each={props.group.nodes}>
                {(node) => (
                  <DraftReview
                    tenant={tenantId()}
                    store={store()}
                    node={node}
                    draft={draftOf(props.drafts, node)}
                    admins={admins.value() ?? null}
                    onChanged={props.onChanged}
                  />
                )}
              </For>
            </Show>
            <fieldset disabled={shut()} class="contents">
              {editorOf(props.group, () => props.drafts ?? [], props.onChanged)}
            </fieldset>
          </>
        )}
      </Show>
    </section>
  );
}

/**
 * On a node's old screen: where its editing now lives. A plain link, which the router still takes
 * over, so the screen renders outside a route in its tests.
 */
export function MovedToSettings(props: { group: string; message?: MessageKey }) {
  const href = () => groupHref(props.group);
  return (
    <p class="mb-4 max-w-measure rounded-token border border-line bg-surface p-3 text-sm text-ink" data-moved-to-settings={props.group}>
      {t(props.message ?? "settings.nodes.movedHere")}{" "}
      <a
        href={href()}
        class={`text-accent underline ${FOCUS_RING}`}
      >
        {t("settings.nodes.openInSettings")}
      </a>
    </p>
  );
}

/** The address of a node group in the Settings area, for the store in context. */
export const groupHref = (group: string) => nodeGroupHref(group, tenantId(), storeId());
