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
// Read-only: each setting links to where it is changed today. Saving as authored, with "changed,
// not applied" on each row, is the next step (4.2).
//
// Nothing here is personal data: setting keys, labels, values and counts.

import { useSearchParams } from "@solidjs/router";
import { createMemo, createSignal, onCleanup, Show } from "solid-js";

import { api } from "../api/client";
import type { EffectiveSetting, SettingDefinition } from "../api/schemas";
import { Banner, PageHeader, Skeleton, TextField } from "../components/ui";
import { EmptyState } from "../components/kit";
import { t } from "../i18n";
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
import { screenHref } from "../state/screens";
import { storeId, tenantId } from "../state/session";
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
  /** What the store in context runs, by key; empty with no store. */
  readonly runs: ReadonlyMap<string, EffectiveSetting["value"]>;
};

/** The calls the index makes, handed in so the read is tested without a cloud. */
export type AreaApi = Pick<typeof api, "settingsCatalogue" | "listSettingValues" | "effectiveSettings" | "previewNode">;

/**
 * Reads the register and, for one store, what it runs and what a settings publish there would
 * change; with no store, the values written at every scope. A refused preview (a role without
 * console.config.publish) costs the pending counts only.
 */
export async function readArea(calls: AreaApi, tenant: string, store: string): Promise<AreaRead> {
  const catalogue = await calls.settingsCatalogue();
  if (!store) {
    const written = await calls.listSettingValues(tenant);
    return { catalogue, nonDefault: nonDefaultWritten(catalogue, written), pending: null, gap: "store", runs: new Map() };
  }
  const [effective, preview] = await Promise.all([
    calls.effectiveSettings(tenant, store),
    calls.previewNode(tenant, store, "settings").catch(() => null),
  ]);
  return {
    catalogue,
    nonDefault: nonDefaultAtStore(catalogue, effective),
    pending: preview === null ? null : pendingFromDiff(catalogue, preview.unchanged ? null : preview.diff),
    gap: preview === null ? "unread" : null,
    runs: new Map(effective.map((row) => [row.setting_key, row.value])),
  };
}

/** A wide screen with a fine pointer: the list beside the detail. Wide where nothing can be asked. */
const LIST_DETAIL_QUERY = "(min-width: 1024px) and (pointer: fine)";

function createListDetail() {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return () => true;
  }
  const query = window.matchMedia(LIST_DETAIL_QUERY);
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
  const [params, setParams] = useSearchParams<{ group?: string; q?: string }>();
  const area = createAdminResource((tenant, store) => readArea(api, tenant, store), { scope: "tenant" });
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
    const named = params.group;
    if (named !== undefined) {
      return rows().find((row) => row.group.prefix === named) ?? null;
    }
    return wide() ? (rows()[0] ?? null) : null;
  });
  const missing = () => params.group !== undefined && area.value() !== null && query().trim() === "" && open() === null;
  const base = () => screenHref("settingsArea", tenantId(), storeId());
  const hrefOf = (prefix?: string): string => {
    const search = new URLSearchParams();
    if (prefix !== undefined) {
      search.set("group", prefix);
    }
    if (query()) {
      search.set("q", query());
    }
    const text = search.toString();
    return text ? `${base()}?${text}` : base();
  };
  const showList = () => wide() || params.group === undefined;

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
                <GroupList rows={rows()} current={open()?.group.prefix} searching={query().trim() !== ""} hrefOf={hrefOf} />
              </Show>
              <Show when={open()}>
                {(row) => (
                  <GroupDetail
                    row={row()}
                    runs={read().runs}
                    nonDefault={read().nonDefault}
                    pending={read().pending}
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
