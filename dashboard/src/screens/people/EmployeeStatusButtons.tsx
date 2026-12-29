// What may be done about a person's standing, on their row in the roster: archive somebody who leaves,
// restore somebody archived by mistake, or, for the Data Protection contact, erase one archived person at
// once (ADR-0362 decision 4, on the subject-request route of ADR-0076). Erasing masks the name and the
// staff code for good, so it asks for the code first, and a masked person has no buttons left.

import { createSignal, Show } from "solid-js";

import { api } from "../../api/client";
import type { Employee } from "../../api/schemas";
import { ConfirmDialog } from "../../components/kit";
import { toast } from "../../components/Toast";
import { Button } from "../../components/ui";
import { t } from "../../i18n";
import { apiMessage } from "../../lib/errors";

export function EmployeeStatusButtons(props: {
  readonly tenant: string;
  readonly employee: Employee;
  readonly busy: boolean;
  /** Whether the reader holds console.subjects.manage: an owner. The server checks again. */
  readonly canErase: boolean;
  readonly setStatus: (employee: Employee, status: "active" | "archived", done: string) => Promise<void>;
  /** Called once the person is erased. */
  readonly erased: () => void;
}) {
  const [asking, setAsking] = createSignal<"archive" | "erase" | null>(null);
  const [erasing, setErasing] = createSignal(false);
  const [refusal, setRefusal] = createSignal("");
  const busy = () => props.busy || erasing();
  const ask = (what: "archive" | "erase") => {
    setRefusal("");
    setAsking(what);
  };
  const erase = async () => {
    setErasing(true);
    try {
      await api.eraseSubject(props.tenant, props.employee.employee_id);
      setAsking(null);
      toast.ok(t("people.erased"));
      props.erased();
    } catch (caught) {
      setRefusal(apiMessage(caught));
    } finally {
      setErasing(false);
    }
  };
  return (
    <>
      <Show when={props.employee.status !== "archived"}>
        <Button variant="danger-ghost" disabled={busy()} onClick={() => ask("archive")}>
          {t("people.archive")}
        </Button>
      </Show>
      <Show when={props.employee.status === "archived" && !props.employee.masked}>
        <Button variant="secondary" disabled={busy()} onClick={() => void props.setStatus(props.employee, "active", t("people.restored"))}>
          {t("people.restore")}
        </Button>
        <Show when={props.canErase}>
          <Button variant="danger-ghost" disabled={busy()} onClick={() => ask("erase")}>
            {t("people.erase")}
          </Button>
        </Show>
      </Show>
      <ConfirmDialog
        open={asking() === "archive"}
        title={t("people.archiveTitle")}
        message={t("people.archiveMessage")}
        confirmLabel={t("people.archive")}
        cancelLabel={t("action.cancel")}
        closeLabel={t("action.close")}
        danger
        busy={busy()}
        onConfirm={() => void props.setStatus(props.employee, "archived", t("people.archived")).then(() => setAsking(null))}
        onCancel={() => setAsking(null)}
      />
      <ConfirmDialog
        open={asking() === "erase"}
        title={t("people.eraseTitle")}
        message={t("people.eraseMessage")}
        confirmLabel={t("people.erase")}
        cancelLabel={t("action.cancel")}
        closeLabel={t("action.close")}
        danger
        busy={busy()}
        error={refusal()}
        typeToConfirm={props.employee.code}
        typePrompt={t("people.eraseConfirmPrompt")}
        onConfirm={() => void erase()}
        onCancel={() => setAsking(null)}
      />
    </>
  );
}
