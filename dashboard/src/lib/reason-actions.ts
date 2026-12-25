// The actions a reason code may be cited for (ADR-0115, `pos-proto` `ReasonAction`). On the wire an
// action is an open token (`lib/tokens.ts`): one a newer cloud added reads as a plain string, which a
// screen shows raw and a form keeps.

import { isKnown } from "./tokens";

/**
 * An action this console can label. One per event field in the catalogue that declares a
 * `reason_code_id`, so an operator can author a reason for each act that must cite one.
 */
export type KnownReasonAction =
  | "REASON_ACTION_VOID_LINE"
  | "REASON_ACTION_VOID_BILL"
  | "REASON_ACTION_DISCOUNT"
  | "REASON_ACTION_COMP"
  | "REASON_ACTION_REFUND"
  | "REASON_ACTION_DRAWER_OPEN"
  | "REASON_ACTION_REJECT_ORDER"
  | "REASON_ACTION_CASH_PAID_IN"
  | "REASON_ACTION_CASH_PAID_OUT"
  | "REASON_ACTION_STOCK_ADJUSTMENT"
  | "REASON_ACTION_STOCK_WASTE"
  | "REASON_ACTION_WAIVE_FEE"
  | "REASON_ACTION_CASH_VARIANCE"
  | "REASON_ACTION_CASH_DROPPED"
  | "REASON_ACTION_PRICE_OVERRIDE"
  | "REASON_ACTION_CLOSE_ORDER";

/** Every action a reason can be tagged for, in the order the picker lists them. */
export const REASON_ACTIONS: readonly KnownReasonAction[] = [
  "REASON_ACTION_VOID_LINE",
  "REASON_ACTION_VOID_BILL",
  "REASON_ACTION_DISCOUNT",
  "REASON_ACTION_COMP",
  "REASON_ACTION_REFUND",
  "REASON_ACTION_DRAWER_OPEN",
  "REASON_ACTION_REJECT_ORDER",
  "REASON_ACTION_CASH_PAID_IN",
  "REASON_ACTION_CASH_PAID_OUT",
  "REASON_ACTION_STOCK_ADJUSTMENT",
  "REASON_ACTION_STOCK_WASTE",
  "REASON_ACTION_WAIVE_FEE",
  "REASON_ACTION_CASH_VARIANCE",
  "REASON_ACTION_CASH_DROPPED",
  "REASON_ACTION_PRICE_OVERRIDE",
  "REASON_ACTION_CLOSE_ORDER",
];

/** Whether `action` is one this console knows. */
export const isKnownReasonAction = (action: string): action is KnownReasonAction =>
  isKnown(REASON_ACTIONS, action);
