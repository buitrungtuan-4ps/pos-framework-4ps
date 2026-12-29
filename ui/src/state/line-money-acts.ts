// Giving a line away and changing a line's price as money acts (ADR-0219, ADR-0196, ADR-0204): a comp
// of a whole line on an open bill, and a new price on a line before its bill opens. Each needs a
// reason the store publishes for it and, where the person may not act alone, an approver. Each is
// refused at once where the till can tell, pending until the edge answers, and, with no answer,
// checked by reading again: a comp by whether the bill's comp grew, a price by the line's total.

import type { Accessor } from "solid-js";

import { api } from "../api/client";
import type { ApproverRequest, CheckResponse, RepriceResponse } from "../api/schemas";
import { t } from "../i18n";
import { reasonMessage } from "../lib/errors";
import type { Money } from "../lib/money";
import { PRECHECKED, WRITES_PENDING } from "../package/prechecks";
import { writesPending } from "./edge-write";
import { type MoneyAct, type Recheck, useMoneyAct } from "./money-act";
import type { Before } from "./reduction-acts";
import { applyRepriced, state } from "./store";

/** The first refusal the till can decide, from `checks` that `act` declares it checks, or null. */
function refusalOf(act: "billing.line.comp" | "sales.line.reprice", checks: readonly (readonly [string, boolean])[]) {
  const checked = PRECHECKED[act] ?? [];
  const found = checks.find(([token, refused]) => refused && checked.includes(token));
  if (found === undefined) {
    return null;
  }
  return found[0] === WRITES_PENDING ? t("pay.wait_for_writes") : reasonMessage(found[0]);
}

/** What the till can tell about a comp before sending it. */
export function compRefusal(asks: boolean, approval: ApproverRequest | undefined): string | null {
  return refusalOf("billing.line.comp", [
    [WRITES_PENDING, writesPending()],
    ["APPROVAL_REQUIRED", asks && approval === undefined],
  ]);
}

/** What the till can tell about a new price before sending it. */
export function repriceRefusal(asks: boolean, approval: ApproverRequest | undefined, billOpen: boolean): string | null {
  return refusalOf("sales.line.reprice", [
    [WRITES_PENDING, writesPending()],
    ["APPROVAL_REQUIRED", asks && approval === undefined],
    ["BILL_ALREADY_OPEN", billOpen],
  ]);
}

/** What a comp was sent with: the line, and the bill's comp just before. */
interface SentComp extends Before {
  readonly orderLineId: string;
}

export interface CompAct extends MoneyAct<CheckResponse, SentComp> {
  readonly send: (billId: string, orderLineId: string, reasonCodeId: string, approval: ApproverRequest | undefined, asks: boolean) => void;
}

/**
 * A screen's comp as a money act; `onComped` takes the bill as the edge now has it, and the line.
 * `resumed` is told when one left on the bill on screen is picked up.
 */
export function useCompAct(options: {
  readonly on: Accessor<string | null>;
  readonly resumed: () => void;
  readonly onComped: (totals: CheckResponse, orderLineId: string) => void;
}): CompAct {
  const recheck = async (billId: string, { before }: SentComp): Promise<Recheck<CheckResponse>> => {
    const bill = await api.billCheck(billId);
    if (bill.state !== "BILL_STATE_OPEN") {
      return { refused: t("pay.ended_unconfirmed") };
    }
    return before !== null && bill.comp_total.amount_minor > before ? { committed: bill } : { refused: t("pay.comp_not_made") };
  };
  const act = useMoneyAct<CheckResponse, SentComp>({
    act: "comp",
    recheck,
    committed: (totals, sent) => options.onComped(totals, sent.orderLineId),
    ...options,
  });
  const send: CompAct["send"] = (billId, orderLineId, reasonCodeId, approval, asks) => {
    const sent: SentComp = { before: null, orderLineId };
    void act.run(
      billId,
      () => compRefusal(asks, approval),
      async (keyed) => {
        sent.before ??= (await api.billCheck(billId)).comp_total.amount_minor;
        return keyed(() => api.compLine(billId, { order_line_id: orderLineId, reason_code_id: reasonCodeId, ...approval }));
      },
      sent,
    );
  };
  return { ...act, send };
}

/** One new price, as the reprice panel sends it. */
export interface Reprice {
  readonly orderId: string;
  readonly orderLineId: string;
  readonly unitPrice: Money;
  readonly reasonCodeId: string;
  readonly approval: ApproverRequest | undefined;
  readonly asks: boolean;
  readonly billOpen: boolean;
}

/** What a new price was sent with: the price, and the line's total then, where one that changed since is the price taken. */
interface SentReprice {
  readonly reprice: Reprice;
  readonly before: number | null;
}

export interface RepriceAct extends MoneyAct<RepriceResponse, SentReprice> {
  readonly send: (reprice: Reprice) => void;
}

/**
 * A line's price override as a money act; `onRepriced` runs once the line has its new figures. `resumed`
 * is told when one left on the line is picked up.
 */
export function useRepriceAct(options: {
  readonly on: Accessor<string>;
  readonly resumed: () => void;
  readonly onRepriced: () => void;
}): RepriceAct {
  const recheck = async (orderLineId: string, { reprice, before }: SentReprice): Promise<Recheck<RepriceResponse>> => {
    const order = (await api.liveOrders()).find((live) => live.order_id === reprice.orderId);
    const line = order?.lines.find((entry) => entry.order_line_id === orderLineId);
    if (line === undefined || line.line_total.amount_minor === before) {
      return { refused: t("order.reprice_not_made") };
    }
    const unit = reprice.unitPrice;
    return {
      committed: {
        order_id: reprice.orderId,
        order_line_id: orderLineId,
        unit_price: unit,
        previous_unit_price: unit,
        line_total: line.line_total,
      },
    };
  };
  const act = useMoneyAct<RepriceResponse, SentReprice>({
    act: "reprice",
    on: options.on,
    resumed: options.resumed,
    recheck,
    committed: (answer) => {
      applyRepriced(answer.order_line_id, answer.line_total);
      options.onRepriced();
    },
  });
  const send = (reprice: Reprice) => {
    const before = state.lines[reprice.orderLineId]?.lineTotal.amount_minor ?? null;
    void act.run(
      reprice.orderLineId,
      () => repriceRefusal(reprice.asks, reprice.approval, reprice.billOpen),
      () =>
        api.repriceLine(reprice.orderLineId, {
          unit_price: reprice.unitPrice,
          reason_code_id: reprice.reasonCodeId,
          ...reprice.approval,
        }),
      { reprice, before },
    );
  };
  return { ...act, send };
}
