// The Settings area's index and its group pages (UI standard v2, step 4.1;
// [ADR-0323](../../../docs/adr/0323-settings-are-authored-then-published.md)).
//
// `/settings` lists the register's settings in groups (`lib/settings-area.ts`): each group with how
// many of its settings are not at their default and how many are saved but not applied at the store
// in context, from the dry run of a settings publish there. A search box filters the groups and
// their settings by key and by label. A group's page is the same address with `?group=<prefix>`, so
// the store, the search and the group all ride in the URL and the browser's Back returns to the
// list.
//
// On a wide screen with a fine pointer the page is a list beside the open group's settings. On a
// narrow screen or a coarse pointer the list is the page, and a group opens as a page of its own with
// a way back.
//
// For an owner or an admin, who see the pending-changes bar, a setting of one field is edited in
// place and saved as authored with `publish: false`, at the place the bar's "Áp dụng cho" names
// (ADR-0323 decisions 1 and 5; step 4.2). While the area is open the bar offers only the levels its
// settings take. A row the store in context has not received says "changed, not applied", old →
// new, and offers a revert (`lib/settings-edit.ts`); «Xem & áp dụng» makes it live. A list or a
// template, and every setting for any other role, links to Shared settings, where it is changed.
//
// Below the register's groups, the node groups (`?node=<id>`, step 4.3; ADR-0331 decision 8): a
// store's form-driven config nodes, each saved as the store's draft and applied, reviewed or
// discarded on the group's page (`settings-area/NodeGroup.tsx`). A node group opens in the same place
// a register group does, and the two never open at once.
//
// Nothing here is personal data: setting keys, labels, values and counts. A draft says who saved it,
// by name, as the audit trail already does.

import { useSearchParams } from "@solidjs/router";
import { createMemo, createSignal, onCleanup, Show } from "solid-js";

import { api } from "../api/client";
import type { EffectiveSetting, SettingDefinition, WrittenSetting } from "../api/schemas";
import { Banner, PageHeader, Skeleton, TextField } from "../components/ui";
import { EmptyState } from "../components/kit";
import { t } from "../i18n";
import { mayApplyScope } from "../lib/apply-scope";
import { createAdminResource, failureOf } from "../lib/resource";
import { RequireContext } from "../lib/scoped";
import {
  countsOf,
  groupLabel,
  groupSettings,
  matchingSettings,
  nonDefaultAtStore,
  nonDefaultWritten,
  pendingFromDiff,
} from "../lib/settings-area";
import { fieldOf, pendingSettingsAt, type PendingSetting } from "../lib/pending-settings";
import { screenHref } from "../state/screens";
import { storeId, tenantId } from "../state/session";
import { listConfigDrafts } from "../api/config-drafts";
import { notePendingChange } from "../lib/apply-scope";
import { nodeGroupOf } from "../lib/node-groups";
import { createAreaEdit } from "./settings-area/edit";
import { NodeGroupDetail, NodeGroupList } from "./settings-area/NodeGroup";
import { GroupDetail } from "./settings-area/GroupDetail";
import { GroupList, type GroupRow } from "./settings-area/GroupList";

/** Why the pending counts are not shown: no store in context, or the preview could not be read. */
export type PendingGap = "store" | "unread" | null;

/** What the index reads: the register, and what one store or the tenant holds against it. */
export type AreaRead = {
  readonly catalogue: readonly SettingDefinition[];
  readonly nonDefault: ReadonlySet<string>;
  readonly pending: ReadonlySet<string> | null;
  readonly gap: PendingGap;
  /** What the store in context runs, from its published configuration, by key; empty with none. */
  readonly runs: ReadonlyMap<string, EffectiveSetting["value"]>;
  /** What the store in context resolves to from the saved values, and where from, by key. */
  readonly saved: ReadonlyMap<string, EffectiveSetting>;
  /** Each setting a settings publish at the store would change, old → new, by key. */
  readonly changes: ReadonlyMap<string, PendingSetting>;
  /** Every value written at every scope. */
  readonly written: readonly WrittenSetting[];
};

/** The calls the index makes, handed in so the read is tested without a cloud. */
export type AreaApi = Pick<
  typeof api,
  "settingsCatalogue" | "listSettingValues" | "effectiveSettings" | "previewNode" | "effectiveConfig"
>;

/**
 * Reads the register, the values written at every scope and, for one store, what it runs (its
 * published configuration), what it resolves to from the saved values, and what a settings publish
 * there would change. A refused preview (a role without console.config.publish) costs what is
 * pending only; a store never published runs nothing yet.
 */
export async function readArea(calls: AreaApi, tenant: string, store: string): Promise<AreaRead> {
  const [catalogue, written] = await Promise.all([calls.settingsCatalogue(), calls.listSettingValues(tenant)]);
  if (!store) {
    const nonDefault = nonDefaultWritten(catalogue, written);
    return { catalogue, nonDefault, pending: null, gap: "store", runs: new Map(), saved: new Map(), changes: new Map(), written };
  }
  const [effective, preview, published] = await Promise.all([
    calls.effectiveSettings(tenant, store),
    calls.previewNode(tenant, store, "settings").catch(() => null),
    calls.effectiveConfig(tenant, store).catch(() => null),
  ]);
  const diff = preview === null || preview.unchanged ? null : preview.diff;
  const changes = pendingSettingsAt(catalogue, store, diff, published, effective);
  return {
    catalogue,
    nonDefault: nonDefaultAtStore(catalogue, effective),
    pending: preview === null ? null : pendingFromDiff(catalogue, diff),
    gap: preview === null ? "unread" : null,
    runs: published === null ? new Map() : new Map(catalogue.map((row) => [row.setting_key, runningValue(published, row)])),
    saved: new Map(effective.map((row) => [row.setting_key, row])),
    changes: new Map(changes.map((row) => [row.setting.setting_key, row])),
    written,
  };
}

/** What a store's published configuration holds for `setting`, or its default. */
function runningValue(published: unknown, setting: SettingDefinition): EffectiveSetting["value"] {
  return (fieldOf(published, setting) ?? setting.default ?? null) as EffectiveSetting["value"];
}

/**
 * A store's drafts, for the node groups, read again after a save, an apply or a discard, which also
 * tells the pending-changes bar to look again. A read that fails is `unread`, never "no draft": a save
 * over a draft nobody was shown would replace it.
 */
function createAreaDrafts() {
  const drafts = createAdminResource(
    (tenant, store) => (store ? listConfigDrafts(tenant, store) : Promise.resolve(null)),
    { scope: "tenant" },
  );
  const draftsChanged = () => {
    void drafts.refetch();
    notePendingChange();
  };
  const unread = () => {
    const reason = failureOf(drafts);
    return reason === "" ? null : { reason, retry: () => void drafts.refetch() };
  };
  return { drafts, unread, draftsChanged };
}

/**
 * A screen at least `lg` wide (`--breakpoint-lg`, `app.css`) with a fine pointer: the list beside the
 * detail. Wide where nothing can be asked: no `matchMedia`, or the token reading empty (the
 * stylesheet not applied, a test DOM without it), where "(min-width: )" would never match and the
 * area would be the list alone on a desktop. Restating 64rem here instead is the copy the token
 * removed.
 */
function createListDetail() {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return () => true;
  }
  const lg = getComputedStyle(document.documentElement).getPropertyValue("--breakpoint-lg").trim();
  if (!lg) {
    return () => true;
  }
  const query = window.matchMedia(`(min-width: ${lg}) and (pointer: fine)`);
  const [wide, setWide] = createSignal(query.matches);
  const onChange = (event: MediaQueryListEvent) => setWide(event.matches);
  query.addEventListener("change", onChange);
  onCleanup(() => query.removeEventListener("change", onChange));
  return wide;
}

export function SettingsArea() {
  return (
    <div>
      <PageHeader title={t("settings.area.title")} description={t("settings.area.description")} />
      <RequireContext need="tenant">
        <AreaBody />
      </RequireContext>
    </div>
  );
}

function AreaBody() {
  const [params, setParams] = useSearchParams<{ group?: string; node?: string; q?: string }>();
  const { drafts, unread, draftsChanged } = createAreaDrafts();
  const openNode = createMemo(() => nodeGroupOf(params.node));
  const area = createAdminResource((tenant, store) => readArea(api, tenant, store), { scope: "tenant" });
  const edit = createAreaEdit(() => area.value()?.catalogue ?? [], () => area.refetch());
  const wide = createListDetail();
  const query = () => params.q ?? "";

  const rows = createMemo<GroupRow[]>(() => {
    const read = area.value();
    if (read === null) {
      return [];
    }
    return groupSettings(read.catalogue)
      .map((group) => ({
        group,
        label: groupLabel(group.prefix),
        counts: countsOf(group, read.nonDefault, read.pending),
        matches: matchingSettings(group, query()),
      }))
      .filter((row) => query().trim() === "" || row.matches.length > 0);
  });
  // The open group: the one the URL names, else on a wide screen the first one listed.
  const open = createMemo(() => {
    if (openNode() !== null) {
      return null;
    }
    const named = params.group;
    if (named !== undefined) {
      return rows().find((row) => row.group.prefix === named) ?? null;
    }
    return wide() ? (rows()[0] ?? null) : null;
  });
  const missing = () => params.group !== undefined && area.value() !== null && query().trim() === "" && open() === null;
  const base = () => screenHref("settingsArea", tenantId(), storeId());
  const hrefOf = (prefix?: string, node?: string): string => {
    const search = new URLSearchParams();
    if (prefix !== undefined) {
      search.set("group", prefix);
    }
    if (node !== undefined) {
      search.set("node", node);
    }
    if (query()) {
      search.set("q", query());
    }
    const text = search.toString();
    return text ? `${base()}?${text}` : base();
  };
  const showList = () => wide() || (params.group === undefined && openNode() === null);

  return (
    <Show when={area.value()} fallback={<AreaLoading failure={failureOf(area)} />}>
      {(read) => (
        <div class="flex flex-col gap-4">
          <div class="max-w-md">
            <TextField
              type="search"
              label={t("settings.area.search")}
              hint={t("settings.area.searchHint")}
              value={query()}
              onInput={(text) => setParams({ q: text || undefined }, { replace: true })}
            />
          </div>
          <PendingGapNote gap={read().gap} />
          <Show when={missing()}>
            <Banner tone="danger" message={t("settings.area.groupMissing", { group: params.group ?? "" })} />
          </Show>
          <Show when={rows().length > 0} fallback={<NoSettings query={query()} />}>
            <div class={wide() ? "grid grid-cols-[minmax(16rem,22rem)_1fr] items-start gap-6" : "flex flex-col gap-4"}>
              <Show when={showList()}>
                <div class="flex flex-col gap-4">
                  <GroupList rows={rows()} current={open()?.group.prefix} searching={query().trim() !== ""} hrefOf={hrefOf} />
                  <NodeGroupList current={openNode()?.id} drafts={drafts.value()} unread={unread()} hrefOf={(id) => hrefOf(undefined, id)} />
                </div>
              </Show>
              <Show when={openNode()}>
                {(group) => <NodeGroupDetail group={group()} drafts={drafts.value()} unread={unread()} onChanged={draftsChanged} backHref={wide() ? undefined : hrefOf()} />}
              </Show>
              <Show when={open()}>
                {(row) => (
                  <GroupDetail
                    row={row()}
                    read={read()}
                    edit={mayApplyScope() ? edit : null}
                    names={edit.names}
                    backHref={wide() ? undefined : hrefOf()}
                    editHref={screenHref("settings", tenantId(), storeId())}
                  />
                )}
              </Show>
            </div>
          </Show>
        </div>
      )}
    </Show>
  );
}

function AreaLoading(props: { failure: string }) {
  return (
    <Show when={props.failure} fallback={<Skeleton label={t("common.loading")} rows={6} />}>
      <Banner tone="danger" message={props.failure} />
    </Show>
  );
}

function PendingGapNote(props: { gap: PendingGap }) {
  return (
    <Show when={props.gap}>
      {(gap) => (
        <p class="max-w-measure text-sm text-ink-muted">
          {gap() === "store" ? t("settings.area.pendingNeedsStore") : t("settings.area.pendingUnread")}
        </p>
      )}
    </Show>
  );
}

function NoSettings(props: { query: string }) {
  return (
    <EmptyState
      title={props.query.trim() ? t("settings.area.noMatch", { query: props.query }) : t("settings.area.empty")}
    />
  );
}
