// QR ordering's guardrails as a form holds them and as the `qr` node takes them (ADR-0080): staff
// confirmation, a per-table limit over a rate window, and optional business hours. Shared by
// Channels & payments and the Settings area's QR group (step 4.3), so both refuse a form alike.

import type { PublishedQr, QrGuardrails } from "../api/schemas";
import type { MessageKey } from "../i18n";

/** What a store that never published the node runs. */
export const QR_DEFAULTS: QrGuardrails = {
  staff_confirmation_required: true,
  per_table_limit: 10,
  rate_window_secs: 60,
  business_hours: null,
};

/** The business-hours fields as typed: on or off, and three numbers as text. */
export type QrHoursForm = { readonly on: boolean; readonly open: string; readonly close: string; readonly offset: string };

/** The hours fields a published (or drafted) node fills in. */
export function hoursFormOf(guardrails: QrGuardrails): QrHoursForm {
  const hours = guardrails.business_hours;
  return {
    on: Boolean(hours),
    open: String(hours?.open_hour ?? 0),
    close: String(hours?.close_hour ?? 0),
    offset: String(hours?.tz_offset_minutes ?? 0),
  };
}

/** The node's body from the form, or the key of what is wrong with it. */
export function qrGuardrailsOf(qr: QrGuardrails, hoursForm: QrHoursForm): QrGuardrails | MessageKey {
  const limit = Number(qr.per_table_limit);
  const window = Number(qr.rate_window_secs);
  if (!Number.isInteger(limit) || limit < 0 || !Number.isInteger(window) || window < 0) {
    return "channels.qrNumbersInvalid";
  }
  let hours: QrGuardrails["business_hours"] = null;
  if (hoursForm.on) {
    const open = Number(hoursForm.open);
    const close = Number(hoursForm.close);
    const offset = Number(hoursForm.offset);
    const hour = (value: number) => Number.isInteger(value) && value >= 0 && value <= 23;
    if (!hour(open) || !hour(close) || !Number.isInteger(offset)) {
      return "channels.qrHoursInvalid";
    }
    hours = { open_hour: open, close_hour: close, tz_offset_minutes: offset };
  }
  return {
    staff_confirmation_required: qr.staff_confirmation_required,
    per_table_limit: limit,
    rate_window_secs: window,
    business_hours: hours,
  };
}

/**
 * The guardrails form for what the store's `qr` node carries. The node leaves out a guardrail it was
 * never given, and the form then shows the default the store runs: confirmation required (ADR-0057)
 * and the guest intake's limit and window.
 */
export function qrFormOf(read: PublishedQr): QrGuardrails {
  return {
    staff_confirmation_required:
      read.staff_confirmation_required ?? QR_DEFAULTS.staff_confirmation_required,
    per_table_limit: read.per_table_limit ?? QR_DEFAULTS.per_table_limit,
    rate_window_secs: read.rate_window_secs ?? QR_DEFAULTS.rate_window_secs,
    business_hours: read.business_hours ?? null,
  };
}
