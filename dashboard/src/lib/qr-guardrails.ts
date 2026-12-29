// QR ordering's guardrails as a form holds them and as the `qr` node takes them (ADR-0080): staff
// confirmation and a per-table limit over a rate window, checked here for
// the Settings area's QR ordering group (step 4.3). Also what the group's switch reads: whether the
// store runs QR ordering, and whether its menu prices anything for QR guests.

import { minutesToTime } from "../../../packages/shared/time/weekly-windows";
import type { PublishedQr, QrGuardrails } from "../api/schemas";
import { QR_ORDERING_SWITCH, type Json } from "../api/types";
import type { MessageKey } from "../i18n";

/** What a store that never published the node runs. */
export const QR_DEFAULTS: QrGuardrails = {
  staff_confirmation_required: true,
  per_table_limit: 10,
  rate_window_secs: 60,
};

/**
 * The hours the store takes QR orders in, `HH:MM` to `HH:MM` on its own clock, or `null` for always
 * open, which equal ends mean (ADR-0369).
 */
export function openHoursOf(read: PublishedQr): { readonly from: string; readonly until: string } | null {
  const from = read.open_from_minute ?? 0;
  const until = read.open_until_minute ?? 0;
  return from === until ? null : { from: minutesToTime(from), until: minutesToTime(until) };
}

/** The node's body from the form, or the key of what is wrong with it. */
export function qrGuardrailsOf(qr: QrGuardrails): QrGuardrails | MessageKey {
  const limit = Number(qr.per_table_limit);
  const window = Number(qr.rate_window_secs);
  if (!Number.isInteger(limit) || limit < 0 || !Number.isInteger(window) || window < 0) {
    return "channels.qrNumbersInvalid";
  }
  return {
    staff_confirmation_required: qr.staff_confirmation_required,
    per_table_limit: limit,
    rate_window_secs: window,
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
