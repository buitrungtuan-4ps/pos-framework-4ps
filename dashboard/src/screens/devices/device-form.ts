// One form over one of the store's devices: opened on its row, saved at the version it was read at
// (ADR-0094), and moved onto the row as it is when somebody else saved first (`lib/edit-form.ts`).
// The Devices screen has six of them: a printer's agent, its drawer and its paper, a till's receipt,
// its float and its class.

import type { DeviceProposalSummary } from "../../api/schemas";
import { toast } from "../../components/Toast";
import { t } from "../../i18n";
import { createEditForm, type FormField } from "../../lib/edit-form";
import { useEntityCrud } from "../../lib/entity-crud";
import { withStaleReload } from "../../lib/errors";
import { tenantId } from "../../state/session";

export type Device = DeviceProposalSummary;

/** The store's devices, as the screen holds them, and how it reads them again. */
export interface DeviceList {
  readonly rows: () => readonly Device[] | null;
  readonly reload: () => Promise<void>;
}

/** A form over a device, whose `write` is handed the tenant and the device as it was last read. */
export function createDeviceForm(list: DeviceList, fields: readonly FormField<Device>[]) {
  const crud = useEntityCrud<Device>();
  const form = createEditForm(crud, fields);
  return {
    crud,
    open: form.open,
    save: async (write: (tenant: string, device: Device) => Promise<unknown>, done: () => string) => {
      const device = crud.subject();
      if (device === null) {
        return;
      }
      const reload = form.reload(list.reload, list.rows, (row) => row.id);
      if (await crud.run(() => withStaleReload(() => write(tenantId(), device), reload, t("devices.stale")))) {
        toast.ok(done());
        await list.reload();
      }
    },
  };
}
