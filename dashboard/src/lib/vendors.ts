// A store's availability to a delivery marketplace (ADR-0080, `pos-proto` `VendorAvailability`). On
// the wire it is an open token (`lib/tokens.ts`): one a newer cloud added reads as a plain string,
// which a screen shows raw and a form keeps.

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
