// Asks that a store's closed days be worked out again from its events now (ADR-0385 decision 9): the check
// that runs by itself after each day, for whoever does not want to wait for it.

import { checkReports } from "../../api/report-check";
import { Button } from "../../components/ui";
import { t } from "../../i18n";
import { apiMessage } from "../../lib/errors";
import { storeId, tenantId } from "../../state/session";
import { toast } from "../../components/Toast";

export function CheckFigures(props: { storeName: string }) {
  const check = async () => {
    try {
      const { days } = await checkReports(tenantId(), storeId());
      toast.ok(t("reconcile.checkAsked", { count: days }));
    } catch (caught) {
      toast.error(apiMessage(caught));
    }
  };
  return (
    <>
      <p class="text-sm text-ink-muted">{t("reconcile.checkHint", { store: props.storeName })}</p>
      <div>
        <Button variant="secondary" onClick={() => void check()}>
          {t("reconcile.checkAction")}
        </Button>
      </div>
    </>
  );
}
