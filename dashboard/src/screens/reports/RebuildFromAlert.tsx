// The one press that builds a store's reports again, on the alert that says they are not equal to the log
// (ADR-0385 decision 8). The route is the one the Reconciliation screen uses, with its permission and its
// refusal for a store with an archived month.

import { createSignal } from "solid-js";

import { api } from "../../api/client";
import type { Alert } from "../../api/schemas";
import { ConfirmDialog } from "../../components/kit";
import { Button } from "../../components/ui";
import { t } from "../../i18n";
import { apiMessage } from "../../lib/errors";
import { toast } from "../../components/Toast";

export function RebuildFromAlert(props: { alert: Alert; storeName: string; onDone: () => void }) {
  const [asking, setAsking] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const rebuild = async () => {
    setBusy(true);
    try {
      await api.resetRollups(props.alert.tenant_id ?? "", props.alert.dedup_key);
      toast.ok(t("reconcile.rebuilt"));
      props.onDone();
    } catch (caught) {
      toast.error(apiMessage(caught));
    } finally {
      setBusy(false);
      setAsking(false);
    }
  };
  return (
    <>
      <Button variant="danger-ghost" disabled={busy()} onClick={() => setAsking(true)}>
        {t("reconcile.rebuildAction")}
      </Button>
      <ConfirmDialog
        open={asking()}
        danger
        title={t("reconcile.confirmRebuild")}
        message={t("reconcile.rebuildHint", { store: props.storeName })}
        confirmLabel={t("reconcile.rebuildAction")}
        cancelLabel={t("action.cancel")}
        closeLabel={t("action.close")}
        busy={busy()}
        onConfirm={() => void rebuild()}
        onCancel={() => setAsking(false)}
      />
    </>
  );
}
