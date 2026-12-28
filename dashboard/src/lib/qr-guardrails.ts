// QR ordering's guardrails as a form holds them and as the `qr` node takes them (ADR-0080): staff
// confirmation, a per-table limit over a rate window, and optional business hours, checked here for
// the Settings area's QR ordering group (step 4.3). Also what the group's switch reads: whether the
// store runs QR ordering, and whether its menu prices anything for QR guests.

import type { PublishedQr, QrGuardrails } from "../api/schemas";
import { QR_ORDERING_SWITCH, type Json } from "../api/types";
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

/**
 * Whether a store's effective document has QR ordering on: its switch, or off when the document
 * does not set it, which is the switch's declared default (`GET /admin/capabilities`).
 */
export function qrSwitchOf(document: Json | null): boolean {
  if (document !== null && typeof document === "object" && !Array.isArray(document)) {
    return (document as Record<string, Json>)[QR_ORDERING_SWITCH] === true;
  }
  return false;
}

/**
 * Whether the store's published menu prices anything for QR guests: a QR row with an item, or a
 * fallback catalog with one, which a channel without a row sells from. With neither, a guest's QR
 * order has nothing to buy, so switching QR on warns (O10).
 */
export function qrPriced(document: Json | null): boolean {
  const object = (value: Json | null | undefined): Record<string, Json> =>
    value !== null && value !== undefined && typeof value === "object" && !Array.isArray(value) ? value : {};
  const hasItems = (catalog: Json | undefined): boolean => {
    const items = object(catalog ?? null)["items"];
    return Array.isArray(items) && items.length > 0;
  };
  const menu = object(object(document)["menu"]);
  const rows = Array.isArray(menu["channels"]) ? menu["channels"] : [];
  const qrRow = rows.map((row) => object(row)).find((row) => row["sales_channel"] === "SALES_CHANNEL_QR");
  return qrRow ? hasItems(qrRow["catalog"]) : hasItems(menu["fallback"]);
}
