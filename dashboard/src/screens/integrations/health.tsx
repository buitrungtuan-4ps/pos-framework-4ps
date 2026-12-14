// Whether each connection works (ADR-0270, ux-global #13 and #14): its health, its last run and
// last error in plain words, "Thử kết nối", and a short log of its newest runs.
//
// The cloud reads health from the runs it kept for each connection, never from what the console
// thinks; this file only draws it. A run carries tokens and a time, never a setting, a credential
// or a vendor's body, so nothing here can show one.

import { createSignal, For, Show } from "solid-js";

import { integrationHealth, testConnection } from "../../api/integration-health";
import type { Connection, ConnectionHealth, IntegrationRun } from "../../api/schemas";
import { Button, StatusBadge } from "../../components/ui";
import type { Column } from "../../components/kit";
import { toast } from "../../components/Toast";
import { type MessageKey, t, tFromServer } from "../../i18n";
import { apiMessage } from "../../lib/errors";
import { formatInstant } from "../../lib/format";
import { createAdminResource } from "../../lib/resource";

type Status = ConnectionHealth["status"];

/** Each status, its badge tone and its word. */
const STATUS: Readonly<Record<Status, { tone: "active" | "danger" | "neutral" | "disabled"; key: MessageKey }>> = {
  INTEGRATION_HEALTH_OK: { tone: "active", key: "integrations.health.ok" },
  INTEGRATION_HEALTH_ERROR: { tone: "danger", key: "integrations.health.error" },
  INTEGRATION_HEALTH_NOT_CONFIGURED: { tone: "disabled", key: "integrations.health.notConfigured" },
  INTEGRATION_HEALTH_NOT_RUN: { tone: "neutral", key: "integrations.health.notRun" },
};

/** A reason token in words; a token this console does not know reads as a plain failure. */
export function reasonWords(reason: string | undefined): string {
  if (reason === undefined) return "";
  const key = `integrations.reason.${reason.replace("INTEGRATION_REASON_", "").toLowerCase()}`;
  return tFromServer(key, t("integrations.reason.failed"));
}

/** Each run kind's words; a kind this console does not know reads as a vendor's order. */
const RUN_KIND: Readonly<Record<string, MessageKey>> = {
  INTEGRATION_RUN_TEST: "integrations.run.test",
  INTEGRATION_RUN_WEBHOOK_IN: "integrations.run.webhookIn",
  INTEGRATION_RUN_ANSWER_OUT: "integrations.run.answerOut",
};

/** What a run was, in words. */
export function runWords(run: IntegrationRun): string {
  const kind = t(RUN_KIND[run.kind] ?? "integrations.run.webhookIn");
  const outcome = run.outcome === "INTEGRATION_RUN_OK" ? t("integrations.health.ok") : reasonWords(run.reason);
  return `${formatInstant(run.run_time_ms)} · ${kind} · ${outcome}`;
}

/** The tenant's connections' health, by connection id, read again after a test. */
export function createHealth() {
  const read = createAdminResource(async (tenant) => (tenant ? await integrationHealth(tenant) : []), {
    scope: "tenant",
  });
  const byId = () => new Map((read.value() ?? []).map((row) => [row.connection_id, row]));
  return { byId, refetch: read.refetch, rows: () => read.value() ?? [] };
}

export type Health = ReturnType<typeof createHealth>;

/** How many of `rows` work, of those that are switched on: "4/5 OK". */
export function healthCount(rows: readonly ConnectionHealth[]): { ok: number; of: number } {
  const on = rows.filter((row) => row.reason !== "INTEGRATION_REASON_DISABLED");
  return { ok: on.filter((row) => row.status === "INTEGRATION_HEALTH_OK").length, of: on.length };
}

/** One connection's health cell: the badge, the last run and error, Thử kết nối and the log. */
function HealthCell(props: { row: Connection; health: Health; tenant: string }) {
  const [busy, setBusy] = createSignal(false);
  const [open, setOpen] = createSignal(false);
  const health = () => props.health.byId().get(props.row.connection_id);
  const status = () => STATUS[health()?.status ?? "INTEGRATION_HEALTH_NOT_RUN"];
  const test = async () => {
    setBusy(true);
    try {
      const run = await testConnection(props.tenant, props.row.connection_id);
      if (run.outcome === "INTEGRATION_RUN_OK") toast.ok(t("integrations.testOk", { name: props.row.display_name }));
      else toast.error(t("integrations.testFailed", { reason: reasonWords(run.reason) }));
      await props.health.refetch();
    } catch (caught) {
      toast.error(apiMessage(caught));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div class="flex flex-col gap-1 text-sm" data-testid="integration-health">
      <div class="flex flex-wrap items-center gap-2">
        <StatusBadge tone={status().tone} label={t(status().key)} />
        <Button size="sm" variant="secondary" disabled={busy()} data-step="testConnection" onClick={() => void test()}>
          {t("integrations.test")}
        </Button>
      </div>
      <Show when={health()?.reason}>{(reason) => <span class="text-ink-muted">{reasonWords(reason())}</span>}</Show>
      <span class="text-ink-muted">
        {health()?.last_run_time_ms === undefined
          ? t("integrations.neverRun")
          : t("integrations.lastRun", { time: formatInstant(health()?.last_run_time_ms ?? 0) })}
      </span>
      <Show when={(health()?.runs.length ?? 0) > 0}>
        <button type="button" class="self-start text-accent underline" onClick={() => setOpen(!open())}>
          {open() ? t("integrations.logHide") : t("integrations.logShow", { count: health()?.runs.length ?? 0 })}
        </button>
        <Show when={open()}>
          <ol class="list-inside list-decimal text-ink-muted" data-testid="integration-log">
            <For each={health()?.runs ?? []}>{(run) => <li>{runWords(run)}</li>}</For>
          </ol>
        </Show>
      </Show>
    </div>
  );
}

/** The Sức khỏe column for the Integrations tables. */
export function healthColumn(health: Health, tenant: () => string): Column<Connection> {
  return {
    key: "health",
    header: t("integrations.health.title"),
    cell: (row) => <HealthCell row={row} health={health} tenant={tenant()} />,
  };
}
