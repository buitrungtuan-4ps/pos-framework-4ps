// The cash shift and, where the store keeps one per till, every drawer (ADR-0167): reads, the
// operator's own acts, and what the fan-out says another device did.

import { reconcile } from "solid-js/store";
import { api } from "../../api/client";
import { load } from "../engine";
import { ownOverride } from "../drawer-access";
import { keptShift, shiftInfo } from "../shift-info";
import type { ApproverRequest, DrawerOutcome, DrawersResponse, ShiftResponse } from "../../api/schemas";
import type { Money } from "../../lib/money";
import type { CountBreakdown } from "../../api/schemas";
import { setState, type ShiftInfo, state } from "./core";
import { storeCurrency } from "./config";

// The shift open on this store right now (F4).
//
// A shift used to live only in the browser that opened it: a reload, a second till or a tablet that
// restarted mid-shift drew "No shift open" and offered to open one, the edge refused because one was
// open, and nothing on screen could count or close it. Read through the engine: an edge that
// predates the route, or a blip, leaves whatever is held.
export function loadShift(): Promise<void> {
  return load("shift");
}

// Applies the shift the edge answered, or none. The expectation only where the store's count is
// not blind (ADR-0160): a blind store is sent none.
//
// A closed shift stays as its close left it. A read sent before the close, by the drop or paid out
// just before it, can answer after it: with no shift open, or with this one still open. Either took
// the closed shift's figures off the screen, and what was dropped to the safe with them.
export function applyShift(response: ShiftResponse | null): void {
  const held = state.shift;
  const late = response === null || (response.shift_id === held?.shiftId && response.state !== held.state);
  if (held?.state === "SHIFT_STATE_CLOSED" && late) {
    return;
  }
  replaceShift(response === null ? null : shiftInfo(response));
}

// Applies a shift event about this device's drawer. The shift already held keeps every figure the
// edge answered (the expectation, what was paid in and out) and takes the event's state, and its
// count where the event carries one; any other shift replaces it, and is read back for its figures.
export function heardShift(shiftId: string, shiftState: string, counted?: Money): void {
  const kept = keptShift(state.shift, shiftId, shiftState, counted);
  replaceShift(kept ?? { shiftId, state: shiftState, counted });
  if (kept === null) void loadShift();
}

// This device's shift closed, as its live link heard it. The shift already held keeps the figures the
// close's answer gave it (paid in and out, dropped, voided, the report), which the event does not
// carry: it can reach the link after that answer, and replacing the shift with its four figures lost
// them.
export function heardClosed(shiftId: string, expected: Money | null, counted: Money | null, variance: Money | null): void {
  const held = state.shift?.shiftId === shiftId ? state.shift : null;
  const figures = { expected: expected ?? held?.expected, counted: counted ?? held?.counted, variance: variance ?? held?.variance };
  replaceShift({ ...held, ...figures, shiftId, state: "SHIFT_STATE_CLOSED" });
}

// Sets the shift outright. A store *merges* an object set at a path, so setting an open shift over a
// closed one would keep the closed one's variance on screen; naming every field is what replaces it.
function replaceShift(info: ShiftInfo | null): void {
  setState(
    "shift",
    info === null
      ? null
      : {
          shiftId: info.shiftId,
          state: info.state,
          expected: info.expected,
          counted: info.counted,
          variance: info.variance,
          reportPrint: info.reportPrint,
          paidIn: info.paidIn,
          paidOut: info.paidOut,
          dropped: info.dropped,
          dayEnded: info.dayEnded,
          voided: info.voided,
          assignee: info.assignee,
          counting: info.counting,
        },
  );
}

// Every drawer the store keeps (ADR-0167). Read through the engine: an edge that predates the
// read, or a blip, leaves whatever is held, and a till that never read one shows one drawer.
//
// `fresh` for a read a live-link event sets off: a read already out may have been answered before
// the event's change, so the event's read follows it instead of joining it (`load`).
export function loadDrawers(fresh = false): Promise<void> {
  return load("drawers", fresh);
}

export function applyDrawers(response: DrawersResponse): void {
  setState("drawers", reconcile(response));
}

// Whether the store keeps a drawer per till, as the store server last said (ADR-0167 decision 1).
export function drawerPerTill(): boolean {
  return state.drawers?.drawer_model === "DRAWER_MODEL_PER_TERMINAL";
}

// The till this device is, whose drawer is its own, where the store keeps a drawer per till; absent
// where it keeps one, and for a device that is no till.
export function ownTill(): string | undefined {
  return drawerPerTill() ? state.drawers?.terminal_device_id : undefined;
}

// Whether a cash event naming `till` is about this device's own drawer: one naming none is about the
// store's one drawer, which is every device's. `null` where the till cannot tell — before the first
// drawers read, or on one from before the store changed model — and the shift is read back instead.
export function ownDrawer(till: string | null): boolean | null {
  if (till === null) {
    return true;
  }
  return drawerPerTill() ? till === state.drawers?.terminal_device_id : null;
}

// Each with the note-by-note breakdown where the till counted one (ADR-0186), which adds up to it.
export async function openShift(floatMinor: number, breakdown?: CountBreakdown): Promise<void> {
  const opening = { currency_code: storeCurrency(), amount_minor: floatMinor };
  replaceShift(shiftInfo(await api.openShift({ opening_float: opening, ...breakdown })));
}

export async function countShift(shiftId: string, countedMinor: number, breakdown?: CountBreakdown): Promise<void> {
  const response = await api.countShift(shiftId, { counted_minor: countedMinor, ...breakdown, ...ownOverride() });
  setState("shift", "state", response.state);
  setState("shift", "counted", response.counted_amount);
  setState("shift", "expected", response.expected_amount);
}

// With the reason for an over or short the store asks one of, where it asked (ADR-0167 decision 12).
export async function closeShift(shiftId: string, reasonCodeId?: string): Promise<ShiftInfo> {
  const response = await api.closeShift(
    shiftId,
    reasonCodeId === undefined && ownOverride().approver_code === undefined
      ? undefined
      : { ...ownOverride(), reason_code_id: reasonCodeId },
  );
  const info = shiftInfo(response);
  replaceShift(info);
  return info;
}

//
// Each answers the drawer it acted on and reads every drawer back. One that is this device's own
// is shown as its own commands show it, so the drawer at the top of the Shift screen moves too.

// Starts `till`'s drawer on a float, with an approver where it is another till's and the person needs
// one.
export async function openDrawerShift(
  till: string,
  floatMinor: number,
  approval?: ApproverRequest,
  assignee?: string,
): Promise<ShiftResponse> {
  const response = await api.openShift({
    opening_float: { currency_code: storeCurrency(), amount_minor: floatMinor },
    terminal_device_id: till,
    assigned_staff_code: assignee?.trim() || undefined,
    ...approval,
  });
  if (till === ownTill()) {
    replaceShift(shiftInfo(response));
  }
  await loadDrawers();
  return response;
}

// Enters the blind count of one drawer's shift.
export async function countDrawerShift(
  shiftId: string,
  countedMinor: number,
  approval?: ApproverRequest,
): Promise<ShiftResponse> {
  const response = await api.countShift(shiftId, { counted_minor: countedMinor, ...approval });
  if (state.shift?.shiftId === shiftId) {
    replaceShift(shiftInfo(response));
  }
  await loadDrawers();
  return response;
}

// Closes counted drawers: one on its own, which prints its own report as a close always has, or
// several in one act, every one or none, under one approver (ADR-0167 decision 10). Each drawer's
// figures come back, with what came of a combined slip where the store prints one.
export async function closeDrawerShifts(
  shiftIds: readonly string[],
  approval?: ApproverRequest,
  reasons: Readonly<Record<string, string>> = {},
): Promise<{ shifts: ShiftResponse[]; slip?: string }> {
  const [only] = shiftIds;
  // The reason given each drawer whose over or short the store asked one of (ADR-0167 decision 12),
  // and nothing more where it asked none, as before.
  const given = Object.entries(reasons).map(([shift_id, reason_code_id]) => ({
    shift_id,
    reason_code_id,
  }));
  const closed =
    shiftIds.length === 1 && only !== undefined
      ? {
          shifts: [
            await api.closeShift(
              only,
              given.length === 0 ? approval : { ...approval, reason_code_id: reasons[only] },
            ),
          ],
          shift_report_print: undefined,
        }
      : await api.batchCloseShifts({
          shift_ids: [...shiftIds],
          ...approval,
          ...(given.length === 0 ? {} : { variance_reasons: given }),
        });
  for (const response of closed.shifts) {
    if (response.shift_id === state.shift?.shiftId) {
      replaceShift(shiftInfo(response));
    }
  }
  await loadDrawers();
  return { shifts: closed.shifts, slip: closed.shift_report_print };
}

// Cash paid into or out of the drawer outside a sale (ADR-0165): the edge's new totals replace the
// held ones, and what came of opening the drawer goes back to the screen.
export async function recordCashMovement(
  shiftId: string,
  direction: "in" | "out",
  amountMinor: number,
  reasonCodeId: string,
): Promise<DrawerOutcome | undefined> {
  const movement = { amount_minor: amountMinor, reason_code_id: reasonCodeId, ...ownOverride() };
  const response =
    direction === "in" ? await api.paidIn(shiftId, movement) : await api.paidOut(shiftId, movement);
  // The shift as the edge answered: what was paid in and out, and what the drawer should hold, which
  // a store whose count is not blind is shown.
  applyShift(response);
  return response.drawer_open;
}

// The drawer opened without a sale, with a manager's code and PIN (ADR-0165) — or with none, where
// the store enforces each person's own set and the person holds the act directly (ADR-0158).
export async function openDrawerNoSale(
  reasonCodeId: string,
  approval?: ApproverRequest,
): Promise<DrawerOutcome> {
  const response = await api.openDrawer({ reason_code_id: reasonCodeId, ...(approval ?? ownOverride()) });
  return response.drawer_open;
}
