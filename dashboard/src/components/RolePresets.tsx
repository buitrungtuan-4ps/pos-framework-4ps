// "Thêm vai trò mẫu": the six role presets a tenant lacks, added as ordinary roles HQ then edits
// (ADR-0266 decision 3). The cloud decides what each grants, from the permission catalogue; the
// console only names them before asking, and reports what was added, kept and skipped.

import { createSignal } from "solid-js";

import { addRolePresets } from "../api/role-presets";
import { locale, t, type MessageKey } from "../i18n";
import { apiMessage } from "../lib/errors";
import { ConfirmDialog } from "./kit";
import { toast } from "./Toast";
import { Button } from "./ui";

/** The presets in the order the cloud writes them, one per built-in role. */
const PRESET_NAMES: readonly MessageKey[] = [
  "people.startingRole.owner",
  "people.startingRole.manager",
  "people.startingRole.supervisor",
  "people.startingRole.cashier",
  "people.startingRole.server",
  "people.startingRole.cook",
];

/** The button and its confirmation. `onAdded` reloads the roles once something was written. */
export function RolePresetsButton(props: {
  tenantId: string;
  disabled?: boolean;
  onAdded: () => void;
  onError: (message: string) => void;
}) {
  const [open, setOpen] = createSignal(false);
  const [busy, setBusy] = createSignal(false);

  const add = async () => {
    setBusy(true);
    try {
      const added = await addRolePresets(props.tenantId, locale());
      setOpen(false);
      toast.ok(
        added.skipped.length > 0
          ? t("people.presetsAddedSkipped", {
              count: added.created.length,
              names: added.skipped.join(", "),
            })
          : t("people.presetsAdded", { count: added.created.length }),
      );
      if (added.created.length > 0) {
        props.onAdded();
      }
    } catch (caught) {
      setOpen(false);
      props.onError(apiMessage(caught));
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <Button
        variant="secondary"
        disabled={props.disabled || busy()}
        onClick={() => setOpen(true)}
        data-testid="role-presets"
      >
        {t("people.addPresets")}
      </Button>
      <ConfirmDialog
        open={open()}
        title={t("people.addPresetsTitle")}
        message={t("people.addPresetsMessage", {
          names: PRESET_NAMES.map((key) => t(key)).join(", "),
        })}
        confirmLabel={t("people.addPresets")}
        cancelLabel={t("action.cancel")}
        closeLabel={t("action.close")}
        busy={busy()}
        onConfirm={() => void add()}
        onCancel={() => setOpen(false)}
      />
    </>
  );
}
