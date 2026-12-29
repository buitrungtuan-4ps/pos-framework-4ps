// A till's device class on the Devices screen's Terminals card (ADR-0201 decision 3): which class
// of device the till bound to a terminal is, so it draws a package screen's layout for that class
// instead of reading one from its screen. Kept out of `../Devices.tsx`, which is at its size
// baseline; the card mounts the column, the action and the form this hands it.
//
// Saving is conditional on the version the terminal was read at, as its float is (ADR-0094), and
// the store hears it on the next publish. An empty choice is "read it from the screen".

import { createSignal, type JSX } from "solid-js";

import { api } from "../../api/client";
import type { DeviceProposalSummary } from "../../api/schemas";
import { type Column, FormPanel } from "../../components/kit";
import { Button, SelectField } from "../../components/ui";
import { t } from "../../i18n";
import { formField } from "../../lib/edit-form";
import { DEVICE_CLASSES } from "../../lib/screen-tree";
import { deviceName } from "../packages/screens/names";
import { createDeviceForm, type Device, type DeviceList } from "./device-form";

/** A till's class, the screen's where nobody said. */
export function deviceClassLabel(token: string | null): string {
  return token === null ? t("devices.deviceClassScreen") : deviceName(token);
}

/** The column, the row's action and the form for a till's device class. */
export function createTerminalClass(list: DeviceList) {
  const [choice, setChoice] = createSignal("");
  const form = createDeviceForm(list, [
    formField<Device, string>("devices.deviceClass", choice, setChoice, (row) => row.device_class ?? "", (token) => deviceClassLabel(token || null)),
  ]);
  const save = () =>
    void form.save(
      (tenant, terminal) => api.setTerminalDeviceClass(tenant, terminal.id, choice() || null, terminal.version),
      () => t("devices.deviceClassSaved"),
    );
  const column: Column<DeviceProposalSummary> = {
    key: "deviceClass",
    header: t("devices.deviceClass"),
    cell: (row) => (
      <span class={row.device_class === null ? "text-ink-muted" : "text-ink"}>{deviceClassLabel(row.device_class)}</span>
    ),
  };
  const action = (row: DeviceProposalSummary): JSX.Element => (
    <Button
      variant="secondary"
      onClick={() => form.open(row)}
    >
      {t("devices.chooseDeviceClass")}
    </Button>
  );
  const Panel = (): JSX.Element => (
    <FormPanel
      crud={form.crud}
      createTitle={t("devices.deviceClassTitle")}
      editTitle={t("devices.deviceClassTitle")}
      submitLabel={t("action.save")}
      onSubmit={save}
      as="modal"
    >
      <p class="text-sm text-ink-muted">{t("devices.deviceClassHint")}</p>
      <SelectField
        label={t("devices.deviceClass")}
        value={choice()}
        options={DEVICE_CLASSES.map((token) => ({ value: token, label: deviceName(token) }))}
        onChange={setChoice}
        placeholder={t("devices.deviceClassScreen")}
      />
    </FormPanel>
  );
  return { column, action, Panel };
}
