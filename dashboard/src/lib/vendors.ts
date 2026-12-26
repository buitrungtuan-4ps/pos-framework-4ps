// A store's availability to a delivery marketplace (ADR-0080, `pos-proto` `VendorAvailability`). On
// the wire it is an open token (`lib/tokens.ts`): one a newer cloud added reads as a plain string,
// which a screen shows raw and a form keeps.
//
// Also what a vendor-policy form sends (`vendorPoliciesBody`), shared by Channels & payments and the
// Settings area's vendor group (step 4.3), so both refuse a form alike.

import type { VendorPolicy } from "../api/schemas";
import type { MessageKey } from "../i18n";

/** An availability this console can label. */
export type KnownVendorAvailability =
  | "VENDOR_AVAILABILITY_OPEN"
  | "VENDOR_AVAILABILITY_BUSY"
  | "VENDOR_AVAILABILITY_CLOSED";

/** The availabilities offered in the vendor-policy editor. */
export const VENDOR_AVAILABILITIES: readonly KnownVendorAvailability[] = [
  "VENDOR_AVAILABILITY_OPEN",
  "VENDOR_AVAILABILITY_BUSY",
  "VENDOR_AVAILABILITY_CLOSED",
];

/** Each availability's label. */
export const AVAILABILITY_LABEL: Record<KnownVendorAvailability, MessageKey> = {
  VENDOR_AVAILABILITY_OPEN: "channels.vendor.open",
  VENDOR_AVAILABILITY_BUSY: "channels.vendor.busy",
  VENDOR_AVAILABILITY_CLOSED: "channels.vendor.closed",
};

/** A policy a form adds: open, enabled, no prep time, nothing suppressed. */
export function newVendorPolicy(): VendorPolicy {
  return { vendor: "", enabled: true, availability: "VENDOR_AVAILABILITY_OPEN", prep_minutes: 0, suppressed_items: [] };
}

/** The policies a form sends, prep minutes as numbers, or the key of what is wrong with one. */
export function vendorPoliciesBody(policies: readonly VendorPolicy[]): VendorPolicy[] | MessageKey {
  for (const policy of policies) {
    if (!policy.vendor.trim()) {
      return "channels.vendorNameRequired";
    }
    if (!Number.isInteger(Number(policy.prep_minutes)) || Number(policy.prep_minutes) < 0) {
      return "channels.vendorPrepInvalid";
    }
  }
  return policies.map((policy) => ({ ...policy, prep_minutes: Number(policy.prep_minutes) }));
}

/** A `{policies: [...]}` body's policies; `"integrations"` for ADR-0215's connections; `null` for none. */
export function policiesIn(value: unknown): VendorPolicy[] | "integrations" | null {
  if (value === null || typeof value !== "object") {
    return null;
  }
  const body = value as { policies?: unknown; vendors?: unknown };
  if (Array.isArray(body.policies)) {
    return body.policies.filter((policy) => policy !== null && typeof policy === "object") as VendorPolicy[];
  }
  return Array.isArray(body.vendors) ? "integrations" : null;
}
