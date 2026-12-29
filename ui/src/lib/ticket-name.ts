// What a kitchen board, the pass and the strip of bumped tickets call an order: its table, or the
// guest's queue number for a counter order, or that order's last four characters until the counter
// list has numbered it.

import { t } from "../i18n";
import { queueNumberFor } from "../state/queue-numbers";

export function ticketName(orderId: string, tableLabel: string): string {
  if (tableLabel !== "") {
    return t("common.table", { label: tableLabel });
  }
  const number = queueNumberFor(orderId);
  return number === undefined
    ? t("kds.counter_order", { ref: orderId.slice(-4) })
    : t("counter.queue_number", { number });
}
