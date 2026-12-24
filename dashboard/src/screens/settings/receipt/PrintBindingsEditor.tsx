// The editor for `receipt.print_bindings` (ADR-0297), which the settings screen draws for a setting
// of that kind: one row per binding, naming the act and document, where it prints and how many
// copies. A named station or printer is the chosen store's own, so those two targets are offered
// only when the scope is one store, from that store's stations and approved printers. A kitchen
// ticket's binding may name a named template, offered from those written at any scope; the cloud
// checks that every store the write reaches holds it (ADR-0297 decision 2). Writing
// needs `console.print_bindings.manage`; without it the rows are shown read-only with what is
// missing. Nothing here is personal data.

import { createResource, Index, Show } from "solid-js";

import { api } from "../../../api/client";
import type { Json } from "../../../api/types";
import { Button, NumberField, SelectField } from "../../../components/ui";
import { t, tFromServer } from "../../../i18n";
import { actingAdmin } from "../../../state/session";
import {
  type BindingFault,
  bindingsFault,
  COPIES_MAX,
  newBinding,
  PAIRS,
  pairKey,
  type PrintBinding,
  readBindings,
  targetsOf,
  toValue,
  withPair,
  withTarget,
} from "../../../lib/print-bindings";
import { TEMPLATED_KINDS, templateIdsFor } from "../../../lib/document-templates";

/** The permission a write needs beyond `console.config.publish` (ADR-0297 decision 6). */
export const PRINT_BINDINGS_PERMISSION = "console.print_bindings.manage";

/** The roles the cloud's catalogue grants it. */
const PRINT_BINDERS: ReadonlySet<string> = new Set(["owner", "admin", "ops"]);

/** Whether the signed-in person holds the permission. */
export function mayBind(): boolean {
  const role = actingAdmin()?.role;
  return role !== undefined && PRINT_BINDERS.has(role);
}

const BY_STORE = new Set(["PRINT_TARGET_STATION", "PRINT_TARGET_PRINTER"]);

const label = (token: string) => tFromServer(`settings.value.${token}`, token);

function faultText(fault: BindingFault): string {
  switch (fault.kind) {
    case "too_many":
      return t("settings.printBindings.fault.tooMany", { max: fault.max });
    case "copies":
      return t("settings.printBindings.fault.copies", { id: fault.id, max: COPIES_MAX });
    case "switched":
      return t("settings.printBindings.fault.switched", { id: fault.id });
    case "needs_place":
      return t("settings.printBindings.fault.needsPlace", { id: fault.id });
  }
}

/** The stations and approved printers of one store, as select options. */
async function storePlaces(tenant: string, store: string) {
  const [stations, devices] = await Promise.all([
    api.listStations(tenant, store),
    api.listStoreDevices(tenant, store, "approved"),
  ]);
  return {
    stations: stations.map((station) => ({ value: station.station_id, label: station.name })),
    printers: devices
      .filter((device) => device.kind === "printer")
      .map((device) => ({ value: device.id, label: device.name })),
  };
}

export function PrintBindingsEditor(props: {
  tenantId: string;
  /** The store the value is for, or `null` at a wider scope. */
  storeId: string | null;
  value: Json | undefined;
  disabled: boolean;
  onChange: (value: Json) => void;
}) {
  const bindings = () => readBindings(props.value);
  const [places] = createResource(
    () => (props.storeId === null ? null : [props.tenantId, props.storeId] as const),
    ([tenant, store]) => storePlaces(tenant, store),
  );
  const [written] = createResource(() => props.tenantId, (tenant) => api.listSettingValues(tenant));
  const templateOptions = (kind: string) => [
    { value: "", label: t("settings.printBindings.noTemplate") },
    ...templateIdsFor(written.error ? [] : (written() ?? []), kind).map((id) => ({ value: id, label: id })),
  ];
  const withTemplate = (binding: PrintBinding, id: string): PrintBinding => {
    const { template_id: _old, ...rest } = binding;
    return id === "" ? rest : { ...rest, template_id: id };
  };
  const disabled = () => props.disabled || !mayBind();
  const write = (next: readonly PrintBinding[]) => props.onChange(toValue(next));
  const set = (index: number, binding: PrintBinding) =>
    write(bindings().map((row, at) => (at === index ? binding : row)));
  const targets = (binding: PrintBinding) =>
    targetsOf(binding)
      .filter((target) => props.storeId !== null || !BY_STORE.has(target))
      .map((target) => ({ value: target, label: label(target) }));
  const pairs = PAIRS.map((pair) => ({
    value: pairKey(pair.when, pair.kind),
    label: t("settings.printBindings.pair", {
      when: tFromServer(`settings.printBindings.when.${pair.when}`, pair.when),
      document: label(pair.kind),
    }),
  }));

  return (
    <div class="flex flex-col gap-3">
      <Show when={!mayBind()}>
        <p class="text-sm text-ink-muted">
          {t("errors.youNeed", {
            permission: tFromServer(`permission.${PRINT_BINDINGS_PERMISSION}`, PRINT_BINDINGS_PERMISSION),
          })}
        </p>
      </Show>
      <Show when={bindings().length === 0}>
        <p class="text-sm text-ink-muted">{t("settings.printBindings.none")}</p>
      </Show>
      <Index each={bindings()}>
        {(binding, index) => (
          <div class="grid gap-2 rounded-token border border-line p-3 sm:grid-cols-4">
            <SelectField label={t("settings.printBindings.prints")} value={pairKey(binding().when, binding().document_kind)}
              options={pairs} disabled={disabled()} onChange={(key) => set(index, withPair(binding(), key))} />
            <SelectField label={t("settings.printBindings.at")} value={binding().target} options={targets(binding())}
              disabled={disabled()} onChange={(target) => set(index, withTarget(binding(), target))} />
            <Show when={binding().target === "PRINT_TARGET_STATION"}>
              <SelectField label={t("settings.printBindings.station")} value={binding().station_id ?? ""}
                options={places()?.stations ?? []} placeholder={t("settings.printBindings.choose")} disabled={disabled()}
                onChange={(station_id) => set(index, { ...binding(), station_id })} />
            </Show>
            <Show when={binding().target === "PRINT_TARGET_PRINTER"}>
              <SelectField label={t("settings.printBindings.printer")} value={binding().device_id ?? ""}
                options={places()?.printers ?? []} placeholder={t("settings.printBindings.choose")} disabled={disabled()}
                onChange={(device_id) => set(index, { ...binding(), device_id })} />
            </Show>
            <Show when={TEMPLATED_KINDS.includes(binding().document_kind)}>
              <SelectField label={t("settings.printBindings.template")} value={binding().template_id ?? ""}
                options={templateOptions(binding().document_kind)} disabled={disabled()}
                onChange={(id) => set(index, withTemplate(binding(), id))} />
            </Show>
            <NumberField label={t("settings.printBindings.copies")} value={binding().copies} min={0} max={COPIES_MAX}
              step={1} disabled={disabled()} onChange={(copies) => set(index, { ...binding(), copies: copies ?? 0 })} />
            <div class="flex items-end">
              <Button variant="secondary" disabled={disabled()}
                onClick={() => write(bindings().filter((_, at) => at !== index))}>
                {t("settings.printBindings.remove")}
              </Button>
            </div>
          </div>
        )}
      </Index>
      <Show when={bindingsFault(bindings())}>{(found) => <p class="text-sm text-danger">{faultText(found())}</p>}</Show>
      <div>
        <Button variant="secondary" disabled={disabled()} onClick={() => write([...bindings(), newBinding(bindings())])}>
          {t("settings.printBindings.add")}
        </Button>
      </div>
    </div>
  );
}
