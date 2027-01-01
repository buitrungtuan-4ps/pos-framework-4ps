// The operational alerts console (ADR-0073, Track O2). A fleet-wide, read-then-act view of the
// conditions the alert evaluator maintains: a store gone offline, a relay backlog, a disabled
// webhook, an unhealthy projector. The active set loads on mount (no tenant needed — alerts are a
// server-wide operational signal); a toggle swaps in recent history (active + resolved). An operator
// with console.alerts.manage (Owner/Admin/Ops) can acknowledge or resolve a row; both are audited on
// the server and both are idempotent, so a double-click is harmless. Read-only for everyone else.

import { createEffect, createMemo, createSignal, Show } from "solid-js";

import { api } from "../api/client";
import { type MessageKey, t } from "../i18n";
import { formatCount, formatInstant, formatRelativeAge } from "../lib/format";
import { ageAt } from "../lib/clock";
import { createAdminResource, failureOf } from "../lib/resource";
import { actingAdmin } from "../state/session";
import {
  Banner,
  Button,
  Card,
  PageHeader,
  Skeleton,
  StatusBadge,
  TextArea,
} from "../components/ui";
import {
  type Column,
  DataTable,
  Drawer,
  EmptyState,
  Modal,
  Tabs,
  TechnicalDetails,
} from "../components/kit";
import { toast } from "../components/Toast";
import { apiMessage } from "../lib/errors";
import type { Alert } from "../api/schemas";
import { isKnown, tokenLabel } from "../lib/tokens";
import { screenHref } from "../state/screens";
import { RebuildFromAlert } from "./reports/RebuildFromAlert";

/** The most rows one recent-history read returns; the server caps it too. */
const ALERT_LIMIT = 200;

/** The roles the server lets manage (acknowledge/resolve) alerts — mirrored so the UI hides what the
 *  role cannot do; the server's console.alerts.manage check is the real gate (ADR-0067/0073). */
const ALERT_MANAGERS = new Set(["owner", "admin", "ops"]);

/** The stable wire `kind` tokens the evaluator emits, mapped to their localized labels. An unknown
 *  future kind falls back to its raw token rather than crashing the screen. */
const KIND_LABEL: Record<string, MessageKey> = {
  store_offline: "alerts.kind.storeOffline",
  relay_backlog: "alerts.kind.relayBacklog",
  webhook_disabled: "alerts.kind.webhookDisabled",
  projector_unhealthy: "alerts.kind.projectorUnhealthy",
  jetstream_capacity: "alerts.kind.jetstreamCapacity",
  print_agent_stalled: "alerts.kind.printAgentStalled",
  chain_broken: "alerts.kind.chainBroken",
  einvoice_overdue: "alerts.kind.einvoiceOverdue",
  store_disk_low: "alerts.kind.storeDiskLow",
  country_not_carried: "alerts.kind.countryNotCarried",
  events_arrived_late: "alerts.kind.eventsArrivedLate",
  orders_unserved: "alerts.kind.ordersUnserved",
  orders_expired: "alerts.kind.ordersExpired",
  events_missing: "alerts.kind.eventsMissing",
  events_resent: "alerts.kind.eventsResent",
  reports_differ: "alerts.kind.reportsDiffer",
  backup_behind: "alerts.kind.backupBehind",
};

/** A chain break is read on the Chain integrity screen (ADR-0132); its alert links there, in the
 *  alert's own tenant. Any other kind, or one with no tenant, has nowhere to link. */
export function chainIntegrityHref(alert: Pick<Alert, "kind" | "tenant_id">): string | null {
  return alert.kind === "chain_broken" && alert.tenant_id
    ? screenHref("chainFindings", alert.tenant_id, "")
    : null;
}

/** Alerts about days that a person answers with a reason (ADR-0381, ADR-0385). */
const ANSWERED = new Set(["events_missing", "reports_differ"]);

/** The longest reason the server takes. */
const REASON_LIMIT = 280;

/** Asks why the days an alert names stay as they are; it then closes and is not raised for them again. */
export function MissingReason(props: {
  alert: Alert | null;
  busy: boolean;
  onConfirm: (alert: Alert, reason: string) => void;
  onCancel: () => void;
}) {
  const [reason, setReason] = createSignal("");
  createEffect(() => {
    if (props.alert) setReason("");
  });
  const given = () => reason().trim();
  const differs = () => props.alert?.kind === "reports_differ";
  return (
    <Modal
      open={props.alert !== null}
      title={t(differs() ? "alerts.differReasonTitle" : "alerts.missingReasonTitle")}
      closeLabel={t("action.close")}
      onClose={props.onCancel}
      asks={false}
      footer={
        <>
          <Button variant="secondary" onClick={() => props.onCancel()}>
            {t("action.cancel")}
          </Button>
          <Button
            variant="primary"
            disabled={props.busy || given() === "" || [...given()].length > REASON_LIMIT}
            onClick={() => props.onConfirm(props.alert!, given())}
          >
            {t("alerts.acknowledge")}
          </Button>
        </>
      }
    >
      <TextArea
        label={t(differs() ? "alerts.differReason" : "alerts.missingReason")}
        hint={t("alerts.missingReasonHint", { max: formatCount(REASON_LIMIT) })}
        rows={3}
        value={reason()}
        onInput={setReason}
      />
    </Modal>
  );
}

/** The three severities, least-to-most, mapped to their localized labels. */
/**
 * A severity this console can label (ADR-0073), least to most serious. The wire's `severity` is a
 * plain string, so one a newer cloud names is shown raw.
 */
type AlertSeverity = "info" | "warning" | "critical";

const SEVERITY_LABEL: Record<AlertSeverity, MessageKey> = {
  info: "alerts.severity.info",
  warning: "alerts.severity.warning",
  critical: "alerts.severity.critical",
};

/** Sort rank for a severity, so a sort surfaces the most serious first. */
const SEVERITY_RANK: Record<AlertSeverity, number> = { info: 0, warning: 1, critical: 2 };
// A severity a newer cloud names sorts below every one this console knows.
const severityRank = (severity: string): number =>
  isKnown(Object.keys(SEVERITY_RANK) as AlertSeverity[], severity) ? SEVERITY_RANK[severity] : -1;

/** The three lifecycle states of an alert, derived from its timestamps. */
type AlertState = "firing" | "acknowledged" | "resolved";

function alertState(alert: Alert): AlertState {
  if (alert.resolved_at_ms !== null) {
    return "resolved";
  }
  if (alert.acknowledged_at_ms !== null) {
    return "acknowledged";
  }
  return "firing";
}

/** The absolute instant, in the reader's locale, for the detail drawer. */
function absolute(atMs: number): string {
  return formatInstant(atMs);
}

/** A JSON value pretty-printed for the detail panel, or a placeholder when there is none. */
function pretty(value: unknown): string {
  return value === null || value === undefined
    ? t("alerts.noValue")
    : JSON.stringify(value, null, 2);
}

/** Names of the tenants and stores an alert may be about, by id (upper case). */
export type ScopeNames = ReadonlyMap<string, string>;

/** The id of the store an alert is about, or `null` when it is about none. */
function storeOf(alert: Pick<Alert, "detail">): string | null {
  const detail = alert.detail;
  const store =
    detail !== null && typeof detail === "object" && !Array.isArray(detail)
      ? (detail as Record<string, unknown>)["store_id"]
      : undefined;
  return typeof store === "string" && store !== "" ? store : null;
}

/**
 * Where an alert applies, in words: the store's name where the alert is about one store, else its
 * tenant's name, else "Fleet-wide". An id with no name known falls back to the id, never to nothing.
 */
export function scopeWords(alert: Pick<Alert, "tenant_id" | "detail">, names: ScopeNames): string {
  const store = storeOf(alert);
  if (store !== null) {
    return t("alerts.scopeStore", { name: names.get(store.toUpperCase()) ?? store });
  }
  if (alert.tenant_id) {
    return names.get(alert.tenant_id.toUpperCase()) ?? alert.tenant_id;
  }
  return t("alerts.fleet");
}

/** The names the alerts shown came with, of the chains and stores they are about, by id. */
function namesIn(alerts: readonly Alert[]): ScopeNames {
  const names = new Map<string, string>();
  for (const alert of alerts) {
    if (alert.tenant_id && alert.tenant_name) names.set(alert.tenant_id.toUpperCase(), alert.tenant_name);
    const store = storeOf(alert);
    if (store !== null && alert.store_name) names.set(store.toUpperCase(), alert.store_name);
  }
  return names;
}

/** The drawer's way to Chain integrity for a chain break; nothing for any other alert. */
function ChainIntegrityLink(props: { alert: Alert }) {
  return (
    <Show when={chainIntegrityHref(props.alert)}>
      {(href) => (
        <a class="text-sm text-accent underline" href={href()}>
          {t("alerts.openChainIntegrity")}
        </a>
      )}
    </Show>
  );
}

const POLL_MS = 60_000;

export function Alerts() {
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [recent, setRecent] = createSignal(false);
  // An alert list is a live screen: it re-reads when the tab comes back and on a slow timer, so a
  // console left open on a wall is not showing an hour-old picture of the fleet. Sixty seconds
  // because the evaluator's own loop is coarser than that.
  const list = createAdminResource(
    () => api.listAlerts(recent(), recent() ? ALERT_LIMIT : undefined),
    { intervalMs: POLL_MS, revalidateOnFocus: true, rowKey: "id" },
  );
  const alerts = list.value;
  const names = createMemo(() => namesIn(alerts() ?? []));
  const [selected, setSelected] = createSignal<Alert | null>(null);

  // Whether the signed-in admin may acknowledge/resolve. Absent until whoami loads (the Shell fetches
  // it once), which safely hides the actions rather than flashing them for a role that cannot act.
  const canManage = () => {
    const role = actingAdmin()?.role;
    return role !== undefined && ALERT_MANAGERS.has(role);
  };

  // Swap the active/recent scope, then reload from the server (the two are different reads).
  const setScope = (next: boolean) => {
    if (next === recent()) {
      return;
    }
    setRecent(next);
    void list.reload();
  };

  // The alert whose missing events somebody is about to give a reason for.
  const [asking, setAsking] = createSignal<Alert | null>(null);

  const acknowledge = async (alert: Alert, reason?: string) => {
    if (ANSWERED.has(alert.kind) && reason === undefined) {
      setSelected(null);
      setAsking(alert);
      return;
    }
    setBusy(true);
    try {
      await api.acknowledgeAlert(alert.id, reason);
      toast.ok(t("alerts.acknowledged"));
      setSelected(null);
      setAsking(null);
      await list.refetch();
    } catch (caught) {
      const message = apiMessage(caught);
      setError(message);
      toast.error(message);
    } finally {
      setBusy(false);
    }
  };

  const resolve = async (alert: Alert) => {
    setBusy(true);
    try {
      await api.resolveAlert(alert.id);
      toast.ok(t("alerts.resolved"));
      setSelected(null);
      await list.refetch();
    } catch (caught) {
      const message = apiMessage(caught);
      setError(message);
      toast.error(message);
    } finally {
      setBusy(false);
    }
  };

  const kindLabel = (kind: string): string => {
    const key = KIND_LABEL[kind];
    return key ? t(key) : kind;
  };

  const scopeLabel = (alert: Alert): string => scopeWords(alert, names());

  const stateBadge = (alert: Alert) => {
    const state = alertState(alert);
    if (state === "resolved") {
      return <StatusBadge tone="archived" label={t("alerts.state.resolved")} />;
    }
    if (state === "acknowledged") {
      // The acknowledge flow's outcome: this badge exists only for an alert somebody has taken on,
      // so a browser waiting for it is waiting for the write, not for the row having rendered.
      return (
        <span data-outcome="alert-acknowledged">
          <StatusBadge tone="neutral" label={t("alerts.state.acknowledged")} />
        </span>
      );
    }
    return <StatusBadge tone="danger" label={t("alerts.state.firing")} />;
  };

  const columns = (): Column<Alert>[] => [
    {
      key: "severity",
      header: t("alerts.severity"),
      sortValue: (row) => severityRank(row.severity),
      cell: (row) => (
        <StatusBadge
          tone={row.severity === "critical" ? "danger" : "neutral"}
          label={tokenLabel(SEVERITY_LABEL, row.severity)}
        />
      ),
    },
    {
      key: "kind",
      header: t("alerts.kind"),
      sortValue: (row) => kindLabel(row.kind),
      cell: (row) => <span class="font-medium text-ink">{kindLabel(row.kind)}</span>,
    },
    {
      key: "summary",
      header: t("alerts.summary"),
      cell: (row) => <span class="text-sm text-ink">{row.summary}</span>,
    },
    {
      key: "scope",
      header: t("alerts.scope"),
      sortValue: (row) => scopeLabel(row),
      cell: (row) => <span class="text-sm text-ink-muted">{scopeLabel(row)}</span>,
    },
    {
      key: "lastSeen",
      header: t("alerts.lastSeen"),
      sortValue: (row) => row.last_seen_at_ms,
      cell: (row) => (
        <span class="text-sm text-ink-muted" title={absolute(row.last_seen_at_ms)}>
          {formatRelativeAge(ageAt(row.last_seen_at_ms))}
        </span>
      ),
    },
    {
      key: "state",
      header: t("alerts.status"),
      sortValue: (row) => alertState(row),
      cell: (row) => stateBadge(row),
    },
  ];

  const rowActions = (row: Alert) => {
    const state = alertState(row);
    return (
      <div class="flex flex-wrap gap-2">
        <Button variant="secondary" onClick={() => setSelected(row)}>
          {t("alerts.details")}
        </Button>
        <Show when={canManage() && state === "firing"}>
          <Button
            data-step="acknowledge"
            variant="secondary"
            disabled={busy()}
            onClick={() => void acknowledge(row)}
          >
            {t("alerts.acknowledge")}
          </Button>
        </Show>
        <Show when={canManage() && state !== "resolved"}>
          <Button variant="primary" disabled={busy()} onClick={() => void resolve(row)}>
            {t("alerts.resolve")}
          </Button>
        </Show>
      </div>
    );
  };

  const detailRow = (label: string, value: string) => (
    <div class="flex justify-between gap-4 border-b border-line py-2 text-sm last:border-0">
      <span class="text-ink-muted">{label}</span>
      <span class="text-end text-ink">{value}</span>
    </div>
  );

  return (
    <div>
      <PageHeader title={t("alerts.title")} description={t("alerts.description")} />
      {/* Two buttons whose pressed state was carried by a colour swap are a tab strip: one of the
          two is what you are looking at, which is the thing a `role="tablist"` says out loud and a
          pair of buttons does not. The Refresh button goes with it — the screen revalidates itself
          on focus and on a timer (D5), which is what an operator watching an alert list needs
          anyway. */}
      <Tabs
        label={t("alerts.title")}
        active={recent() ? "recent" : "active"}
        onSelect={(key) => setScope(key === "recent")}
        tabs={[
          { key: "active", label: t("alerts.showActive") },
          { key: "recent", label: t("alerts.showRecent") },
        ]}
      />
      <Card title={recent() ? t("alerts.recent") : t("alerts.active")}>
        <Show when={error() || failureOf(list)}>{(message) => <Banner tone="danger" message={message()} />}</Show>
        <Show when={alerts()} fallback={<Skeleton label={t("common.loading")} rows={5} />}>
          {(loaded) => (
            <DataTable
              columns={columns()}
              rows={loaded()}
              searchText={(row) => `${kindLabel(row.kind)} ${row.summary} ${scopeLabel(row)}`}
              pageSize={20}
              empty={
                <EmptyState
                  title={recent() ? t("alerts.emptyRecent") : t("alerts.empty")}
                  description={t("alerts.emptyHint")}
                />
              }
              actionsHeader={t("common.actions")}
              actions={rowActions}
            />
          )}
        </Show>
      </Card>

      <MissingReason
        alert={asking()}
        busy={busy()}
        onConfirm={(alert, reason) => void acknowledge(alert, reason)}
        onCancel={() => setAsking(null)}
      />

      <Drawer
        open={selected() !== null}
        title={selected() ? kindLabel(selected()!.kind) : ""}
        closeLabel={t("action.close")}
        onClose={() => setSelected(null)}
      >
        <Show when={selected()}>
          {(alert) => (
            <div class="flex flex-col gap-4">
              <div>
                {detailRow(t("alerts.severity"), tokenLabel(SEVERITY_LABEL, alert().severity))}
                {detailRow(t("alerts.kind"), kindLabel(alert().kind))}
                {detailRow(t("alerts.summary"), alert().summary)}
                {detailRow(t("alerts.scope"), scopeLabel(alert()))}
                {detailRow(t("alerts.firstSeen"), absolute(alert().first_seen_at_ms))}
                {detailRow(t("alerts.lastSeen"), absolute(alert().last_seen_at_ms))}
                {detailRow(
                  t("alerts.acknowledgedAt"),
                  alert().acknowledged_at_ms === null
                    ? t("alerts.noValue")
                    : absolute(alert().acknowledged_at_ms!),
                )}
                {detailRow(
                  t("alerts.resolvedAt"),
                  alert().resolved_at_ms === null
                    ? t("alerts.noValue")
                    : absolute(alert().resolved_at_ms!),
                )}
              </div>
              <div>
                <span class="mb-1 block text-sm font-medium text-ink">{t("alerts.detail")}</span>
                <pre class="max-h-64 overflow-auto rounded-token border border-line bg-surface-raised p-3 font-mono text-xs text-ink">
                  {pretty(alert().detail)}
                </pre>
              </div>
              <ChainIntegrityLink alert={alert()} />
              <Show when={canManage()}>
                <div class="flex flex-wrap gap-2">
                  <Show when={alert().kind === "reports_differ" && alertState(alert()) !== "resolved"}>
                    <RebuildFromAlert
                      alert={alert()}
                      storeName={alert().store_name ?? alert().dedup_key}
                      onDone={() => setSelected(null)}
                    />
                  </Show>
                  <Show when={alertState(alert()) === "firing"}>
                    <Button
                      variant="secondary"
                      disabled={busy()}
                      onClick={() => void acknowledge(alert())}
                    >
                      {t("alerts.acknowledge")}
                    </Button>
                  </Show>
                  <Show when={alertState(alert()) !== "resolved"}>
                    <Button
                      variant="primary"
                      disabled={busy()}
                      onClick={() => void resolve(alert())}
                    >
                      {t("alerts.resolve")}
                    </Button>
                  </Show>
                </div>
              </Show>
              <TechnicalDetails label={t("common.technicalDetails")}>
                {alert().id}
                <Show when={alert().dedup_key}>
                  <div class="mt-1">{alert().dedup_key}</div>
                </Show>
              </TechnicalDetails>
            </div>
          )}
        </Show>
      </Drawer>
    </div>
  );
}
