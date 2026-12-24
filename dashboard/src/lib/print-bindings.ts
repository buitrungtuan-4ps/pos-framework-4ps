// The `receipt.print_bindings` setting as the console edits it (ADR-0297): which committed event
// prints which document, where, and how many copies.
//
// The value reaches the console as plain JSON (`SETTING_KIND_PRINT_BINDINGS`), so its shape and the
// table of pairs are mirrored here from `pos_proto::receipt::bindings`, and the register's own check
// is the authority: what this file refuses, the cloud refuses too. A field this console does not
// edit (the sales channels a binding prints for) is carried through every edit unchanged.

import type { Json } from "../api/types";

export const PRINT_BINDINGS_KIND = "SETTING_KIND_PRINT_BINDINGS";

/** At most this many bindings (`BINDINGS_MAX`) and copies (`COPIES_MAX`). */
export const BINDINGS_MAX = 64;
export const COPIES_MAX = 5;

/** One binding, as `pos_proto::receipt::PrintBinding` holds it. */
export type PrintBinding = {
  readonly binding_id: string;
  readonly when: string;
  readonly document_kind: string;
  readonly target: string;
  readonly copies: number;
  readonly station_id?: string;
  readonly device_id?: string;
  /** A named template of its kind (ADR-0297 decision 2); only a kitchen ticket's takes one. */
  readonly template_id?: string;
  readonly [field: string]: unknown;
};

const GUEST = ["PRINT_TARGET_TILL", "PRINT_TARGET_PRINTER"] as const;

/** The pairs of an event and a document a binding may name, with the targets each may print at. */
export const PAIRS: readonly { when: string; kind: string; targets: readonly string[] }[] = [
  {
    when: "sales.order_line.fired",
    kind: "PRINT_DOCUMENT_KIND_KITCHEN_TICKET",
    targets: ["PRINT_TARGET_LINE_STATION", "PRINT_TARGET_STATION", "PRINT_TARGET_PRINTER"],
  },
  {
    when: "sales.order_line.fired",
    kind: "PRINT_DOCUMENT_KIND_ORDER_CHECK",
    targets: ["PRINT_TARGET_TILL", "PRINT_TARGET_STATION", "PRINT_TARGET_PRINTER"],
  },
  { when: "billing.check.printed", kind: "PRINT_DOCUMENT_KIND_PRE_BILL", targets: GUEST },
  { when: "billing.bill.settled", kind: "PRINT_DOCUMENT_KIND_RECEIPT", targets: GUEST },
  { when: "billing.bill.voided", kind: "PRINT_DOCUMENT_KIND_VOID_SLIP", targets: GUEST },
  { when: "cash.shift.closed", kind: "PRINT_DOCUMENT_KIND_SHIFT_REPORT", targets: GUEST },
  { when: "sales.order.opened", kind: "PRINT_DOCUMENT_KIND_DELIVERY_SLIP", targets: GUEST },
  { when: "sales.order.confirmed_by_staff", kind: "PRINT_DOCUMENT_KIND_DELIVERY_SLIP", targets: GUEST },
];

/** A pair's key in a select: its event and its document. */
export const pairKey = (when: string, kind: string): string => `${when}|${kind}`;

/** The pairs whose print another setting switches off, so a binding may not print none of them. */
const SWITCHED_ELSEWHERE = new Set([
  pairKey("billing.bill.settled", "PRINT_DOCUMENT_KIND_RECEIPT"),
  pairKey("cash.shift.closed", "PRINT_DOCUMENT_KIND_SHIFT_REPORT"),
]);

/** The targets a binding's pair may print at, or none for a pair outside the table. */
export function targetsOf(binding: Pick<PrintBinding, "when" | "document_kind">): readonly string[] {
  return PAIRS.find((pair) => pair.when === binding.when && pair.kind === binding.document_kind)?.targets ?? [];
}

/** The bindings a value holds; anything that is not a list holds none. */
export function readBindings(value: Json | undefined): readonly PrintBinding[] {
  return Array.isArray(value) ? (value as unknown as PrintBinding[]) : [];
}

/** The value a list of bindings is written as. */
export function toValue(bindings: readonly PrintBinding[]): Json {
  return bindings as unknown as Json;
}

/** A new binding: two kitchen tickets per line at each line's station, an id not yet taken. */
export function newBinding(taken: readonly PrintBinding[]): PrintBinding {
  let index = taken.length + 1;
  while (taken.some((binding) => binding.binding_id === `binding_${index}`)) index += 1;
  return {
    binding_id: `binding_${index}`,
    when: "sales.order_line.fired",
    document_kind: "PRINT_DOCUMENT_KIND_KITCHEN_TICKET",
    target: "PRINT_TARGET_LINE_STATION",
    copies: 1,
  };
}

/** `binding` with its pair changed, keeping its target where the new pair takes it, and its
 * template only while the document stays the same. */
export function withPair(binding: PrintBinding, key: string): PrintBinding {
  const [when = "", kind = ""] = key.split("|");
  const { template_id: _template, ...rest } = binding;
  const moved = { ...(kind === binding.document_kind ? binding : rest), when, document_kind: kind };
  return targetsOf(moved).includes(binding.target) ? moved : withTarget(moved, targetsOf(moved)[0] ?? "");
}

/** `binding` with its target changed, dropping a station or printer the target does not take. */
export function withTarget(binding: PrintBinding, target: string): PrintBinding {
  const { station_id: _station, device_id: _device, ...rest } = binding;
  return { ...rest, target };
}

/** What is wrong with a list of bindings, before any write. */
export type BindingFault =
  | { kind: "too_many"; max: number }
  | { kind: "copies"; id: string }
  | { kind: "switched"; id: string }
  | { kind: "needs_place"; id: string };

export function bindingsFault(bindings: readonly PrintBinding[]): BindingFault | null {
  if (bindings.length > BINDINGS_MAX) return { kind: "too_many", max: BINDINGS_MAX };
  for (const binding of bindings) {
    const id = binding.binding_id;
    if (!Number.isInteger(binding.copies) || binding.copies < 0 || binding.copies > COPIES_MAX) {
      return { kind: "copies", id };
    }
    if (binding.copies === 0 && SWITCHED_ELSEWHERE.has(pairKey(binding.when, binding.document_kind))) {
      return { kind: "switched", id };
    }
    const missingStation = binding.target === "PRINT_TARGET_STATION" && !binding.station_id;
    const missingPrinter = binding.target === "PRINT_TARGET_PRINTER" && !binding.device_id;
    if (missingStation || missingPrinter) return { kind: "needs_place", id };
  }
  return null;
}

/** Whether `value` is a list of bindings this console would write. */
export function isBindings(value: Json | undefined): boolean {
  return Array.isArray(value) && bindingsFault(readBindings(value)) === null;
}
