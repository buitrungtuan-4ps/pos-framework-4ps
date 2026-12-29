// QR guardrails as a form holds them (step 4.3): the node's body, or what is wrong with the form, and
// the hours the store takes QR orders in.

import { describe, expect, it } from "vitest";

import { openHoursOf, QR_DEFAULTS, qrFormOf, qrGuardrailsOf } from "../src/lib/qr-guardrails";

describe("QR guardrails", () => {
  it("build the node's body", () => {
    expect(qrGuardrailsOf({ ...QR_DEFAULTS, per_table_limit: 7 })).toEqual({ ...QR_DEFAULTS, per_table_limit: 7 });
  });

  it("name what is wrong: a negative or fractional number", () => {
    expect(qrGuardrailsOf({ ...QR_DEFAULTS, per_table_limit: -1 })).toBe("channels.qrNumbersInvalid");
    expect(qrGuardrailsOf({ ...QR_DEFAULTS, rate_window_secs: 1.5 })).toBe("channels.qrNumbersInvalid");
  });

  it("fill a form from a node that leaves guardrails out, with the defaults the store runs", () => {
    expect(qrFormOf({})).toEqual(QR_DEFAULTS);
    expect(qrFormOf({ open_from_minute: 630 })).toEqual(QR_DEFAULTS);
  });

  it("read the hours as times of day, and equal ends as always open", () => {
    expect(openHoursOf({})).toBeNull();
    expect(openHoursOf({ open_from_minute: 600, open_until_minute: 600 })).toBeNull();
    expect(openHoursOf({ open_from_minute: 630 })).toEqual({ from: "10:30", until: "00:00" });
    expect(openHoursOf({ open_from_minute: 1080, open_until_minute: 120 })).toEqual({ from: "18:00", until: "02:00" });
  });
});
