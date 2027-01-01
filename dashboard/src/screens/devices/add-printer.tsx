// Adding a printer to the store in context, by the address its self-test page prints. Kept out of
// `../Devices.tsx`, which is at its size baseline; the queue card mounts the button and the form.
//
// The store server does not look for printers, so somebody types this one's address. What it cannot
// say here, how it is attached and which kitchen it serves, is asked by the approval that opens next.

import { createSignal, type JSX } from "solid-js";

import { addPrinter } from "../../api/printers";
import { FormPanel } from "../../components/kit";
import { toast } from "../../components/Toast";
import { Button, TextField } from "../../components/ui";
import { t } from "../../i18n";
import { useEntityCrud } from "../../lib/entity-crud";
import { storeId, tenantId } from "../../state/session";

/** The button and the form; `onAdded` hears the new printer's id. */
export function createAddPrinter(onAdded: (id: string) => Promise<void>) {
  const crud = useEntityCrud<never>();
  const [name, setName] = createSignal("");
  const [address, setAddress] = createSignal("");
  const open = () => {
    setName("");
    setAddress("");
    crud.create();
  };
  const save = () => {
    if (name().trim() === "" || address().trim() === "") {
      crud.refuse(t("devices.printerRequired"));
      return;
    }
    let id = "";
    void crud
      .run(async () => {
        ({ id } = await addPrinter(tenantId(), storeId(), name().trim(), address().trim()));
      })
      .then((created) => {
        if (created) {
          toast.ok(t("devices.printerAdded"));
          void onAdded(id);
        }
      });
  };
  const Action = (): JSX.Element => (
    <Button disabled={!storeId()} onClick={open} data-step="addPrinter">
      {t("devices.addPrinter")}
    </Button>
  );
  const Panel = (): JSX.Element => (
    <FormPanel
      crud={crud}
      createTitle={t("devices.addPrinter")}
      editTitle={t("devices.addPrinter")}
      submitLabel={t("action.create")}
      onSubmit={save}
      as="modal"
    >
      <TextField label={t("devices.terminalNameLabel")} value={name()} onInput={setName} placeholder={t("devices.printerNamePlaceholder")} />
      <TextField label={t("devices.address")} value={address()} onInput={setAddress} placeholder="192.168.1.50:9100" />
      <p class="text-sm text-ink-muted">{t("devices.printerAddressHint")}</p>
    </FormPanel>
  );
  return { Action, Panel };
}
