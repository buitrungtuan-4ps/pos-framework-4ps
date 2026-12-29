// The publish centre — config releases
// ([ADR-0125](../../../docs/adr/0125-a-release-is-one-decision-many-writes.md)), on the authoring
// kit ([ADR-0121](../../../docs/adr/0121-one-way-to-author-an-entity.md)).
//
// # What this screen is for
//
// A Tết menu is not one node. It is a menu, the tax rates it prices against, the campaigns that
// discount it, the reason codes the staff void it with, and the layout that shows it — five to nine
// nodes, to forty stores, all switching on together. Before this screen that was forty-five to
// eighty separate publishes, each with its own button, each landing whenever the operator got to it
// (findings F8 / F9 / F10). This is the one place that names the set, times it, and reports it.
//
// # Why the grid is the point, not the button
//
// A release fans out to one `scheduled_publishes` row per (node, store) pair, and those rows fail
// individually. A screen that could only say "done" or "failed" would be useless at forty stores:
// what an operator needs at 04:05 on Monday is the two shops that did not take it. So the detail
// leads with the node × store grid, and a pair carries the reason it last could not apply — a
// failed pair is still *pending*, because the activator retries it.
//
// # Why the moment is two fields and not one
//
// "Monday 04:00 at each store" is not a time. It is one instant per timezone, and a fleet spanning
// Ho Chi Minh City and Tokyo has a two-hour spread (finding F17). The wall-clock form lets the
// operator say what they mean and be shown the forty instants it resolved to; the instant form is
// the escape hatch for a store whose locale nobody has published yet, which the wall-clock form
// refuses **by name** rather than quietly assuming UTC.
//
// Everything here is operational metadata: release names, node keys, store ids and publish
// outcomes. No customer or employee identifier passes through this screen.

import { useSearchParams } from "@solidjs/router";
import { createMemo, createSignal, For, Show } from "solid-js";

import { api } from "../api/client";
import { type MessageKey, t } from "../i18n";
import { apiMessage } from "../lib/errors";
import { formatInstant, formatInstantIn } from "../lib/format";
import { RELEASE_GROUP_PARAM, RELEASE_NODE_PARAM } from "../lib/publish-copy";
import { NODE_KINDS, releaseNodes } from "../lib/release-nodes";
import { ContentFields } from "./releases/ContentFields";
import { NewRelease } from "./releases/NewRelease";
import { createAdminResource, failureOf } from "../lib/resource";
import { onScopedContext, RequireContext } from "../lib/scoped";
import { tenantId } from "../state/session";
import {
  Banner,
  Button,
  Card,
  MultiComboboxField,
  PageHeader,
  StatusBadge,
} from "../components/ui";
import {
  type Column,
  ConfirmDialog,
  DataTable,
  EmptyState,
  FormPanel,
  TechnicalDetails,
} from "../components/kit";
import { type EntityCrud, useEntityCrud } from "../lib/entity-crud";
import { toast } from "../components/Toast";
import type {
  Release,
  ReleasePair,
  ReleaseReport,
  ReleaseNode,
  ReleaseStatus,
  ScheduledPublishStatus,
} from "../api/schemas";
import { technicalColumn } from "../components/technical-column";
import { chainStores } from "../lib/registry";

/** How each release state is drawn. `partial` is danger; `applied` is the only unqualified good. */
const STATUS_TONE: Record<ReleaseStatus, "active" | "archived" | "neutral" | "danger"> = {
  draft: "archived",
  scheduled: "neutral",
  applying: "neutral",
  applied: "active",
  partial: "danger",
};

const STATUS_LABEL: Record<ReleaseStatus, MessageKey> = {
  draft: "releases.status.draft",
  scheduled: "releases.status.scheduled",
  applying: "releases.status.applying",
  applied: "releases.status.applied",
  partial: "releases.status.partial",
};

/**
 * How each pair is drawn.
 *
 * `pending` is neutral rather than a warning even when it carries a failure: the activator will try
 * again, and colouring a retry as a loss teaches an operator to intervene in something that is
 * about to fix itself. The reason is shown as text beside it, which is the honest weight.
 */
const PAIR_TONE: Record<ScheduledPublishStatus, "active" | "archived" | "neutral"> = {
  pending: "neutral",
  applied: "active",
  cancelled: "archived",
};

const PAIR_LABEL: Record<ScheduledPublishStatus, MessageKey> = {
  pending: "releases.pair.pending",
  applied: "releases.pair.applied",
  cancelled: "releases.pair.cancelled",
};

/** A release's moment, in the operator's own words. */
function momentOf(release: Release): string {
  if (release.wall_clock_date && release.wall_clock_time) {
    return t("releases.momentLocal", {
      date: release.wall_clock_date,
      time: release.wall_clock_time,
    });
  }
  if (release.instant_at_ms !== null) {
    return formatInstant(release.instant_at_ms);
  }
  return t("releases.momentNone");
}

/** Asks before a release is cancelled: nothing schedules its stores again but a person, one by one. */
function CancelRelease(props: { crud: EntityCrud<Release>; onCancelled: (report: ReleaseReport) => void }) {
  const cancel = async (release: Release) => {
    await props.crud.run(async () => {
      const report = await api.cancelRelease(tenantId(), release.release_id);
      toast.ok(t("releases.cancelled", { name: report.release.name }));
      props.onCancelled(report);
    });
  };
  return (
    <ConfirmDialog
      open={props.crud.mode() === "confirming"}
      title={t("releases.cancelTitle", { name: props.crud.subject()?.name ?? "" })}
      message={t("releases.cancelMessage")}
      confirmLabel={t("releases.cancel")}
      // "Cancel" would read as the act itself here.
      cancelLabel={t("releases.keep")}
      closeLabel={t("action.close")}
      danger
      busy={props.crud.saving()}
      error={props.crud.error()}
      onConfirm={() => {
        const release = props.crud.subject();
        if (release) void cancel(release);
      }}
      onCancel={props.crud.close}
    />
  );
}

export function Releases() {
  // A publish bar can hand this screen a node — "Tax rates is ready to go into a release" (L1). It is
  // remembered rather than acted on: the node is chosen when a release is *scheduled*, which is also
  // when it is snapshotted, so the honest thing is to pre-tick it there rather than to invent a
  // release around it here.
  const [searchParams] = useSearchParams();
  const arrivedWith = () => {
    const asked = searchParams[RELEASE_NODE_PARAM];
    const node = Array.isArray(asked) ? asked[0] : asked;
    return node && NODE_KINDS.some((known) => known.key === node) ? node : "";
  };

  const arrivedGroup = () => {
    const asked = searchParams[RELEASE_GROUP_PARAM];
    return (Array.isArray(asked) ? asked[0] : asked) ?? "";
  };

  // The releases, the cohorts they may be aimed at, and the store registry as one state: a grid
  // that got the pairs but not the registry names forty shops in ULIDs.
  const centre = createAdminResource(
    async (tenant) => {
      const [releases, groups, stores] = await Promise.all([
        api.listReleases(tenant),
        api.listStoreGroups(tenant),
        chainStores(api, tenant),
      ]);
      return { releases, groups, stores };
    },
    { scope: "tenant" },
  );
  const rows = () => centre.value()?.releases ?? null;
  const groups = () => centre.value()?.groups ?? [];
  const stores = () => centre.value()?.stores ?? [];

  // Three independent lifecycles (ADR-0121 §3): naming a release must not grey out the schedule,
  // and one slow schedule must not disable the list.
  const [creating, setCreating] = createSignal(Boolean(arrivedGroup()));
  const scheduling = useEntityCrud<Release>();
  const cancelling = useEntityCrud<Release>();
  const [error, setError] = createSignal("");

  // The schedule form.
  const [nodes, setNodes] = createSignal<string[]>([]);
  const [menuId, setMenuId] = createSignal("");
  const [explicitStores, setExplicitStores] = createSignal<string[]>([]);
  const [sourceStore, setSourceStore] = createSignal("");
  const [menus, setMenus] = createSignal<{ value: string; label: string }[]>([]);
  const [capabilityKeys, setCapabilityKeys] = createSignal<string[]>([]);

  // The report the screen is showing. The deliverable, not the button.
  const [report, setReport] = createSignal<ReleaseReport | null>(null);

  // Pre-index stores and groups into maps using createMemo for O(1) lookups instead of O(N) linear scans.
  const storeMap = createMemo(() => new Map(stores().map((row) => [row.store_id, row])));
  const groupMap = createMemo(() => new Map(groups().map((row) => [row.group_id, row])));

  const storeName = (id: string) => storeMap().get(id)?.name ?? id;
  const groupName = (id: string) => groupMap().get(id)?.name ?? id;
  const nodeLabel = (key: string) => {
    const known = NODE_KINDS.find((node) => node.key === key);
    return known ? t(known.label) : key;
  };

  /**
   * What is still coming, soonest first — the calendar half of this screen (L2).
   *
   * A list ordered by the moment rather than a month grid, and by the *stated* moment rather than a
   * converted one: a wall-clock release has no single instant to place on a calendar square, which
   * is the same reason the table prints "04:00, each shop's own clock". Drafts are in, because a
   * release nobody has timed is exactly the one an operator forgets.
   */
  const upcoming = createMemo(() =>
    (rows() ?? [])
      .filter((row) => row.status !== "applied" && row.status !== "partial")
      .slice()
      .sort((left, right) => momentOf(left).localeCompare(momentOf(right))),
  );

  const storeOptions = createMemo(() =>
    stores()
      .filter((row) => row.status === "active")
      .map((row) => ({ value: row.store_id, label: row.name, keywords: [row.store_id] })),
  );

  const groupOptions = createMemo(() =>
    groups()
      .filter((row) => row.status === "active")
      .map((row) => ({ value: row.group_id, label: row.name, keywords: [row.group_id] })),
  );

  // Single-pass O(P) stats calculation for report pairs instead of 3 separate O(P) filter passes.
  const pairStats = createMemo(() => {
    const rep = report();
    if (!rep) return { applied: 0, pending: 0, cancelled: 0 };
    let applied = 0;
    let pending = 0;
    let cancelled = 0;
    for (const pair of rep.pairs) {
      if (pair.status === "applied") applied++;
      else if (pair.status === "pending") pending++;
      else if (pair.status === "cancelled") cancelled++;
    }
    return { applied, pending, cancelled };
  });

  // The pickers' options, best effort: a failure costs the operator a picker, not the screen.
  const loadOptions = () => {
    void api
      .listMenus(tenantId())
      .then((list) => setMenus(list.map((menu) => ({ value: menu.menu_id, label: menu.name }))))
      .catch(() => setMenus([]));
    void api
      .capabilityCatalogue()
      .then((catalogue) => setCapabilityKeys(catalogue.flags.map((flag) => flag.key)))
      .catch(() => setCapabilityKeys([]));
  };
  onScopedContext("tenant", loadOptions);

  const openDraft = () => {
    setError("");
    setCreating(true);
  };

  const openSchedule = (release: Release) => {
    setNodes(arrivedWith() ? [arrivedWith()] : []);
    setMenuId("");
    setSourceStore("");
    setExplicitStores([]);
    setError("");
    scheduling.edit(release);
  };

  const submitSchedule = () => {
    const release = scheduling.subject();
    if (!release) {
      return;
    }
    // Aimed at neither a cohort nor a store list is the one shape the server cannot resolve, and
    // the operator is the only one who knows which they meant.
    if (!release.target_group_id && explicitStores().length === 0) {
      scheduling.refuse(t("releases.targetRequired"));
      return;
    }
    void scheduling
      .run(async () => {
        const carried = await releaseNodes(
          { nodes: nodes(), menuId: menuId(), sourceStore: sourceStore() },
          tenantId(),
          capabilityKeys(),
        );
        if ("refusal" in carried) {
          throw new Error(t(carried.refusal));
        }
        const scheduled = await api.scheduleRelease(
          tenantId(),
          release.release_id,
          carried.nodes as ReleaseNode[],
          explicitStores().length > 0 ? explicitStores() : undefined,
        );
        setReport(scheduled);
        toast.ok(
          t("releases.scheduled", {
            name: scheduled.release.name,
            pairs: String(scheduled.pairs.length),
          }),
        );
      })
      .then((saved) => {
        if (saved) {
          void centre.refetch();
        }
      });
  };

  const openReport = (release: Release) => {
    setError("");
    void api
      .readRelease(tenantId(), release.release_id)
      .then(setReport)
      .catch((cause: unknown) => setError(apiMessage(cause)));
  };

  const columns = (): Column<Release>[] => [
    {
      key: "name",
      header: t("releases.name"),
      cell: (row) => (
        <div>
          <div>{row.name}</div>
          <Show when={row.target_group_id}>
            {(group) => (
              <div class="text-sm text-ink-muted">
                {t("releases.aimedAt", { group: groupName(group()) })}
              </div>
            )}
          </Show>
        </div>
      ),
      sortValue: (row) => row.name,
    },
    {
      key: "moment",
      header: t("releases.moment"),
      cell: (row) => momentOf(row),
      sortValue: (row) => row.wall_clock_date ?? String(row.instant_at_ms ?? 0),
    },
    {
      key: "standing",
      header: t("releases.standing"),
      cell: (row) => (
        <StatusBadge tone={STATUS_TONE[row.status]} label={t(STATUS_LABEL[row.status])} />
      ),
      sortValue: (row) => row.status,
    },
    {
      key: "actions",
      header: t("releases.actions"),
      cell: (row) => (
        <div class="flex flex-wrap gap-2">
          <Button variant="ghost" onClick={() => openReport(row)}>
            {t("releases.viewReport")}
          </Button>
          <Show when={row.status === "draft"}>
            {/* An ellipsis because it opens the form rather than scheduling: the submit inside says
                "Schedule", and two controls on one screen reading the same word is one of them
                lying about what it does. */}
            <Button onClick={() => openSchedule(row)}>{t("releases.schedule")}</Button>
          </Show>
          <Show when={row.status === "draft" || row.status === "scheduled"}>
            <Button variant="ghost" onClick={() => cancelling.confirm(row)}>
              {t("releases.cancel")}
            </Button>
          </Show>
        </div>
      ),
    },
    technicalColumn((row) => row.release_id, t("releases.id")),
  ];

  /** One pair of the node × store grid. */
  const pairRow = (pair: ReleasePair) => (
    <li class="flex flex-wrap items-center gap-2 rounded-token border border-line bg-surface-raised px-3 py-2">
      <StatusBadge tone={PAIR_TONE[pair.status]} label={t(PAIR_LABEL[pair.status])} />
      <span class="text-sm text-ink">{storeName(pair.store_id)}</span>
      <span class="text-sm text-ink-muted">{nodeLabel(pair.node)}</span>
      <span class="text-sm text-ink-muted">
        {formatInstantIn(pair.effective_at_ms, pair.resolved_timezone)}
      </span>
      <Show when={pair.failure}>
        {(reason) => <span class="text-sm text-danger">{reason()}</span>}
      </Show>
      <Show when={pair.applied_version_id}>
        {(version) => (
          <TechnicalDetails label={t("common.technicalDetails")}>{version()}</TechnicalDetails>
        )}
      </Show>
    </li>
  );

  return (
    <div>
      <PageHeader title={t("releases.title")} description={t("releases.description")} />
      <RequireContext need="tenant">
        <Card
          title={t("releases.list")}
          actions={
            <Button data-step="openDraft" onClick={openDraft}>
              {t("releases.new")}
            </Button>
          }
        >
          <Show when={arrivedWith()}>
            {(node) => (
              <Banner tone="ok" message={t("releases.fromNode", { node: nodeLabel(node()) })} />
            )}
          </Show>
          <Show when={error()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
          <Show when={failureOf(centre)}>
            {(message) => <Banner tone="danger" message={message()} />}
          </Show>
          <Show when={rows()}>
            {(loaded) => (
              <DataTable
                columns={columns()}
                rows={loaded()}
                searchText={(row) => row.name}
                pageSize={12}
                empty={
                  <EmptyState
                    title={t("releases.emptyTitle")}
                    description={t("releases.emptyBody")}
                    action={<Button onClick={openDraft}>{t("releases.new")}</Button>}
                  />
                }
              />
            )}
          </Show>
        </Card>

        <Card title={t("releases.upcoming")}>
          <Show
            when={upcoming().length > 0}
            fallback={<p class="text-sm text-ink-muted">{t("releases.upcomingEmpty")}</p>}
          >
            <ul class="flex flex-col gap-1">
              <For each={upcoming()}>
                {(row) => (
                  <li class="flex flex-wrap items-center gap-2 rounded-token border border-line bg-surface-raised px-3 py-2">
                    <span class="text-sm text-ink-muted tabular-nums">{momentOf(row)}</span>
                    <span class="text-sm text-ink">{row.name}</span>
                    <StatusBadge tone={STATUS_TONE[row.status]} label={t(STATUS_LABEL[row.status])} />
                  </li>
                )}
              </For>
            </ul>
          </Show>
        </Card>

        <Show when={report()}>
          {(shown) => (
            <Card title={t("releases.reportTitle", { name: shown().release.name })}>
              {/* The flow's outcome: a release answers per shop, so the report is the point. */}
              <p data-outcome="release-report" class="text-sm text-ink">
                {t("releases.reportSummary", {
                  pairs: String(shown().pairs.length),
                  applied: String(pairStats().applied),
                  pending: String(pairStats().pending),
                  cancelled: String(pairStats().cancelled),
                })}
              </p>
              <Show
                when={shown().pairs.length > 0}
                fallback={
                  <EmptyState
                    title={t("releases.noPairsTitle")}
                    description={t("releases.noPairsBody")}
                  />
                }
              >
                <ul class="flex flex-col gap-1">
                  <For each={shown().pairs}>{pairRow}</For>
                </ul>
              </Show>
            </Card>
          )}
        </Show>

        <Show when={creating()}>
          <NewRelease
            tenant={tenantId()}
            groups={groupOptions()}
            stores={storeOptions()}
            menus={menus()}
            capabilityKeys={capabilityKeys()}
            initialGroup={arrivedGroup()}
            initialNode={arrivedWith()}
            onDone={(scheduled) => {
              setCreating(false);
              setReport(scheduled);
              void centre.refetch();
            }}
            onCancel={() => setCreating(false)}
          />
        </Show>

        <CancelRelease crud={cancelling} onCancelled={(report) => (setReport(report), void centre.refetch())} />

        <FormPanel
          crud={scheduling}
          createTitle={t("releases.scheduleTitle")}
          editTitle={t("releases.scheduleTitle")}
          submitLabel={t("releases.scheduleNow")}
          onSubmit={submitSchedule}
          dirty={() => nodes().length > 0}
        >
          <ContentFields
            nodes={nodes()}
            setNodes={setNodes}
            menuId={menuId()}
            setMenuId={setMenuId}
            sourceStore={sourceStore()}
            setSourceStore={setSourceStore}
            menus={menus()}
            stores={storeOptions()}
          />
          <Show
            when={scheduling.subject()?.target_group_id}
            fallback={
              <MultiComboboxField
                label={t("releases.stores")}
                values={explicitStores()}
                options={storeOptions()}
                onChange={setExplicitStores}
                searchLabel={t("releases.searchStores")}
                emptyLabel={t("picker.noMatch")}
                removeLabel={t("picker.remove")}
                hint={t("releases.storesHint")}
              />
            }
          >
            {(group) => (
              <p class="text-sm text-ink-muted">
                {t("releases.expandsCohort", { group: groupName(group()) })}
              </p>
            )}
          </Show>
        </FormPanel>
      </RequireContext>
    </div>
  );
}
