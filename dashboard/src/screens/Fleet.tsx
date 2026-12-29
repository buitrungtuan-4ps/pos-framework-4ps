// Fleet liveness + background-task health (ADR-0068, Track O1 slice 5). One operational glance: which
// stores are online, whether each is on the current config, how deep its order-relay backlog is — and,
// above the fleet, whether the cloud's own background loops are alive and keeping up. Read-only and
// tenant-scoped (the fleet) plus a fleet-wide health strip; it polls so the answer stays current
// without a manual refresh.

import { createSignal, For, Show } from "solid-js";

import { api, ApiError } from "../api/client";
import type { AdmittedDevice, FleetStore, StoreArchive, TaskHealthEntry } from "../api/schemas";
import { t, type MessageKey } from "../i18n";
import { formatCount, formatRelativeAge } from "../lib/format";
import { configVerdict, onlineVerdict, type Tone } from "../lib/posture";
import { createAdminResource, failureOf } from "../lib/resource";
import { RequireContext } from "../lib/scoped";
import { tenantId } from "../state/session";
import { Banner, Button, Card, PageHeader, Skeleton, StatusBadge } from "../components/ui";
import {
  type Column,
  ConfirmDialog,
  DataTable,
  Drawer,
  EmptyState,
  TechnicalDetails,
} from "../components/kit";
import { toast } from "../components/Toast";
import { AuditTrail } from "../components/AuditTrail";
import { CellPanel } from "../components/CellPanel";
import { HqCellsPanel } from "../components/HqCellsPanel";
import { apiMessage } from "../lib/errors";
import { diskColumn } from "./fleet/disk-column";
import { packageColumns } from "./fleet/package-columns";
import { technicalColumn } from "../components/technical-column";

/** How often the view re-reads the fleet and health, so "online" and "last seen" stay current. */
const POLL_MS = 15_000;

/** Friendly labels for the background loops the health endpoint reports; an unmapped task name (a
 *  loop added later) shows verbatim rather than a blank. */
const TASK_LABELS: Record<string, MessageKey> = {
  rollup_projector: "fleet.task.rollupProjector",
  retention: "fleet.task.retention",
  webhook_dispatcher: "fleet.task.webhookDispatcher",
  einvoice_submitter: "fleet.task.einvoiceSubmitter",
  alert_evaluator: "fleet.task.alertEvaluator",
  archive_retention: "fleet.task.archiveRetention",
  scheduled_publish_activator: "fleet.task.scheduledPublishActivator",
};

function taskLabel(task: string): string {
  const key = TASK_LABELS[task];
  return key ? t(key) : task;
}

/** Friendly labels for the three edge placements (ADR-0110). Same shape and same fallback rule as
 *  TASK_LABELS above: a token this build does not know shows verbatim rather than blank, which is
 *  what a console older than its server should do. */
const PLACEMENT_LABELS: Record<string, MessageKey> = {
  EDGE_PLACEMENT_IN_STORE: "fleet.placement.inStore",
  EDGE_PLACEMENT_HOSTED_BY_OPERATOR: "fleet.placement.hostedByOperator",
  EDGE_PLACEMENT_HOSTED_BY_PLATFORM: "fleet.placement.hostedByPlatform",
};

function placementLabel(token: string): string {
  const key = PLACEMENT_LABELS[token];
  return key ? t(key) : token;
}

/** A background loop's health as a badge: its tone, and its words. */
const healthTone = (entry: TaskHealthEntry): "active" | "disabled" =>
  entry.healthy ? "active" : "disabled";
const healthLabel = (entry: TaskHealthEntry) =>
  entry.healthy ? t("fleet.healthy") : t("fleet.unhealthy");

/** The age, in whole seconds, of a Unix-ms instant against the browser clock (clamped at zero). */
function ageSeconds(atMs: number): number {
  return Math.max(0, (Date.now() - atMs) / 1000);
}

/** How long ago the store was last heard from, or that it never was. */
function lastSeen(row: FleetStore): string {
  return row.last_seen_at_ms === null
    ? t("fleet.never")
    : formatRelativeAge(ageSeconds(row.last_seen_at_ms));
}

export function Fleet() {
  // The fleet and the background-task health as one state, on an interval, revalidated on focus.
  // This is the screen an operator opens during an incident, so it keeps itself true without being
  // asked — and the staleness bound means alt-tabbing back costs one request, not one per tab.
  const fleet = createAdminResource(
    async (tenant) => {
      // Independent reads (fleet is tenant-scoped, health is fleet-wide), so fetch them together.
      const [stores, health] = await Promise.all([api.listFleet(tenant), api.taskHealth()]);
      return { stores, health };
    },
    { scope: "tenant", intervalMs: POLL_MS, revalidateOnFocus: true },
  );
  const stores = () => fleet.value()?.stores ?? null;
  const health = () => fleet.value()?.health ?? null;
  const [selected, setSelected] = createSignal<FleetStore | null>(null);
  // The lease bump (ADR-0108) is the one destructive act on this screen: it supersedes whatever box
  // holds the store's current generation, which stops it taking updates. It therefore asks for the
  // store's name typed out, the same guard the other irreversible actions use.
  const [bumping, setBumping] = createSignal<FleetStore | null>(null);
  const [bumpBusy, setBumpBusy] = createSignal(false);
  // Closing a handover by hand (ADR-0110). Settling is an *attestation* — a person saying they read
  // a powered-off machine's outbox — and retiring is a decision to stop paying for it. Both are
  // audited with the acting admin's name against them, so both ask before they run.
  const [settling, setSettling] = createSignal<FleetStore | null>(null);
  const [retiring, setRetiring] = createSignal<FleetStore | null>(null);
  const [handoverBusy, setHandoverBusy] = createSignal(false);
  // Which devices the store itself admitted (ADR-0118 §4). Loaded when the drawer opens rather than
  // with the fleet listing: it is a second read per store, and the fleet view polls — so fetching it
  // for every row would multiply a 15-second poll by the size of the fleet to answer a question
  // nobody asked. `null` is "not read yet", which the drawer renders differently from an empty
  // roster, because a store that has admitted nothing and a store we have not asked about are not
  // the same answer.
  const [admitted, setAdmitted] = createSignal<AdmittedDevice[] | null>(null);
  const [admittedError, setAdmittedError] = createSignal("");
  // The till the operator has asked to retire, held until they type its id (ADR-0118 §6). A
  // separate signal from `selected()` because the drawer stays open behind the dialog, and from
  // `retiring` above, which retires a whole STORE from the fleet — a different act entirely.
  const [retiringDevice, setRetiringDevice] = createSignal<AdmittedDevice | null>(null);
  const [retireDeviceBusy, setRetireDeviceBusy] = createSignal(false);
  // What this store has archived (ADR-0124). Read with the drawer for the same reason the roster
  // above is: it is a second read per store, and asking it for every row on a 15-second poll would
  // answer a question nobody opened. `null` is "not read yet" and renders differently from an
  // empty list, because "we have not asked" and "this shop has never backed up" are very
  // different things to tell an operator.
  const [archives, setArchives] = createSignal<StoreArchive[] | null>(null);
  const [archivesError, setArchivesError] = createSignal("");

  // Reads (or re-reads) one store's admitted-device roster into the drawer.
  //
  // Called on open and again after a retirement: the 15-second poll replaces `stores()`, but
  // `selected()` holds a snapshot of one row, so the open drawer does not refresh from it. Without
  // this explicit re-read the till an operator just retired would still show as live.
  const loadAdmitted = (storeId: string) => {
    setAdmitted(null);
    setAdmittedError("");
    const tenant = tenantId();
    if (!tenant) {
      return;
    }
    void api
      .admittedDevices(tenant, storeId)
      .then(setAdmitted)
      // A roster that cannot be read must not take the drawer down with it: the liveness the rest of
      // this panel shows is what an operator opened it for, and it is already loaded.
      .catch((failure: unknown) =>
        setAdmittedError(
          failure instanceof ApiError ? failure.message : t("fleet.admittedUnavailable"),
        ),
      );
  };

  // Reads one store's archive index into the drawer.
  const loadArchives = (storeId: string) => {
    setArchives(null);
    setArchivesError("");
    const tenant = tenantId();
    if (!tenant) {
      return;
    }
    void api
      .storeArchives(tenant, storeId)
      .then((answer) => setArchives(answer.archives))
      // Same posture as the roster: a backup list that will not load must not take the liveness
      // panel down with it. It degrades to a banner and everything else still renders.
      .catch((failure: unknown) =>
        setArchivesError(
          failure instanceof ApiError ? failure.message : t("fleet.archivesUnavailable"),
        ),
      );
  };

  // Opens the detail drawer for a store and reads the two per-store answers it carries.
  const openDetail = (store: FleetStore) => {
    setSelected(store);
    loadAdmitted(store.store_id);
    loadArchives(store.store_id);
  };

  // Publishes one till onto the store's deny-list. The store carries it out on its next config
  // pull, so the roster is re-read rather than patched in place — and the toast says "published",
  // not "retired", because a `200` here is not proof the store applied it.
  const retireDevice = async (device: AdmittedDevice) => {
    const tenant = tenantId();
    const store = selected();
    if (!tenant || !store) {
      return;
    }
    setRetireDeviceBusy(true);
    try {
      await api.revokeDevice(tenant, store.store_id, device.local_device_id);
      setRetiringDevice(null);
      toast.ok(t("fleet.retirePublished"));
      loadAdmitted(store.store_id);
    } catch (caught) {
      fail(caught);
    } finally {
      setRetireDeviceBusy(false);
    }
  };

  /** A write that failed, said out loud. The *read*'s refusal is `failureOf(fleet)`. */
  const fail = (caught: unknown) => {
    toast.error(apiMessage(caught));
  };

  // The hub's posture rules (`lib/posture.ts`), not the raw booleans: a store that has never been
  // installed is "not installed yet", not "offline", and a store nobody has published to is
  // "nothing published", not "behind". The fleet table read the two flags directly and so said the
  // opposite of the hub about the same shop, on the screen an operator opens during an incident.
  const badgeTone = (tone: Tone): "active" | "danger" | "neutral" => {
    switch (tone) {
      case "ok":
        return "active";
      case "attention":
        return "danger";
      default:
        return "neutral";
    }
  };
  const onlineBadge = (row: FleetStore) => {
    const verdict = onlineVerdict(row);
    return <StatusBadge tone={badgeTone(verdict.tone)} label={t(verdict.headline)} />;
  };

  // Beside the presence badge, never on a settings page: a store's mode decides what its silence
  // *means*, so it belongs where somebody reads that silence during an incident (ADR-0110).
  // In-store is the fleet's norm and gets no badge — marking every store would say nothing. `null`
  // also gets none: it means the store has never been bumped, or the server could not read its
  // token, and the console is not the place that difference is resolved.
  const placementBadge = (row: FleetStore) => (
    <Show
      when={
        row.edge_placement && row.edge_placement !== "EDGE_PLACEMENT_IN_STORE"
          ? row.edge_placement
          : undefined
      }
    >
      {(token) => (
        <span class="inline-flex items-center gap-1">
          <StatusBadge tone="neutral" label={placementLabel(token())} />
          {/* Where that machine is (ADR-0114). Shown on the row because the question is asked while
              somebody has this page open — but *not* compared here: the comparison needs the
              store's own configuration, and one load per row is work that grows with the fleet.
              The row links into the store, which is the screen that can answer it. */}
          <Show when={row.region_country}>
            {(code) => (
              <span class="text-xs text-ink-muted">
                {row.region_label ? `${code()} · ${row.region_label}` : code()}
              </span>
            )}
          </Show>
        </span>
      )}
    </Show>
  );

  const configBadge = (row: FleetStore) => {
    const verdict = configVerdict(row);
    return <StatusBadge tone={badgeTone(verdict.tone)} label={t(verdict.headline)} />;
  };

  // Shown only when the store is actually under a lease *and* this box is behind it. A store the
  // cloud has never issued a lease to has no standing to display, and putting a badge on it would
  // mark the whole fleet the day this shipped.
  const leaseBadge = (row: FleetStore) => (
    <Show when={row.lease_superseded}>
      <StatusBadge tone="danger" label={t("fleet.leaseSuperseded")} />
    </Show>
  );

  // Where a store is in a machine handover, when it is in one at all. `null` is the commonest
  // answer and gets no badge: a store on generation 0 has never been replaced, and one with no
  // lease has never been issued one — neither is a handover, and marking them would put a
  // mid-move badge on a fleet that has moved nothing. The server derives the word, including the
  // rule that an outbox depth and a lease generation only count together when one heartbeat
  // carried both; the console must not recompute it from the fields beside it.
  const handoverBadge = (row: FleetStore) => (
    <Show when={row.handover}>
      {(state) => (
        <StatusBadge
          tone={
            state() === "taking-over" ? "danger" : state() === "settled" ? "active" : "neutral"
          }
          label={t(
            state() === "taking-over"
              ? "fleet.handoverTakingOver"
              : state() === "settled"
                ? "fleet.handoverSettled"
                : "fleet.handoverRetired",
          )}
        />
      )}
    </Show>
  );

  const settleHandover = async (row: FleetStore) => {
    const superseded = row.lease_superseded_generation;
    if (superseded === null) {
      return;
    }
    setHandoverBusy(true);
    try {
      // The generation whose machine was checked, named explicitly: the server refuses if the row
      // is not on it, so a stale table cannot close a handover nobody looked at.
      await api.settleHandover(tenantId(), row.store_id, superseded);
      toast.ok(t("fleet.handoverSettledOk"));
      setSettling(null);
      await fleet.refetch();
    } catch (caught) {
      fail(caught);
    } finally {
      setHandoverBusy(false);
    }
  };

  const retireHandover = async (row: FleetStore) => {
    setHandoverBusy(true);
    try {
      await api.retireHandover(tenantId(), row.store_id);
      toast.ok(t("fleet.handoverRetiredOk"));
      setRetiring(null);
      await fleet.refetch();
    } catch (caught) {
      fail(caught);
    } finally {
      setHandoverBusy(false);
    }
  };

  const bumpLease = async (row: FleetStore) => {
    setBumpBusy(true);
    try {
      // The generation this row was read at, as the write's precondition. A store with no lease
      // yet sends `*`. If another admin bumped since this table loaded, the server refuses rather
      // than letting both of us believe we moved the store.
      await api.bumpStoreLease(
        tenantId(),
        row.store_id,
        row.lease_generation_authoritative,
      );
      toast.ok(t("fleet.leaseBumped"));
      setBumping(null);
      await fleet.refetch();
    } catch (caught) {
      fail(caught);
    } finally {
      setBumpBusy(false);
    }
  };

  const columns = (): Column<FleetStore>[] => [
    {
      key: "name",
      header: t("fleet.store"),
      sortValue: (row) => row.name,
      cell: (row) => <span class="font-medium text-ink">{row.name}</span>,
    },
    {
      key: "online",
      header: t("fleet.presence"),
      sortValue: (row) => (row.online ? 1 : 0),
      cell: (row) => (
        <div class="flex flex-wrap items-center gap-1">
          {onlineBadge(row)}
          {placementBadge(row)}
        </div>
      ),
    },
    {
      key: "lastSeen",
      header: t("fleet.lastSeen"),
      sortValue: (row) => row.last_seen_at_ms ?? 0,
      cell: (row) => <span class="text-sm text-ink-muted">{lastSeen(row)}</span>,
    },
    {
      key: "config",
      header: t("fleet.config"),
      sortValue: (row) => (row.config_current ? 1 : 0),
      cell: (row) => configBadge(row),
    },
    {
      key: "backlog",
      header: t("fleet.backlog"),
      sortValue: (row) => row.relay_backlog,
      cell: (row) => (
        <div class="flex flex-wrap items-baseline gap-2">
          <span class="text-ink">{formatCount(row.relay_backlog)}</span>
          <Show when={row.relay_backlog > 0 && row.relay_oldest_pending_at_ms !== null}>
            <span class="text-xs text-ink-muted">
              {t("fleet.oldest", {
                age: formatRelativeAge(ageSeconds(row.relay_oldest_pending_at_ms ?? Date.now())),
              })}
            </span>
          </Show>
        </div>
      ),
    },
    {
      key: "outbox",
      header: t("fleet.outbox"),
      // A store that never reported sorts below every store that did: "did not say" is not a count,
      // and sorting it as zero would bury a silent box among the healthiest rows.
      sortValue: (row) => row.outbox_depth ?? -1,
      cell: (row) => (
        <div class="flex flex-wrap items-baseline gap-2">
          <Show
            when={row.outbox_depth !== null}
            fallback={<span class="text-sm text-ink-muted">{t("fleet.notReported")}</span>}
          >
            <span class="text-ink">{formatCount(row.outbox_depth ?? 0)}</span>
            <Show when={(row.outbox_depth ?? 0) > 0 && row.outbox_reported_at_ms !== null}>
              <span class="text-xs text-ink-muted">
                {t("fleet.reportedAge", {
                  age: formatRelativeAge(ageSeconds(row.outbox_reported_at_ms ?? Date.now())),
                })}
              </span>
            </Show>
          </Show>
        </div>
      ),
    },
    ...packageColumns(),
    diskColumn(),
    technicalColumn((row) => row.store_id),
  ];

  // One labelled row in the store-detail drawer.
  const detailRow = (label: string, value: string) => (
    <div class="flex justify-between gap-4 border-b border-line py-2 text-sm last:border-0">
      <span class="text-ink-muted">{label}</span>
      <span class="text-right text-ink">{value}</span>
    </div>
  );

  return (
    <div>
      <PageHeader title={t("fleet.title")} description={t("fleet.description")} />
      <RequireContext need="tenant">
        <div class="flex flex-col gap-6">
          <CellPanel />
          <HqCellsPanel />
          <Card
            title={t("fleet.systemHealth")}
            actions={
              <Show when={health()}>
                {(report) => (
                  <StatusBadge
                    tone={report().healthy ? "active" : "disabled"}
                    label={report().healthy ? t("fleet.allHealthy") : t("fleet.needsAttention")}
                  />
                )}
              </Show>
            }
          >
            <Show
              when={health()}
              fallback={<Skeleton label={t("common.loading")} rows={4} />}
            >
              {(report) => (
                <Show
                  when={report().tasks.length > 0}
                  fallback={<EmptyState title={t("fleet.noTasks")} />}
                >
                  <ul class="flex flex-col gap-2">
                    <For each={report().tasks}>
                      {(entry) => (
                        <li class="flex flex-wrap items-center justify-between gap-2 rounded-token border border-line px-3 py-2">
                          <div class="flex items-center gap-2">
                            <span class="font-medium text-ink">{taskLabel(entry.task)}</span>
                            <StatusBadge tone={healthTone(entry)} label={healthLabel(entry)} />
                          </div>
                          <span class="text-xs text-ink-muted">
                            {entry.seconds_since === null
                              ? t("fleet.neverTicked")
                              : t("fleet.lastTick", {
                                  age: formatRelativeAge(entry.seconds_since),
                                })}
                          </span>
                        </li>
                      )}
                    </For>
                  </ul>
                </Show>
              )}
            </Show>
          </Card>

          <Card title={t("fleet.stores")}>
            {/* A refusal is its own state, not an empty table: an incident is the worst moment to
                be told a fleet has no stores when the truth is that the read was refused (D5). */}
            <Show when={failureOf(fleet)}>
              {(message) => <Banner tone="danger" message={message()} />}
            </Show>
            <Show
              when={stores()}
              fallback={<Skeleton label={t("common.loading")} rows={4} />}
            >
              {(loaded) => (
                <DataTable
                  columns={columns()}
                  rows={loaded()}
                  searchText={(row) => row.name}
                  pageSize={12}
                  empty={<EmptyState title={t("fleet.empty")} description={t("fleet.emptyHint")} />}
                  actionsHeader={t("common.actions")}
                  actions={(row) => (
                    <Button variant="secondary" onClick={() => openDetail(row)}>
                      {t("fleet.details")}
                    </Button>
                  )}
                />
              )}
            </Show>
          </Card>
        </div>

        <Drawer
          open={selected() !== null}
          title={selected()?.name ?? ""}
          closeLabel={t("action.close")}
          onClose={() => setSelected(null)}
        >
          <Show when={selected()}>
            {(store) => (
              <div class="flex flex-col gap-4">
                <div class="flex flex-wrap gap-2">
                  {onlineBadge(store())}
                  {placementBadge(store())}
                  {configBadge(store())}
                  {leaseBadge(store())}
                  {handoverBadge(store())}
                </div>
                <div>
                  {detailRow(t("fleet.lastSeen"), lastSeen(store()))}
                  {detailRow(
                    t("fleet.lastConfigPull"),
                    store().last_config_pull_at_ms === null
                      ? t("fleet.never")
                      : formatRelativeAge(ageSeconds(store().last_config_pull_at_ms ?? Date.now())),
                  )}
                  {detailRow(t("fleet.versionHeld"), store().config_version_held ?? t("fleet.none"))}
                  {detailRow(
                    t("fleet.versionPublished"),
                    store().config_version_published ?? t("fleet.none"),
                  )}
                  {detailRow(t("fleet.backlog"), formatCount(store().relay_backlog))}
                  {detailRow(
                    t("fleet.oldestPending"),
                    store().relay_oldest_pending_at_ms === null
                      ? t("fleet.none")
                      : formatRelativeAge(
                          ageSeconds(store().relay_oldest_pending_at_ms ?? Date.now()),
                        ),
                  )}
                  {detailRow(
                    t("fleet.outbox"),
                    store().outbox_depth === null
                      ? t("fleet.notReported")
                      : formatCount(store().outbox_depth ?? 0),
                  )}
                  {detailRow(
                    t("fleet.outboxReported"),
                    store().outbox_reported_at_ms === null
                      ? t("fleet.never")
                      : formatRelativeAge(ageSeconds(store().outbox_reported_at_ms ?? Date.now())),
                  )}
                  {/* The print agents this store reported (ADR-0112). Three states, and the screen
                      must not collapse them: a store that never said (an in-shop edge, or one on an
                      older binary) is not a store with no agent, and a store with no agent is not a
                      store whose agents are all keeping up. Each row names the terminal, the box
                      answering for it, and how long its oldest unprinted ticket has waited — which
                      is the whole of what somebody walking to the shop needs. */}
                  {detailRow(
                    t("fleet.printAgents"),
                    store().print_agents === null
                      ? t("fleet.notReported")
                      : (store().print_agents ?? []).length === 0
                        ? t("fleet.printAgentsNone")
                        : (store().print_agents ?? [])
                            .map((agent) =>
                              agent.oldest_unacknowledged_secs === undefined
                                ? t("fleet.printAgentIdle", {
                                    agent: agent.agent_device_id,
                                    device: agent.paired_device_id,
                                  })
                                : t("fleet.printAgentWaiting", {
                                    agent: agent.agent_device_id,
                                    device: agent.paired_device_id,
                                    age: formatRelativeAge(agent.oldest_unacknowledged_secs),
                                  }),
                            )
                            .join(" · "),
                  )}
                  {/* Both generations, side by side, because either alone is unreadable: the
                      authority says which machine *should* be the store, the held one says which
                      machine this is. They differ exactly when a box has been replaced. */}
                  {detailRow(
                    t("fleet.leaseAuthoritative"),
                    store().lease_generation_authoritative === null
                      ? t("fleet.leaseNone")
                      : formatCount(store().lease_generation_authoritative ?? 0),
                  )}
                  {detailRow(
                    t("fleet.leaseHeld"),
                    store().lease_generation_held === null
                      ? t("fleet.notReported")
                      : formatCount(store().lease_generation_held ?? 0),
                  )}
                  <Show when={store().lease_superseded_generation !== null}>
                    {detailRow(
                      t("fleet.handoverUndrained"),
                      formatCount(store().lease_superseded_generation ?? 0),
                    )}
                  </Show>
                  <Show when={store().retired_at_ms !== null}>
                    {detailRow(
                      t("fleet.handoverRetiredAt"),
                      formatRelativeAge(ageSeconds(store().retired_at_ms ?? Date.now())),
                    )}
                    {detailRow(t("fleet.handoverRetiredBy"), store().retired_by ?? t("fleet.none"))}
                  </Show>
                </div>
                <div class="flex flex-col gap-2">
                  {/* Each act is offered only from the state it is reachable from, so the console
                      never presents a button the server is going to refuse. */}
                  <Show when={store().handover === "taking-over"}>
                    <Button variant="secondary" onClick={() => setSettling(store())}>
                      {t("fleet.handoverSettle")}
                    </Button>
                    <p class="text-xs text-ink-muted">{t("fleet.handoverSettleHint")}</p>
                  </Show>
                  <Show when={store().handover === "settled"}>
                    <Button variant="secondary" onClick={() => setRetiring(store())}>
                      {t("fleet.handoverRetire")}
                    </Button>
                    <p class="text-xs text-ink-muted">{t("fleet.handoverRetireHint")}</p>
                  </Show>
                  <Button variant="danger-ghost" onClick={() => setBumping(store())}>
                    {t("fleet.leaseBump")}
                  </Button>
                  <p class="text-xs text-ink-muted">{t("fleet.leaseBumpHint")}</p>
                </div>
                {/* What the store *itself* admitted (ADR-0118 §4) — folded from its own events,
                    so a tablet paired during an internet outage appears here once the link
                    returns. Distinct from the named devices an admin created in the registry: the
                    ids differ and nothing joins them, which the hint says out loud, because two
                    lists of "devices" that disagree is exactly the confusion to pre-empt. */}
                <div class="flex flex-col gap-2">
                  <h3 class="text-sm font-semibold">{t("fleet.admitted")}</h3>
                  <p class="text-xs text-ink-muted">{t("fleet.admittedHint")}</p>
                  <Show when={admittedError()}>
                    {(message) => <Banner tone="danger" message={message()} />}
                  </Show>
                  <Show
                    when={admitted()}
                    fallback={
                      <Show when={!admittedError()}>
                        <Skeleton label={t("common.loading")} rows={4} />
                      </Show>
                    }
                  >
                    {(devices) => (
                      <Show
                        when={devices().length > 0}
                        fallback={
                          <p class="text-sm text-ink-muted">{t("fleet.admittedNone")}</p>
                        }
                      >
                        <ul class="flex flex-col gap-2">
                          <For each={devices()}>
                            {(device) => (
                              <li class="flex flex-col gap-1 rounded border border-line p-2">
                                <div class="flex items-center gap-2">
                                  <StatusBadge
                                    tone={device.revoked_at_ms === null ? "active" : "archived"}
                                    label={
                                      device.revoked_at_ms === null
                                        ? t("fleet.admittedLive")
                                        : t("fleet.admittedRetired")
                                    }
                                  />
                                  <span class="text-sm">
                                    {device.admitted_at_ms > 0
                                      ? formatRelativeAge(ageSeconds(device.admitted_at_ms))
                                      : t("fleet.admittedUnknownWhen")}
                                  </span>
                                </div>
                                {/* Which till authorised it, where one did. Absent means the code a
                                    box announces at boot — the only admission nothing authorised,
                                    because on a virgin box nothing could. */}
                                <p class="text-xs text-ink-muted">
                                  {device.admitted_by_device_id === null
                                    ? t("fleet.admittedByBoot")
                                    : t("fleet.admittedByTill")}
                                </p>
                                <TechnicalDetails label={t("common.technicalDetails")}>
                                  {device.admitted_by_device_id === null
                                    ? device.local_device_id
                                    : `${device.local_device_id} · ${device.admitted_by_device_id}`}
                                </TechnicalDetails>
                                {/* Only on a live row: a retired device keeps its row so the
                                    question "was this tablet ever admitted here" stays answerable,
                                    and there is nothing to retire twice. */}
                                <Show when={device.revoked_at_ms === null}>
                                  <div>
                                    <Button
                                      variant="secondary"
                                      onClick={() => setRetiringDevice(device)}
                                    >
                                      {t("fleet.retire")}
                                    </Button>
                                  </div>
                                </Show>
                              </li>
                            )}
                          </For>
                        </ul>
                      </Show>
                    )}
                  </Show>
                </div>
                {/* Whether this shop can be brought back, and to when (ADR-0124). The first row
                    is the recovery point; an empty list is the answer that matters most, so it is
                    stated rather than left as a blank panel. Nothing here can open an archive —
                    the key is a separate, deliberate ask. */}
                <div class="flex flex-col gap-2">
                  <h3 class="text-sm font-semibold">{t("fleet.archives")}</h3>
                  <p class="text-xs text-ink-muted">{t("fleet.archivesHint")}</p>
                  <Show when={archivesError()}>
                    {(message) => <Banner tone="danger" message={message()} />}
                  </Show>
                  <Show
                    when={archives()}
                    fallback={
                      <Show when={!archivesError()}>
                        <Skeleton label={t("common.loading")} rows={3} />
                      </Show>
                    }
                  >
                    {(taken) => (
                      <Show
                        when={taken().length > 0}
                        fallback={
                          <Banner tone="danger" message={t("fleet.archivesNone")} />
                        }
                      >
                        <ul class="flex flex-col gap-2">
                          <For each={taken()}>
                            {(archive, index) => (
                              <li class="flex flex-col gap-1 rounded border border-line p-2">
                                <div class="flex items-center gap-2">
                                  {/* Only the newest is labelled: it is the one a restore would
                                      use, and marking every row would say nothing. */}
                                  <Show when={index() === 0}>
                                    <StatusBadge
                                      tone="active"
                                      label={t("fleet.archivesNewest")}
                                    />
                                  </Show>
                                  <span class="text-sm">
                                    {formatRelativeAge(ageSeconds(archive.taken_at_ms))}
                                  </span>
                                </div>
                                <p class="text-xs text-ink-muted">
                                  {formatCount(archive.size_bytes)}
                                </p>
                                <TechnicalDetails label={t("common.technicalDetails")}>
                                  {`${archive.object_key} · ${archive.sha256}`}
                                </TechnicalDetails>
                              </li>
                            )}
                          </For>
                        </ul>
                      </Show>
                    )}
                  </Show>
                </div>
                <TechnicalDetails label={t("common.technicalDetails")}>
                  {store().store_id}
                </TechnicalDetails>
                <div>
                  <span class="mb-2 block text-sm font-medium text-ink">{t("audit.history")}</span>
                  <AuditTrail entityType="store" entityId={store().store_id} />
                </div>
              </div>
            )}
          </Show>
        </Drawer>

        {/* Retiring a till is the most destructive thing this screen can publish, so it is the one
            control here that asks the operator to type the target — and what they type is the
            device id, because a till has no name the console knows (ADR-0118 §6). */}
        <ConfirmDialog
          open={retiringDevice() !== null}
          danger
          busy={retireDeviceBusy()}
          title={t("fleet.retireTitle")}
          message={t("fleet.retireMessage")}
          confirmLabel={t("fleet.retire")}
          cancelLabel={t("action.cancel")}
          closeLabel={t("action.close")}
          typeToConfirm={retiringDevice()?.local_device_id ?? ""}
          typePrompt={t("fleet.retirePrompt")}
          onCancel={() => setRetiringDevice(null)}
          onConfirm={() => {
            const device = retiringDevice();
            if (device) {
              void retireDevice(device);
            }
          }}
        />

        <ConfirmDialog
          open={bumping() !== null}
          danger
          busy={bumpBusy()}
          title={t("fleet.leaseBump")}
          message={t("fleet.leaseBumpConfirm")}
          confirmLabel={t("fleet.leaseBump")}
          cancelLabel={t("action.cancel")}
          closeLabel={t("action.close")}
          typeToConfirm={bumping()?.name ?? ""}
          typePrompt={t("fleet.leaseBumpTypePrompt")}
          onConfirm={() => {
            const target = bumping();
            if (target) {
              void bumpLease(target);
            }
          }}
          onCancel={() => setBumping(null)}
        />

        {/* Settling asks, but does not ask for the store's name typed out: it is reversible in the
            sense that matters — a bump reopens a handover — and a person who mis-settles has still
            put their name on the attestation, which the trail keeps. */}
        <ConfirmDialog
          open={settling() !== null}
          busy={handoverBusy()}
          title={t("fleet.handoverSettle")}
          message={t("fleet.handoverSettleConfirm", {
            generation: formatCount(settling()?.lease_superseded_generation ?? 0),
          })}
          confirmLabel={t("fleet.handoverSettle")}
          cancelLabel={t("action.cancel")}
          closeLabel={t("action.close")}
          onConfirm={() => {
            const target = settling();
            if (target) {
              void settleHandover(target);
            }
          }}
          onCancel={() => setSettling(null)}
        />

        <ConfirmDialog
          open={retiring() !== null}
          busy={handoverBusy()}
          title={t("fleet.handoverRetire")}
          message={t("fleet.handoverRetireConfirm")}
          confirmLabel={t("fleet.handoverRetire")}
          cancelLabel={t("action.cancel")}
          closeLabel={t("action.close")}
          onConfirm={() => {
            const target = retiring();
            if (target) {
              void retireHandover(target);
            }
          }}
          onCancel={() => setRetiring(null)}
        />
      </RequireContext>
    </div>
  );
}
