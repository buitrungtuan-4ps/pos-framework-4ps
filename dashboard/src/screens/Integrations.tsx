// The Integrations screen: which vendor serves this tenant, per family, and how to reach it
// ([ADR-0153](../../../docs/adr/0153-a-vendor-is-a-provider-the-cloud-chooses.md)).
//
// An operator switches a store's e-invoice provider, adds a second delivery marketplace or points
// the ledger at a new ERP here, and nothing is released: a *connection* names a provider from the
// cloud's catalogue, the scope it serves, and the provider's settings. The settings form is drawn
// from the provider's own schema (`ProviderFields`), so a vendor added to the cloud needs no screen.
//
// Credentials are write-only. The cloud seals a secret the moment it arrives and never sends one
// back — a row says only which secrets are set — so the form never shows a stored password and an
// edit that leaves one blank keeps it. Nothing on this screen is personal data: vendor endpoints,
// merchant codes and sealed credentials are T2 configuration.

import { createMemo, createSignal, For, Show } from "solid-js";

import { ApiError, api } from "../api/client";
import { type MessageKey, t, tFromServer } from "../i18n";
import { withStaleReload } from "../lib/errors";
import { createAdminResource, failureOf } from "../lib/resource";
import { RequireContext } from "../lib/scoped";
import { storeId, storeName, tenantId } from "../state/session";
import {
  Banner,
  Button,
  Card,
  CheckboxField,
  PageHeader,
  SelectField,
  StatusBadge,
  TextField,
} from "../components/ui";
import {
  type Column,
  ConfirmDialog,
  DataTable,
  EmptyState,
  FormPanel,
  RowActions,
} from "../components/kit";
import { ConnectionSettings } from "../components/ConnectionSettings";
import { processingHint } from "../lib/cell-country";
import { useEntityCrud } from "../lib/entity-crud";
import { toast } from "../components/Toast";
import { PublishIntegrations } from "./integrations/PublishIntegrations";
import type {
  Connection,
  ConnectionInput,
} from "../api/schemas";
import { technicalColumn } from "../components/technical-column";
import { createConnectionForm, providerName, scopeLabel } from "./integrations/connection-form";
import { createHealth, healthColumn } from "./integrations/health";

/**
 * A kind of external system the store works with (ADR-0153), as this screen groups providers. The
 * wire's `family` is a plain string; a provider of a family not listed here is not shown in a group.
 */
type IntegrationFamily =
  | "INTEGRATION_FAMILY_E_INVOICE"
  | "INTEGRATION_FAMILY_QR_PAYMENT"
  | "INTEGRATION_FAMILY_CARD_TERMINAL"
  | "INTEGRATION_FAMILY_DELIVERY"
  | "INTEGRATION_FAMILY_COURIER"
  | "INTEGRATION_FAMILY_ERP";

/** The families in the order the screen lists them, each with its name and what it is for. */
const FAMILIES: readonly {
  readonly family: IntegrationFamily;
  readonly title: MessageKey;
  readonly hint: MessageKey;
}[] = [
  {
    family: "INTEGRATION_FAMILY_E_INVOICE",
    title: "integrations.family.einvoice",
    hint: "integrations.family.einvoiceHint",
  },
  {
    family: "INTEGRATION_FAMILY_QR_PAYMENT",
    title: "integrations.family.qr",
    hint: "integrations.family.qrHint",
  },
  {
    family: "INTEGRATION_FAMILY_CARD_TERMINAL",
    title: "integrations.family.card",
    hint: "integrations.family.cardHint",
  },
  {
    family: "INTEGRATION_FAMILY_DELIVERY",
    title: "integrations.family.delivery",
    hint: "integrations.family.deliveryHint",
  },
  {
    family: "INTEGRATION_FAMILY_COURIER",
    title: "integrations.family.courier",
    hint: "integrations.family.courierHint",
  },
  {
    family: "INTEGRATION_FAMILY_ERP",
    title: "integrations.family.erp",
    hint: "integrations.family.erpHint",
  },
];

/** Where the vendor processes data, flagged when it is not the cell's home country (ADR-0179 C7). */
function processingCell(row: Connection) {
  return (
    <Show
      when={row.processing_country}
      fallback={<span class="text-sm text-ink-muted">{t("integrations.processingUnknown")}</span>}
    >
      {(country) => (
        <StatusBadge
          tone={row.processing_outside_cell ? "danger" : "neutral"}
          label={
            row.processing_outside_cell
              ? t("integrations.processingAbroad", { country: country() })
              : country()
          }
        />
      )}
    </Show>
  );
}

export function Integrations() {
  const catalogue = createAdminResource(() => api.listProviders(), { scope: "tenant" });
  const connections = createAdminResource((tenant) => api.listConnections(tenant), {
    scope: "tenant",
  });
  const providers = () => catalogue.value()?.providers ?? [];
  const providerById = createMemo(() => new Map(providers().map((p) => [p.provider_id, p])));

  const editor = useEntityCrud<Connection>();
  const deletion = useEntityCrud<Connection>();
  // Which family the editor is adding to — the provider picker lists only that family's vendors.
  const [family, setFamily] = createSignal<string>("INTEGRATION_FAMILY_E_INVOICE");
  const form = createConnectionForm(editor, (id) => providerById().get(id));
  const { providerId, name, scope, scopeId, enabled, values, secrets, clearing, processing } = form;

  const chosen = () => providerById().get(providerId());
  const inFamily = (wanted: string) =>
    providers().filter((provider) => provider.family === wanted);
  const rowsIn = (wanted: IntegrationFamily) =>
    (connections.value() ?? []).filter(
      (row) => providerById().get(row.provider_id)?.family === wanted,
    );

  const openCreate = (forFamily: IntegrationFamily) => {
    setFamily(forFamily);
    form.create(() => form.clear(inFamily(forFamily)[0]?.provider_id ?? ""));
  };

  const openEdit = (row: Connection) => {
    setFamily(providerById().get(row.provider_id)?.family ?? "INTEGRATION_FAMILY_E_INVOICE");
    form.open(row);
  };

  const chooseScope = (next: string) => {
    if (next === "CONNECTION_SCOPE_STORE") {
      form.setScope("CONNECTION_SCOPE_STORE");
      form.setScopeId(storeId());
      return;
    }
    // A brand or another store the connection already served stays as it was; the picker offers
    // the tenant and the store in context, and an unchanged choice keeps the rest.
    const existing = editor.subject();
    if (existing && next === existing.scope_level) {
      form.setScope(existing.scope_level);
      form.setScopeId(existing.scope_id);
      return;
    }
    form.setScope("CONNECTION_SCOPE_TENANT");
    form.setScopeId(undefined);
  };

  const scopeOptions = () => {
    const options = [
      { value: "CONNECTION_SCOPE_TENANT", label: t("integrations.scope.tenant") },
    ];
    const existing = editor.subject();
    if (existing && existing.scope_level === "CONNECTION_SCOPE_BRAND") {
      options.push({ value: "CONNECTION_SCOPE_BRAND", label: t("integrations.scope.brand") });
    }
    if (storeId() || scope() === "CONNECTION_SCOPE_STORE") {
      options.push({
        value: "CONNECTION_SCOPE_STORE",
        label:
          scope() === "CONNECTION_SCOPE_STORE" && scopeId() && scopeId() !== storeId()
            ? t("integrations.scope.otherStore")
            : t("integrations.scope.store", { store: storeName() }),
      });
    }
    return options;
  };

  // An edit is conditional on the version it was read at (ADR-0094): somebody else saving first is
  // a `412`, answered with a sentence naming what changed and a reload.
  const conditional = <T,>(write: () => Promise<T>) =>
    withStaleReload(write, form.reload(connections.refetch, connections.value, (row) => row.connection_id), t("integrations.stale"));

  // A refusal that names settings fields reads as the fields' own labels, so the operator knows
  // which inputs to fix; any other refusal passes through as the server said it.
  const explained = async <T,>(write: () => Promise<T>): Promise<T> => {
    try {
      return await write();
    } catch (caught) {
      if (caught instanceof ApiError) {
        const fields = caught.details
          .map((detail) => detail.field)
          .filter((field): field is string => typeof field === "string")
          .filter((field) => field.startsWith("settings."))
          .map((field) => field.slice("settings.".length))
          .map((key) => {
            const field = chosen()?.fields.find((candidate) => candidate.key === key);
            return field ? tFromServer(field.label_key, field.key) : key;
          });
        if (fields.length > 0) {
          throw new Error(t("integrations.settingsRefused", { fields: fields.join(", ") }));
        }
      }
      throw caught;
    }
  };

  const save = () => {
    const label = name().trim();
    if (!chosen()) {
      editor.refuse(t("integrations.providerRequired"));
      return;
    }
    if (!label) {
      editor.refuse(t("integrations.nameRequired"));
      return;
    }
    const typedSecrets = Object.fromEntries(
      Object.entries(secrets()).filter(([, value]) => value !== ""),
    );
    // The processing country is where the provider handles the data (ADR-0179 C7).
    const input: ConnectionInput = {
      provider_id: providerId(),
      scope_level: scope(),
      ...(scopeId() ? { scope_id: scopeId() } : {}),
      display_name: label,
      enabled: enabled(),
      settings: values(),
      secrets: typedSecrets,
      clear_secrets: clearing(),
      processing_country: processing().trim().toUpperCase() || undefined,
    };
    const target = editor.subject();
    void editor
      .run(() =>
        conditional(() =>
          explained(() =>
            target
              ? api.updateConnection(tenantId(), target.connection_id, target.etag, input)
              : api.createConnection(tenantId(), input),
          ),
        ),
      )
      .then((saved) => {
        if (saved) {
          toast.ok(t("integrations.saved"));
          void connections.refetch();
        }
      });
  };

  const remove = () => {
    const row = deletion.subject();
    if (!row) {
      return;
    }
    void deletion
      .run(() => api.deleteConnection(tenantId(), row.connection_id))
      .then((deleted) => {
        if (deleted) {
          toast.ok(t("integrations.deleted"));
          void connections.refetch();
        } else {
          toast.error(deletion.error());
        }
      });
  };

  const health = createHealth();
  const columns = (): Column<Connection>[] => [
    {
      key: "name",
      header: t("integrations.name"),
      cell: (row) => (
        <div>
          <div>{row.display_name}</div>
          <div class="text-sm text-ink-muted">
            {providerName(providerById().get(row.provider_id), row.provider_id)}
          </div>
        </div>
      ),
      sortValue: (row) => row.display_name,
    },
    {
      key: "scope",
      header: t("integrations.scope"),
      cell: (row) => <span class="text-sm">{scopeLabel(row)}</span>,
    },
    healthColumn(health, tenantId),
    { key: "processing", header: t("integrations.processing"), cell: processingCell },
    {
      key: "secrets",
      header: t("integrations.credentials"),
      cell: (row) => (
        <span class="text-sm text-ink-muted">
          {row.secrets_set.length > 0
            ? t("integrations.credentialsSet", { count: row.secrets_set.length })
            : t("integrations.credentialsNone")}
        </span>
      ),
    },
    technicalColumn((row) => row.connection_id, t("integrations.id")),
  ];

  return (
    <div>
      <PageHeader title={t("integrations.title")} description={t("integrations.description")} />
      <RequireContext need="tenant">
        <Show when={failureOf(catalogue) ?? failureOf(connections)}>
          {(message) => <Banner tone="danger" message={message()} />}
        </Show>
        {/* Every family is shown (ADR-0270): one whose providers this cloud has none of yet says so,
            rather than leaving HQ to wonder where card terminals went. */}
        <For each={FAMILIES}>
          {(entry) => (
            <Card
              title={t(entry.title)}
              actions={
                <Show when={inFamily(entry.family).length > 0}>
                  <Button onClick={() => openCreate(entry.family)}>{t("integrations.connect")}</Button>
                </Show>
              }
            >
              <p class="mb-3 text-sm text-ink-muted">{t(entry.hint)}</p>
              <Show
                when={inFamily(entry.family).length > 0 || rowsIn(entry.family).length > 0}
                fallback={
                  <p class="text-sm text-ink" data-testid="integrations-no-provider" data-family={entry.family}>
                    {t("integrations.noProvider")}
                  </p>
                }
              >
                <DataTable
                  columns={columns()}
                  rows={rowsIn(entry.family)}
                  searchText={(row) => `${row.display_name} ${row.provider_id}`}
                  pageSize={8}
                  empty={
                    <EmptyState
                      title={t("integrations.empty")}
                      description={t("integrations.emptyHint", {
                        providers: inFamily(entry.family)
                          .map((provider) => providerName(provider, provider.provider_id))
                          .join(", "),
                      })}
                    />
                  }
                  actionsHeader={t("common.actions")}
                  actions={(row) => (
                    <RowActions label={t("common.actions")}>
                      <Button
                        size="sm"
                        class="justify-start"
                        variant="ghost"
                        onClick={() => openEdit(row)}
                      >
                        {t("action.edit")}
                      </Button>
                      <Button
                        size="sm"
                        class="justify-start"
                        variant="danger-ghost"
                        onClick={() => deletion.confirm(row)}
                      >
                        {t("action.delete")}
                      </Button>
                    </RowActions>
                  )}
                />
              </Show>
            </Card>
          )}
        </For>

        <FormPanel
          crud={editor}
          createTitle={t("integrations.new")}
          editTitle={t("integrations.edit")}
          submitLabel={t("action.save")}
          onSubmit={save}
          dirty={() => form.dirty() || Object.keys(secrets()).length > 0 || clearing().length > 0}
        >
          <div class="flex flex-col gap-4">
            <SelectField
              label={t("integrations.provider")}
              value={providerId()}
              options={inFamily(family()).map((provider) => ({
                value: provider.provider_id,
                label: provider.sandbox
                  ? t("integrations.providerSandbox", {
                      name: providerName(provider, provider.provider_id),
                    })
                  : providerName(provider, provider.provider_id),
              }))}
              // Switching vendor drops the old vendor's settings and secrets, as the cloud does.
              onChange={(next) => form.takeVendor(next, {})}
              hint={t("integrations.providerHint")}
            />
            <TextField
              label={t("integrations.name")}
              value={name()}
              onInput={form.setName}
              placeholder={t("integrations.namePlaceholder")}
            />
            <SelectField
              label={t("integrations.scope")}
              value={scope()}
              options={scopeOptions()}
              onChange={chooseScope}
              hint={t("integrations.scopeHint")}
            />
            <CheckboxField
              label={t("integrations.enabledLabel")}
              checked={enabled()}
              onChange={form.setEnabled}
              hint={t("integrations.enabledHint")}
            />
            <TextField
              label={t("integrations.processing")}
              value={processing()}
              onInput={form.setProcessing}
              placeholder={t("integrations.processingPlaceholder")}
              hint={processingHint(processing())}
            />
            <Show when={chosen()}>
              {(provider) => (
                <ConnectionSettings
                  provider={provider()}
                  values={values()}
                  setValues={form.setValues}
                  secrets={secrets()}
                  setSecrets={form.setSecrets}
                  secretsSet={
                    editor.subject()?.provider_id === providerId()
                      ? (editor.subject()?.secrets_set ?? [])
                      : []
                  }
                  clearing={clearing()}
                  setClearing={form.setClearing}
                />
              )}
            </Show>
          </div>
        </FormPanel>

        <ConfirmDialog
          open={deletion.mode() === "confirming"}
          title={t("integrations.deleteTitle")}
          message={t("integrations.deleteMessage")}
          confirmLabel={t("action.delete")}
          cancelLabel={t("action.cancel")}
          closeLabel={t("action.close")}
          danger
          busy={deletion.saving()}
          typeToConfirm={deletion.subject()?.display_name ?? ""}
          typePrompt={t("integrations.deleteTypePrompt")}
          onConfirm={remove}
          onCancel={deletion.close}
        />
        <PublishIntegrations connections={connections.value()} />
      </RequireContext>
    </div>
  );
}
