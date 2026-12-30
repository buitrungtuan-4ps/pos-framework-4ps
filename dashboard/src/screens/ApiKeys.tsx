// Per-tenant API-key provisioning (ADR-0037), on the authoring kit
// ([ADR-0121](../../../docs/adr/0121-one-way-to-author-an-entity.md)): list a tenant's keys in a
// sortable table, issue a new scoped key, and revoke one behind a confirmation. Deny-by-default: a
// key grants only the scopes ticked here.
//
// The token is shown **exactly once** — only its hash is stored — and that is the one thing on this
// screen the panel could not carry. `FormPanel` closes on success, which is right for a form and
// wrong for a result an operator has to copy before it is gone forever. So the token is a second,
// separate `Modal`, opened as the panel closes: "here is your key, copy it now" is a different
// sentence from "fill this in", and giving it its own dialog says so. The alternative — a
// `keepOpen` flag on `FormPanel` for this one screen — is how a kit starts collecting special
// cases, which is what ADR-0121 exists to stop.

import { createSignal, For, Show } from "solid-js";

import { api } from "../api/client";
import { type MessageKey, t } from "../i18n";
import { formatInstant } from "../lib/format";
import { onScopedContext, RequireContext } from "../lib/scoped";
import { tenantId } from "../state/session";
import { PlaceField } from "../components/PlaceField";
import {
  Banner,
  Button,
  Card,
  CheckboxField,
  PageHeader,
  Skeleton,
  StatusBadge,
} from "../components/ui";
import {
  type Column,
  ConfirmDialog,
  DataTable,
  EmptyState,
  FormPanel,
  Modal,
} from "../components/kit";
import { useEntityCrud } from "../lib/entity-crud";
import { toast } from "../components/Toast";
import { apiMessage } from "../lib/errors";
import type { ApiKeySummary, Store } from "../api/schemas";
import { technicalColumn } from "../components/technical-column";
import { createPartnerKey } from "../api/partner-keys";
import { ReferenceLink, partnerColumn, usePartnerFields, useRotation } from "./api-keys/partner";
import { chainStores } from "../lib/registry";

// The scopes that gate a live route. `relay_orders` belongs here because a store key without it
// leaves the order relay answering 403 on every poll while config-pull works fine — a half-connected
// store whose only symptom is a log line (roadmap-v3 E6).
//
// This list is now the whole vocabulary. `read_events` and `manage_webhooks` used to be absent from
// it while still existing in the cloud's `Scope` enum — so the picker was right and the API was not:
// `POST /admin/api-keys` accepted either name and issued a key whose scope list promised an
// authority no route consulted. Roadmap **Q5** removed both variants, so the API refuses them too.
const SCOPES: readonly { wire: string; key: MessageKey }[] = [
  { wire: "read_rollups", key: "scope.read_rollups" },
  { wire: "read_config", key: "scope.read_config" },
  { wire: "relay_orders", key: "scope.relay_orders" },
  { wire: "publish_events", key: "scope.publish_events" },
  { wire: "place_orders", key: "scope.place_orders" },
  { wire: "manage_devices", key: "scope.manage_devices" },
  { wire: "call_gateway", key: "scope.call_gateway" },
];

export function ApiKeys() {
  const [rows, setRows] = createSignal<ApiKeySummary[] | null>(null);
  const [stores, setStores] = createSignal<Store[]>([]);
  // Which store this key belongs to; "" is a tenant-wide integration key. A store's own credential
  // must name its store, because `/sync/stores/{id}/…` refuses a key that does not (S1).
  const [forStore, setForStore] = createSignal("");
  const [chosen, setChosen] = createSignal<Set<string>>(new Set());
  // Who holds the key, and where it may be used from (ADR-0287).
  const partner = usePartnerFields();
  // The issued token, held only until the operator dismisses it. Nothing persists it, here or
  // anywhere: the cloud stored the hash and cannot show this again.
  const [token, setToken] = createSignal("");
  const [error, setError] = createSignal("");
  // Two lifecycles, so revoking one key does not disable the issue form (ADR-0121 §3).
  const issue = useEntityCrud<ApiKeySummary>();
  const revocation = useEntityCrud<ApiKeySummary>();

  const load = async () => {
    setError("");
    try {
      const [keys, registered] = await Promise.all([
        api.listApiKeys(tenantId()),
        chainStores(api, tenantId()),
      ]);
      setStores(registered);
      setRows(keys);
    } catch (caught) {
      setError(apiMessage(caught));
    }
  };

  // Load on open and whenever the tenant changes — never with an empty context (F0).
  onScopedContext("tenant", () => void load());

  const toggle = (wire: string) => {
    const next = new Set(chosen());
    // `delete` answers whether it was there; only an absent scope is added.
    if (!next.delete(wire)) {
      next.add(wire);
    }
    setChosen(next);
  };

  const openIssue = () => {
    setForStore("");
    setChosen(new Set<string>());
    partner.reset();
    issue.create();
  };

  const submitIssue = () => {
    if (partner.missing() || chosen().size === 0) {
      issue.refuse(t(partner.missing() ? "apiKeys.partnerRequired" : "apiKeys.scopeRequired"));
      return;
    }
    void issue
      .run(async () => {
        const key = { scopes: [...chosen()], storeId: forStore(), ...partner.value() };
        const created = await createPartnerKey(tenantId(), key);
        // Set inside the write, so the token exists before `run` closes the panel and the second
        // dialog can open in the same tick. It is the only copy that will ever be shown.
        setToken(created.token);
      })
      .then((issued) => {
        if (issued) {
          toast.ok(t("apiKeys.created"));
          void load();
        }
      });
  };

  const rotation = useRotation(setToken, () => void load());

  const revoke = () => {
    const key = revocation.subject();
    if (!key) {
      return;
    }
    void revocation.run(() => api.revokeApiKey(key.id)).then((revoked) => {
      if (revoked) {
        toast.ok(t("apiKeys.revokeDone"));
        void load();
      } else {
        // The confirm closed itself only on success; a refusal leaves it open with the message, and
        // the page banner would duplicate it.
        toast.error(revocation.error());
      }
    });
  };

  // A key's registered store name, the raw ULID if the registry has no row for it, or the
  // tenant-wide label when it is bound to no store at all.
  const storeLabel = (row: ApiKeySummary) =>
    row.store_id === null
      ? t("apiKeys.tenantWide")
      : (stores().find((store) => store.store_id === row.store_id)?.name ?? row.store_id);

  const formatMoment = (ms: number) => formatInstant(ms);

  // A key past its expiry stops working, and the console said "Active" (production-readiness O4):
  // `expires_at_ms` was served from the day the key store was written and this screen never read it.
  // Revoked outranks expired — a revoked key was deliberately killed, which is the more useful thing
  // to know about it.
  const isExpired = (row: ApiKeySummary) =>
    row.expires_at_ms !== null && row.expires_at_ms <= Date.now();

  const statusTone = (row: ApiKeySummary) =>
    row.revoked || isExpired(row) ? ("disabled" as const) : ("active" as const);

  const statusLabel = (row: ApiKeySummary): MessageKey => {
    if (row.revoked) {
      return "status.revoked";
    }
    return isExpired(row) ? "status.expired" : "status.active";
  };

  const columns = (): Column<ApiKeySummary>[] => [
    partnerColumn(),
    {
      key: "store",
      header: t("apiKeys.store"),
      cell: (row) => <span class="text-ink">{storeLabel(row)}</span>,
      sortValue: (row) => storeLabel(row),
    },
    {
      key: "scopes",
      header: t("apiKeys.scopes"),
      cell: (row) => <span class="text-ink-muted">{row.scopes.join(", ")}</span>,
    },
    {
      key: "status",
      header: t("apiKeys.status"),
      cell: (row) => <StatusBadge tone={statusTone(row)} label={t(statusLabel(row))} />,
      sortValue: (row) => statusLabel(row),
    },
    {
      key: "expires",
      header: t("apiKeys.expires"),
      cell: (row) => (
        <span class="text-ink-muted">
          {row.expires_at_ms === null ? t("apiKeys.neverExpires") : formatMoment(row.expires_at_ms)}
        </span>
      ),
      // Never-expiring keys sort last: a key with an end date is the one an operator is looking for.
      sortValue: (row) => row.expires_at_ms ?? Number.MAX_SAFE_INTEGER,
    },
    technicalColumn((row) => row.id, t("apiKeys.id")),
  ];

  return (
    <div>
      <PageHeader title={t("apiKeys.title")} description={t("apiKeys.description")} />
      <RequireContext need="tenant">
        <div class="flex flex-col gap-6">
          <Card
            title={t("apiKeys.list")}
            actions={
              <div class="flex items-center gap-3">
                <ReferenceLink />
                <Button onClick={openIssue}>{t("apiKeys.create")}</Button>
              </div>
            }
          >
            <Show when={error()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
            <Show when={rows()} fallback={<Skeleton label={t("common.loading")} rows={4} />}>
              {(loaded) => (
                <DataTable
                  columns={columns()}
                  rows={loaded()}
                  searchText={(row) => `${row.id} ${row.label ?? ""} ${storeLabel(row)} ${row.scopes.join(" ")}`}
                  pageSize={12}
                  empty={<EmptyState title={t("apiKeys.empty")} />}
                  actionsHeader={t("common.actions")}
                  actions={(row) => (
                    <Show when={!row.revoked}>
                      <div class="flex gap-2">
                        <Show when={!isExpired(row)}>{rotation.button(row)}</Show>
                        <Button
                          variant="danger-ghost"
                          disabled={revocation.saving()}
                          onClick={() => revocation.confirm(row)}
                        >
                          {t("action.revoke")}
                        </Button>
                      </div>
                    </Show>
                  )}
                />
              )}
            </Show>
          </Card>

        </div>

        <FormPanel
          crud={issue}
          createTitle={t("apiKeys.create")}
          editTitle={t("apiKeys.create")}
          submitLabel={t("action.create")}
          onSubmit={submitIssue}
          dirty={() => chosen().size > 0 || forStore() !== "" || partner.dirty()}
        >
          {partner.fields()}
          <PlaceField
            label={t("apiKeys.storeLabel")}
            value={forStore()}
            options={stores().map((store) => ({ value: store.store_id, label: store.name }))}
            onChange={setForStore}
            optional placeholder={t("apiKeys.tenantWide")}
            hint={t("apiKeys.storeHint")}
          />
          <fieldset class="flex flex-col gap-2">
            <legend class="mb-1 text-sm font-medium text-ink">{t("apiKeys.scopesLabel")}</legend>
            <For each={SCOPES}>
              {(scope) => (
                <CheckboxField
                  label={t(scope.key)}
                  checked={chosen().has(scope.wire)}
                  onChange={() => toggle(scope.wire)}
                />
              )}
            </For>
          </fieldset>
        </FormPanel>

        {/* The token, once. A separate dialog from the form that made it, because it says a
            different thing: the form asked for input, this hands back something that cannot be
            recovered. Dismissing it drops the only copy the console will ever hold. */}
        <Modal
          open={token() !== ""}
          title={t("apiKeys.tokenTitle")}
          closeLabel={t("action.close")}
          onClose={() => setToken("")}
          footer={<Button onClick={() => setToken("")}>{t("action.close")}</Button>}
        >
          <Banner tone="ok" message={t("apiKeys.tokenOnce")} />
          <code data-outcome="api-key-shown" class="mt-3 block break-all rounded-token border border-line bg-surface-raised p-2 text-xs text-ink">
            {token()}
          </code>
        </Modal>

        {rotation.dialog()}

        <ConfirmDialog
          open={revocation.mode() === "confirming"}
          title={t("apiKeys.revokeTitle")}
          message={t("apiKeys.revokeMessage")}
          confirmLabel={t("action.revoke")}
          cancelLabel={t("action.cancel")}
          closeLabel={t("action.close")}
          danger
          busy={revocation.saving()}
          onConfirm={revoke}
          onCancel={revocation.close}
        />
      </RequireContext>
    </div>
  );
}
