// The console audit trail (ADR-0069, Track G2 slice 4). A fleet-wide, filterable record of who
// changed what across the console: every /admin mutation appends one entry, and this reads them back
// newest-first. Filters (entity type, action, acting admin) apply on the server; a row's before/after
// opens in a detail drawer. Read-only, behind console.data.read; global by design, so no tenant is
// required to open it. The settings history links in with its filters in the address (`auditHref`
// in `lib/settings-versions.ts`), and a setting's or a config version's entry links back to it.

import { A, useSearchParams } from "@solidjs/router";
import { createSignal, onMount, Show } from "solid-js";

import { api } from "../api/client";
import type { AuditFilter, TrailOrder } from "../api/queries";
import { t } from "../i18n";
import { formatInstant, formatRelativeAge } from "../lib/format";
import {
  Banner,
  Button,
  Card,
  PageHeader,
  SelectField,
  Skeleton,
  StatusBadge,
  TextField,
} from "../components/ui";
import {
  type Column,
  DataTable,
  Drawer,
  EmptyState,
  TechnicalDetails,
  Tabs,
  Toolbar,
} from "../components/kit";
import { SettingsHistoryPanel } from "./SettingsHistory";
import { createAdminResource, failureOf } from "../lib/resource";
import type { AdminIdentity, AuditEntry } from "../api/schemas";
import { auditSentence } from "../lib/audit-words";
import { screenHref } from "../state/screens";
import { FOCUS_RING } from "./settings-area/GroupList";

/** The filters the audit log reads from its address, as the settings history links in. */
type AuditParams = {
  entity_type?: string;
  action?: string;
  actor_admin_id?: string;
  tenant_id?: string;
  entity_id?: string;
  since_ms?: string;
  until_ms?: string;
};

/** A whole number of milliseconds from the address, or `undefined` for none or not a number. */
function instantParam(text: string | undefined): number | undefined {
  const value = text === undefined || text === "" ? Number.NaN : Number(text);
  return Number.isSafeInteger(value) ? value : undefined;
}

/** Where in the settings history an entry is, for a setting's write or a config version's act. */
function historyHrefOf(entry: AuditEntry): string | null {
  if (entry.tenant_id === null) {
    return null;
  }
  const base = screenHref("settingsHistory", entry.tenant_id, "");
  if (entry.entity_type === "setting") {
    return base;
  }
  return entry.entity_type === "config" || entry.action === "setting.publish" ? `${base}?view=versions` : null;
}

/**
 * How many entries one page of the table carries.
 *
 * The server pages this read (ADR-0098), so the table shows exactly what was fetched and the pager
 * counts from the server's total rather than from `rows.length`. Before this it pulled the newest
 * 200 and paged them locally at 20, which quietly made "of 200" the whole history.
 */
const PAGE_SIZE = 25;

/** The age, in whole seconds, of a Unix-ms instant against the browser clock (clamped at zero). */
function ageSeconds(atMs: number): number {
  return Math.max(0, (Date.now() - atMs) / 1000);
}

/** The absolute instant, in the reader's locale, for the detail drawer. */
function absolute(atMs: number): string {
  return formatInstant(atMs);
}

/** A JSON value pretty-printed for the before/after panels, or a placeholder when there is none. */
function pretty(value: unknown): string {
  return value === null || value === undefined
    ? t("audit.noValue")
    : JSON.stringify(value, null, 2);
}

/** One entry's details: who, what, when, its before and after, and where it is in the settings history. */
function EntryDrawer(props: { entry: AuditEntry | null; onClose: () => void }) {
  const detailRow = (label: string, value: string) => (
    <div class="flex justify-between gap-4 border-b border-line py-2 text-sm last:border-0">
      <span class="text-ink-muted">{label}</span>
      <span class="text-right text-ink">{value}</span>
    </div>
  );

  const jsonPanel = (label: string, value: unknown) => (
    <div>
      <span class="mb-1 block text-sm font-medium text-ink">{label}</span>
      <pre class="max-h-64 overflow-auto rounded-token border border-line bg-surface-raised p-3 font-mono text-xs text-ink">
        {pretty(value)}
      </pre>
    </div>
  );

  return (
    <Drawer
      open={props.entry !== null}
      title={auditSentence(props.entry?.action ?? "")}
      closeLabel={t("action.close")}
      onClose={() => props.onClose()}
    >
      <Show when={props.entry}>
        {(entry) => (
          <div class="flex flex-col gap-4">
            <div>
              {detailRow(t("audit.actor"), entry().actor_email)}
              {detailRow(t("audit.role"), entry().actor_role)}
              {detailRow(t("audit.action"), entry().action)}
              {detailRow(t("audit.entity"), entry().entity_type)}
              {detailRow(t("audit.entityId"), entry().entity_id)}
              {detailRow(t("audit.when"), absolute(entry().at_ms))}
              {detailRow(t("audit.tenant"), entry().tenant_id ?? t("audit.global"))}
            </div>
            <Show when={historyHrefOf(entry())}>
              {(href) => (
                <A href={href()} class={`text-sm text-accent underline ${FOCUS_RING}`} data-audit-history>
                  {t("audit.inSettingsHistory")}
                </A>
              )}
            </Show>
            {jsonPanel(t("audit.before"), entry().before)}
            {jsonPanel(t("audit.after"), entry().after)}
            <TechnicalDetails label={t("common.technicalDetails")}>
              {entry().id}
            </TechnicalDetails>
          </div>
        )}
      </Show>
    </Drawer>
  );
}

/** The audit trail with its filters, without the page around it. */
function AuditPanel() {
  // The window the reader is looking at, and the filters narrowing it. View parameters, not load
  // state: the read closure below reads them, so applying one is a set followed by `show(0)`.
  const [offset, setOffset] = createSignal(0);
  const [selected, setSelected] = createSignal<AuditEntry | null>(null);
  const [params, setParams] = useSearchParams<AuditParams>();

  // The applied filters. Empty strings mean "no filter"; the client drops absent fields. A link from
  // the settings history starts them from the address.
  const [entityType, setEntityType] = createSignal(params.entity_type ?? "");
  const [action, setAction] = createSignal(params.action ?? "");
  // The acting admin, held as the id the server filters on. The control offers names, because that
  // is what the table's actor column shows — asking an operator to paste a ULID they can only read
  // as an email was a filter nobody could use (#295).
  //
  // A plain `<select>` over the whole set, deliberately. Console admins are the people who
  // administer this deployment, not a tenant's staff: a handful, bounded by how many humans hold
  // console logins, and `GET /admin/admins` has always returned all of them unpaged. That is the
  // distinction ADR-0098 draws — a picker over a small bounded set is fine, one over a set that
  // grows with the business is not, and the People screen's roster was the latter.
  const [actor, setActor] = createSignal(params.actor_admin_id ?? "");
  // What a link narrowed the log to beyond the three fields: one organisation, one record, a window
  // of time. Shown as one line with a way out, since no field above edits them. Held here, not read
  // from the address on each fetch, so widening re-reads at once rather than after the navigation.
  const [narrowing, setNarrowing] = createSignal<AuditFilter>({
    tenantId: params.tenant_id || undefined,
    entityId: params.entity_id || undefined,
    sinceMs: instantParam(params.since_ms),
    untilMs: instantParam(params.until_ms),
  });
  const narrowed = () => Object.values(narrowing()).some((value) => value !== undefined);
  const widen = () => {
    setNarrowing({});
    setParams({ tenant_id: undefined, entity_id: undefined, since_ms: undefined, until_ms: undefined }, { replace: true });
    void show(0);
  };
  const [admins, setAdmins] = createSignal<AdminIdentity[]>([]);
  // Which end of the trail the pager walks from. The server orders the whole matching set, so this
  // is a re-read rather than a re-sort of the page (ADR-0098 B3-3).
  const [order, setOrder] = createSignal<TrailOrder>("newest");

  // The trail. Un-scoped: the audit log is console-wide, not a tenant's — an admin reads it to ask
  // who did what across the whole installation, and scoping it to the chosen organisation would
  // silently answer a narrower question than the one asked.
  const trail = createAdminResource((_tenant, _store) =>
    api.listAuditPage(
      {
        entityType: entityType().trim() || undefined,
        action: action().trim() || undefined,
        actorAdminId: actor().trim() || undefined,
        ...narrowing(),
      },
      { limit: PAGE_SIZE, offset: offset() },
      order(),
    ),
  );
  const entries = () => trail.value()?.items ?? null;
  const total = () => trail.value()?.total ?? 0;

  /**
   * Move the pager and read that window, stepping back off a window that no longer exists.
   *
   * A page empty from somewhere other than the start means the matching set shrank under the pager
   * — usually a filter that just narrowed. Walking back beats an empty table over a non-zero count.
   */
  const show = async (from: number): Promise<void> => {
    let at = Math.max(0, from);
    for (;;) {
      setOffset(at);
      await trail.refetch();
      const page = trail.value();
      if (at === 0 || page === null || page.items.length > 0) {
        return;
      }
      at = Math.max(0, at - PAGE_SIZE);
    }
  };


  onMount(() => {
    // The roster fills the actor picker. A failure here is not worth a banner over the trail: the
    // picker degrades to "any admin" and the rest of the screen works, so it is logged and dropped.
    void api
      .listAdmins()
      .then(setAdmins)
      .catch(() => setAdmins([]));
  });

  /**
   * Re-reads the trail from the other end, starting at its first page.
   *
   * The table hands back the *column's* direction, and the column is the instant an action
   * happened, so an ascending caret means earliest-first. The route's two orders are named for the
   * trail rather than for a column, which is why this maps instead of passing the flag through.
   *
   * A page-four offset means nothing in the reversed order — it would name the fourth page from the
   * other end — so this returns to the start.
   */
  const applyOrder = (_field: string, columnDescends: boolean) => {
    setOrder(columnDescends ? "newest" : "oldest");
    void show(0);
  };

  const columns = (): Column<AuditEntry>[] => [
    {
      key: "when",
      header: t("audit.when"),
      // The one server-sortable column, and the only one worth sorting: `at` is what an audit trail
      // is ordered by, and the server reverses the whole matching set rather than this page.
      sortField: "at",
      cell: (row) => (
        <span class="text-sm text-ink-muted" title={absolute(row.at_ms)}>
          {formatRelativeAge(ageSeconds(row.at_ms))}
        </span>
      ),
    },
    {
      key: "actor",
      header: t("audit.actor"),
      // No sort, here or on the next two columns. Each already has an *exact filter* above, which
      // answers "what did this admin do" better than ordering a million-row trail by a
      // low-cardinality column ever would — and a `sortValue` would sort this page as if it were
      // the trail, the lie the DataTable doc disclaims. Ordering by them is `?sort=` if it is ever
      // asked for; it was deliberately not decided here (ADR-0098 B3-3).
      cell: (row) => (
        <div class="flex flex-wrap items-center gap-2">
          <span class="text-ink">{row.actor_email}</span>
          <StatusBadge tone="neutral" label={row.actor_role} />
        </div>
      ),
    },
    {
      key: "action",
      header: t("audit.action"),
      cell: (row) => <span class="font-medium text-ink" title={row.action}>{auditSentence(row.action)}</span>,
    },
    {
      key: "entity",
      header: t("audit.entity"),
      cell: (row) => <span class="text-sm text-ink">{row.entity_type}</span>,
    },
  ];

  return (
    <div>
      <Card title={t("audit.recent")}>
        <Toolbar>
          <TextField
            label={t("audit.filter.entityType")}
            value={entityType()}
            onInput={setEntityType}
            placeholder={t("audit.filter.entityTypeHint")}
          />
          <TextField
            label={t("audit.filter.action")}
            value={action()}
            onInput={setAction}
            placeholder={t("audit.filter.actionHint")}
          />
          <SelectField
            label={t("audit.filter.actor")}
            value={actor()}
            options={admins().map((admin) => ({
              value: admin.id,
              label: `${admin.name} (${admin.email})`,
            }))}
            onChange={setActor}
            placeholder={t("audit.filter.anyActor")}
          />
        </Toolbar>
        <Show when={narrowed()}>
          <p class="mb-3 flex flex-wrap items-center gap-2 text-sm text-ink-muted" data-audit-narrowed>
            {t("audit.narrowed")}
            <Button variant="ghost" size="sm" onClick={widen}>
              {t("audit.widen")}
            </Button>
          </p>
        </Show>
        {/* A refusal is its own state, not an empty trail: "nobody did anything" and "we could not
            look" are opposite answers on the screen that exists to answer who did what (D5). */}
        <Show when={failureOf(trail)}>
          {(message) => <Banner tone="danger" message={message()} />}
        </Show>
        <Show when={entries()} fallback={<Skeleton label={t("common.loading")} rows={5} />}>
          {(loaded) => (
            // No `searchText`: a client-side box would filter this page rather than the log, which
            // is the lie the DataTable doc warns about. The three fields above already search the
            // whole trail on the server — and did so even before this, unlike the box, which only
            // ever saw the newest 200 entries. Free-text across fields would be ADR-0098's `?q=`,
            // which on a trail of millions is a trigram-index decision and was not made in B3-3.
            //
            // `onSort` is what puts this table in server-sort mode, and until it was passed the
            // headers re-sorted the page — twenty-five rows arranged as if they were the trail.
            <DataTable
              columns={columns()}
              rows={loaded()}
              pageSize={PAGE_SIZE}
              serverTotal={total()}
              onPage={(next) => void show(next)}
              onSort={applyOrder}
              empty={<EmptyState title={t("audit.empty")} description={t("audit.emptyHint")} />}
              actionsHeader={t("common.actions")}
              actions={(row) => (
                <Button variant="secondary" onClick={() => setSelected(row)}>
                  {t("audit.details")}
                </Button>
              )}
            />
          )}
        </Show>
      </Card>

      <EntryDrawer entry={selected()} onClose={() => setSelected(null)} />
    </div>
  );
}

/** Which half of the change history is shown. */
type HistoryView = "all" | "settings";

/**
 * The change history (UX Phase 2): one screen for what changed, by whom. "Mọi thay đổi" is the audit
 * trail, every act on the console with its filters; "Cài đặt" is the settings history, each setting
 * in words at the place it was written, with its undo. The settings history keeps its own route.
 */
export function Audit() {
  const [view, setView] = createSignal<HistoryView>("all");
  return (
    <div>
      <PageHeader title={t("audit.title")} description={t("audit.description")} />
      <div class="mb-4">
        <Tabs
          label={t("audit.views")}
          tabs={[
            { key: "all", label: t("audit.viewAll") },
            { key: "settings", label: t("audit.viewSettings") },
          ]}
          active={view()}
          onSelect={setView}
        />
      </div>
      <Show when={view() === "settings"} fallback={<AuditPanel />}>
        <SettingsHistoryPanel />
      </Show>
    </div>
  );
}
