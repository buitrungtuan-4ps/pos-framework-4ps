// What a screen tells the operator when the edge refuses or fails a command (ADR-0137).
//
// Every screen used to show the edge's own sentence — `caught.message` — which is English written
// for a log: a Vietnamese cashier read "the store is unavailable" or "the command was refused:
// capability disabled: seats_enabled" with no idea what to do next. The edge now names each refusal
// with a stable token (`pos-error-reason`), and this is the one place the till turns a token into a
// sentence in the operator's language, with a next step where there is one.
//
// A token with no entry here, or an edge too old to send one, falls back to the edge's sentence:
// English is better than nothing, and the entry can be added without a change on the edge.

import { ApiError } from "../api/client";
import type { ShiftResponse } from "../api/schemas";
import { type MessageKey, t } from "../i18n";
import { stepInWords } from "../state/flows";

// Token → catalogue key. Several tokens share a sentence where the operator's next step is the same.
const REASONS: Readonly<Record<string, MessageKey>> = {
  STORE_UNAVAILABLE: "error.store_unavailable",
  INTERNAL: "error.internal",
  INVALID_ARGUMENT: "error.invalid_argument",
  STORE_BUSY: "error.store_busy",
  REQUEST_IN_PROGRESS: "error.request_in_progress",
  REQUEST_DONE_ANSWER_NOT_KEPT: "error.request_done_answer_not_kept",
  IDEMPOTENCY_KEY_REUSED: "error.idempotency_key_reused",
  IDEMPOTENCY_KEY_REQUIRED: "error.idempotency_key_required",
  SHIFT_ALREADY_OPEN: "error.shift_already_open",
  OPEN_SHIFT_REQUIRED: "error.open_shift_required",
  UNKNOWN_SHIFT: "error.unknown_shift",
  NO_OPEN_ORDER: "error.no_open_order",
  UNKNOWN_LINE: "error.unknown_record",
  UNKNOWN_ORDER: "error.unknown_record",
  UNKNOWN_BILL: "error.unknown_record",
  BILL_ALREADY_OPEN: "error.bill_already_open",
  ORDER_NOT_EMPTY: "error.order_not_empty",
  NOTHING_TO_BILL: "error.nothing_to_bill",
  CHECK_REQUIRED: "error.check_required",
  NOT_SETTLED: "error.not_settled",
  RECEIPT_FROM_ANOTHER_DAY: "error.receipt_from_another_day",
  NOTHING_TO_PRINT: "error.nothing_to_print",
  BILLS_ON_DIFFERENT_TABLES: "error.bills_on_different_tables",
  // The till merges only to undo a split, so it never asks for this; a direct caller can.
  BILLS_ON_DIFFERENT_ORDERS: "error.bills_on_different_orders",
  BILL_TERMS_DIFFER: "error.bill_terms_differ",
  BILL_RATES_CHANGED: "error.bill_rates_changed",
  UNROUTABLE_LINE: "error.unroutable_line",
  AWAITING_STAFF_CONFIRMATION: "error.awaiting_staff_confirmation",
  NOT_AWAITING_STAFF_CONFIRMATION: "error.not_awaiting_staff_confirmation",
  ORDER_REJECTED: "error.order_rejected",
  ALREADY_FIRED: "error.already_fired",
  REASON_CODE_NOT_VALID: "error.reason_not_valid",
  VOID_REASON_NOT_VALID: "error.reason_not_valid",
  CASH_REASON_NOT_VALID: "error.reason_not_valid",
  GUEST_LABEL_OFF: "error.guest_label_off",
  CLOSE_REASON_NOT_VALID: "error.reason_not_valid",
  SHIFT_NOT_OPEN: "error.shift_not_open",
  // Cash into a drawer already counted for its close (ADR-0186 decision 4); card still settles.
  DRAWER_COUNTED: "error.drawer_counted",
  // A close over or short by more than the store allows, without a reason (ADR-0167 decision 12).
  // The Shift screen asks the reason instead; this is the sentence anywhere else.
  VARIANCE_REASON_REQUIRED: "error.variance_reason_required",
  // A drawer still open past its business day, at a store that requires it closed (ADR-0167).
  DRAWER_DAY_ENDED: "error.drawer_day_ended",
  // Cash, or a drawer of its own, at a device that is none of the store's tills, where the store
  // keeps a drawer per till (ADR-0167 decision 6).
  NOT_A_TILL: "error.not_a_till",
  // A drawer that is one person's for its session, and an act on it by somebody else with no
  // approver; another till's drawer started for nobody on the roster (ADR-0167 decision 9).
  DRAWER_ASSIGNED_TO_ANOTHER: "error.drawer_assigned_to_another",
  ASSIGNEE_REQUIRED: "error.assignee_required",
  // A float or a count typed note by note whose rows do not come to its amount (ADR-0186).
  COUNT_DOES_NOT_ADD_UP: "error.count_does_not_add_up",
  // A handover naming a shift other than the one just closed on this drawer (ADR-0187).
  NOT_THE_SHIFT_HANDED_OVER: "error.not_the_shift_handed_over",
  MODIFIER_SELECTION_INVALID: "error.modifier_selection_invalid",
  // One dish of a combo voided where the rule is to void the whole combo (ADR-0295 decision 9).
  COMBO_COMPONENT_VOID_REFUSED: "error.combo_component_void_refused",
  CHANNEL_NOT_ACCEPTED: "error.channel_not_accepted",
  // A type or source the store has since retired (ADR-0260).
  ORDER_TYPE_NOT_OFFERED: "error.order_type_not_offered",
  SALE_SOURCE_NOT_OFFERED: "error.sale_source_not_offered",
  ITEM_NOT_SELLABLE: "error.item_not_sellable",
  UNKNOWN_CODE: "error.unknown_code",
  PRICE_LABEL_NOT_OPEN_PRICE: "error.price_label_not_open_price",
  WEIGHT_LABEL_NOT_SOLD: "error.weight_label_not_sold",
  // A weighed item without its weight, a weight on a piece item, or one out of bounds (ADR-0223).
  WEIGHT_REQUIRED: "error.weight_required",
  NOT_SOLD_BY_WEIGHT: "error.not_sold_by_weight",
  WEIGHT_BELOW_MINIMUM: "error.weight_below_minimum",
  WEIGHT_ABOVE_MAXIMUM: "error.weight_above_maximum",
  MANUAL_WEIGHT_NOT_ALLOWED: "error.manual_weight_not_allowed",
  SCALE_NOT_SETTLED: "error.scale_not_settled",
  SCALE_ABSENT: "error.scale_absent",
  CARD_TERMINAL_UNAVAILABLE: "error.card_terminal_unavailable",
  CARD_RESULT_UNKNOWN: "error.card_result_unknown",
  CARD_IN_PROGRESS: "error.card_in_progress",
  CARD_BY_HAND_REFUSED: "error.card_by_hand_refused",
  CARD_NOT_PARKED: "error.card_not_parked",
  CARD_ALREADY_CAPTURED: "error.card_already_captured",
  APPROVAL_REQUIRED: "error.approval_required",
  APPROVAL_REFUSED: "error.approval_refused",
  APPROVER_LOCKED_OUT: "error.approver_locked_out",
  SUPERSEDED: "error.superseded",
  PERMISSION_DENIED: "error.permission_denied",
  // Refusals the edge sends that used to reach the screen as its English sentence (Phase 11
  // no-hard-coding pass): the catch-all for a rule with no token yet, a kiosk acting beyond its own
  // orders, an amount the money type refuses, a recipient on a store that keeps none, and a record,
  // object or person this store does not hold.
  COMMAND_REFUSED: "error.command_refused",
  KIOSK_NOT_ALLOWED: "error.kiosk_not_allowed",
  MONEY_INVALID: "error.money_invalid",
  RECIPIENT_OFF: "error.recipient_off",
  UNKNOWN_CUSTOM_RECORD: "error.unknown_custom_record",
  UNKNOWN_OBJECT: "error.unknown_object",
  UNKNOWN_SUBJECT: "error.unknown_subject",
  CAPABILITY_DISABLED: "error.capability_disabled",
  PAYMENTS_DO_NOT_SUM_TO_TOTAL: "error.payments_do_not_sum_to_total",
  NEGATIVE_CHANGE: "error.negative_change",
  REDUCTION_EXCEEDS_BILL: "error.reduction_exceeds_bill",
  // A discount entered in a form the store does not take, or a percentage that comes to nothing on
  // this bill (ADR-0314).
  DISCOUNT_ENTRY_OFF: "error.discount_entry_off",
  DISCOUNT_ROUNDS_TO_NOTHING: "error.discount_rounds_to_nothing",
  DISCOUNT_RATE_OUT_OF_RANGE: "error.discount_rate_out_of_range",
  SPLIT_NOT_A_PARTITION: "error.split_not_a_partition",
  TAX_RATE_NOT_CONFIGURED: "error.tax_rate_not_configured",
  // A bill whose lines do not come to its class bases: the edge's own fault, not the cashier's.
  LINES_DO_NOT_MATCH_BASES: "error.internal",
  // A waive the bill cannot take (ADR-0159 decision 5): a fee its rule keeps on every bill, or
  // one no longer on this one, waived already on another till.
  FEE_NOT_WAIVABLE: "error.fee_not_waivable",
  FEE_NOT_ON_BILL: "error.fee_not_on_bill",
  // A bill taken one payment at a time (ADR-0220): more than it owes, a part at a store that takes
  // a bill in one, or an act a part-paid bill cannot take.
  PAYMENT_EXCEEDS_REMAINING: "error.payment_exceeds_remaining",
  PART_PAYMENTS_OFF: "error.part_payments_off",
  BILL_PART_PAID: "error.bill_part_paid",
  // A comp of a line already given away (ADR-0219): a line is comped at most once.
  ALREADY_COMPED: "error.already_comped",
  RECALL_TOO_LATE: "error.recall_too_late",
  // A price override outside its bounds (ADR-0219): above zero, at most the store's multiple.
  PRICE_OUT_OF_RANGE: "error.price_out_of_range",
  // A paid bill the till may not void (ADR-0184 decisions 7 and 8): past the store's window, or
  // invoiced. Neither changes on a second try, so each says where the correction is made.
  SETTLED_VOID_WINDOW_CLOSED: "error.settled_void_window_closed",
  E_INVOICE_ISSUED: "error.e_invoice_issued",
  // A correction request for a bill that needs none (ADR-0250): no invoice, already approved, or one
  // the till may void itself.
  CORRECTION_NOT_NEEDED: "error.correction_not_needed",
  COUNTRY_NOT_PUBLISHED: "country.none_detail",
  E_INVOICE_SYMBOL_MISSING: "error.e_invoice_symbol_missing",
  TRANSITION_REFUSED: "error.transition_refused",
  EMPTY: "error.empty",
  // `/setup`: the first screen a technician meets, and the one a store with no internet fails on.
  ACTIVATION_REFUSED: "error.activation_refused",
  ACTIVATION_CODE_MALFORMED: "error.activation_code_malformed",
  ALREADY_ACTIVATED: "error.already_activated",
  ACTIVATION_WRONG_STATE: "error.activation_wrong_state",
  ACTIVATION_UNAVAILABLE: "error.activation_unavailable",
  ACTIVATION_CLOUD_UNTRUSTED: "error.activation_cloud_untrusted",
  ACTIVATION_CLOUD_UNREACHABLE: "error.activation_cloud_unreachable",
  // A lookup through the cloud gateway (ADR-0214 decision 3).
  GATEWAY_OFFLINE: "error.gateway_offline",
  GATEWAY_TIMEOUT: "error.gateway_timeout",
  GATEWAY_REFUSED: "error.gateway_refused",
  GATEWAY_BUSY: "error.gateway_busy",
  UNKNOWN_GATEWAY_ENDPOINT: "error.unknown_gateway_endpoint",
};

// The sentence for anything a command threw: a translated refusal, the edge's own words for a
// refusal the till has no sentence for, or "the store did not respond" when there was no answer.
//
// `own` words a token for the screen asking, where the till's one sentence for it would name the
// wrong thing: a drawer that changed on another device is not a table or a bill.
/** The sentence for a refusal token, as the edge's refusal would read, for one the till predicts. */
export function reasonMessage(reason: string): string {
  const key = REASONS[reason];
  return key === undefined ? t("common.store_error") : t(key);
}

/**
 * An act the edge did not answer, whose outcome the till cannot read back, already in the operator's
 * words (ADR-0204 decision 5). `errorMessage` shows its sentence as it is.
 */
export class Unconfirmed extends Error {}

export function errorMessage(
  caught: unknown,
  own: Readonly<Record<string, MessageKey>> = {},
): string {
  if (caught instanceof Unconfirmed) {
    return caught.message;
  }
  // The edge's own request limit (`408`) is no answer either, and carries no sentence.
  if (!(caught instanceof ApiError) || caught.status === 408) {
    return t("common.store_error");
  }
  // Turned away before the act began. The till asks for the PIN, or to pair, by itself (`state/turned-away.ts`);
  // this is what the screen then says of the act.
  if (caught.needsSignIn) {
    return t("error.sign_in_ended");
  }
  if (caught.isUnauthorized && caught.reason === null) {
    return t("error.device_not_paired");
  }
  // A step of the store's flow comes first (ADR-0192): named, so the operator can do it and a
  // manager can fix the guard. The edge's sentence carries the step's id.
  if (caught.reason === "FLOW_PREREQUISITE_UNMET") {
    const step = /step (\S+) of flow/.exec(caught.message)?.[1] ?? "";
    return t("error.flow_prerequisite_unmet", { step: stepInWords(step) });
  }
  // The store server failed and named no reason: its sentence, if any, is for a log.
  if (caught.reason === null && caught.status >= 500) {
    return t("error.internal");
  }
  const key = caught.reason === null ? undefined : (own[caught.reason] ?? REASONS[caught.reason]);
  return key === undefined ? caught.message : t(key);
}

// The drawers a close was refused for until each has a reason for its over or short, with the
// figures their counts fixed, as the refusal lists them (ADR-0167 decision 12); `null` for anything
// else a close threw.
export function owedVariances(caught: unknown): ShiftResponse[] | null {
  if (!(caught instanceof ApiError) || caught.reason !== "VARIANCE_REASON_REQUIRED") {
    return null;
  }
  const shifts = (caught.details as { shifts?: unknown } | undefined)?.shifts;
  return Array.isArray(shifts) ? (shifts as ShiftResponse[]) : null;
}
