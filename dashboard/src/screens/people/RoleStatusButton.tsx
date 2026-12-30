// A role's Archive or Restore, with the question Archive asks. The cloud publishes an archived role at
// once to every store where someone holds it (ADR-0158 decision 7), and restoring it publishes nothing,
// so archiving asks first and says both; restoring acts on the press.

import { createSignal } from "solid-js";

import type { RoleTemplate } from "../../api/schemas";
import { ConfirmDialog } from "../../components/kit";
import { Button } from "../../components/ui";
import { t } from "../../i18n";

export function RoleStatusButton(props: {
  readonly role: RoleTemplate;
  readonly busy: boolean;
  /** Archives an active role, restores an archived one. */
  readonly change: (role: RoleTemplate) => Promise<void>;
}) {
  const [asking, setAsking] = createSignal(false);
  const archived = () => props.role.status === "archived";
  const askArchive = () => setAsking(true);
  const archiveRole = () => props.change(props.role).then(() => setAsking(false));
  return (
    <>
      <Button data-step="askArchive" variant="secondary" disabled={props.busy} onClick={() => (archived() ? void props.change(props.role) : askArchive())}>
        {t(archived() ? "people.restore" : "people.archive")}
      </Button>
      <ConfirmDialog
        open={asking()}
        title={t("people.archiveRoleTitle", { name: props.role.name })}
        message={t("people.archiveRoleMessage")}
        confirmLabel={t("people.archive")}
        cancelLabel={t("action.cancel")}
        closeLabel={t("action.close")}
        danger
        busy={props.busy}
        data-step="archiveRole"
        onConfirm={() => void archiveRole()}
        onCancel={() => setAsking(false)}
      />
    </>
  );
}
