// The connection form's state: what the operator typed, how it opens on a row, and what each field
// holds in one, so a form somebody else's save has overtaken moves onto theirs (`lib/edit-form.ts`).

import { createSignal } from "solid-js";

import type { Connection, ConnectionScopeLevel, Provider, SettingValue } from "../../api/schemas";
import { t, tFromServer } from "../../i18n";
import { createEditForm, type FormField, formField, plain } from "../../lib/edit-form";
import type { EntityCrud } from "../../lib/entity-crud";
import { storeId, storeName } from "../../state/session";

/** Which layer a connection serves, as the table names it. */
export function scopeLabel(row: Pick<Connection, "scope_level" | "scope_id">): string {
  switch (row.scope_level) {
    case "CONNECTION_SCOPE_BRAND":
      return t("integrations.scope.brand");
    case "CONNECTION_SCOPE_STORE":
      return row.scope_id === storeId()
        ? t("integrations.scope.store", { store: storeName() })
        : t("integrations.scope.otherStore");
    default:
      return t("integrations.scope.tenant");
  }
}

/** A provider's name: its translation when this console ships one, else its id. */
export function providerName(provider: Provider | undefined, providerId: string): string {
  return provider ? tFromServer(provider.name_key, provider.provider_id) : providerId;
}

export function createConnectionForm(editor: EntityCrud<Connection>, provider: (id: string) => Provider | undefined) {
  const [providerId, setProviderId] = createSignal("");
  const [name, setName] = createSignal("");
  const [scope, setScope] = createSignal<ConnectionScopeLevel>("CONNECTION_SCOPE_TENANT");
  const [scopeId, setScopeId] = createSignal<string | undefined>(undefined);
  const [enabled, setEnabled] = createSignal(true);
  const [values, setValues] = createSignal<Record<string, SettingValue>>({});
  const [secrets, setSecrets] = createSignal<Record<string, string>>({});
  const [clearing, setClearing] = createSignal<string[]>([]);
  const [processing, setProcessing] = createSignal("");

  /** The vendor and its settings, without the last one's secrets: one vendor's key is never another's. */
  const takeVendor = (id: string, settings: Record<string, SettingValue>) => {
    setProviderId(id);
    setValues({ ...settings });
    setSecrets({});
    setClearing([]);
  };
  const vendor: FormField<Connection> = {
    take: (row) => takeVendor(row.provider_id, row.settings),
    typed: providerId,
    move: (opened, now) => {
      if (opened.provider_id === now.provider_id) {
        return null;
      }
      // Settings typed for the old vendor mean nothing to the new one, so there is nothing to keep.
      takeVendor(now.provider_id, now.settings);
      const value = providerName(provider(now.provider_id), now.provider_id);
      return { kept: false, said: t("form.changedTo", { field: t("integrations.provider"), value }) };
    },
  };
  const setting = ({ key, kind, label_key }: Provider["fields"][number]) =>
    formField<Connection, SettingValue | undefined>(
      () => tFromServer(label_key, key),
      () => values()[key],
      (value) => setValues(({ [key]: _, ...rest }) => (value === undefined ? rest : { ...rest, [key]: value })),
      (row) => row.settings[key],
      (value) => (kind === "SETTING_KIND_CHOICE" && typeof value === "string" ? tFromServer(`${label_key}.${value}`, value) : plain(value)),
    );
  const fields = () => [
    vendor,
    formField<Connection, string>("integrations.name", name, setName, (row) => row.display_name),
    formField<Connection, readonly [ConnectionScopeLevel, string | undefined]>(
      "integrations.scope",
      () => [scope(), scopeId()],
      ([level, id]) => {
        setScope(level);
        setScopeId(id);
      },
      (row) => [row.scope_level, row.scope_id ?? undefined],
      ([level, id]) => scopeLabel({ scope_level: level, scope_id: id }),
    ),
    formField<Connection, boolean>("integrations.enabledLabel", enabled, setEnabled, (row) => row.enabled),
    formField<Connection, string>("integrations.processing", processing, setProcessing, (row) => row.processing_country ?? ""),
    ...(provider(providerId())?.fields ?? []).map(setting),
  ];

  /** Empties the form for a new connection to the vendor `id`. */
  const clear = (id: string) => {
    takeVendor(id, {});
    setName("");
    setScope("CONNECTION_SCOPE_TENANT");
    setScopeId(undefined);
    setEnabled(true);
    setProcessing("");
  };
  return {
    ...createEditForm(editor, fields),
    clear,
    takeVendor,
    providerId,
    name,
    setName,
    scope,
    setScope,
    scopeId,
    setScopeId,
    enabled,
    setEnabled,
    values,
    setValues,
    secrets,
    setSecrets,
    clearing,
    setClearing,
    processing,
    setProcessing,
  };
}
