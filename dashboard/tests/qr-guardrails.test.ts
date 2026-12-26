// QR guardrails as a form holds them (step 4.3): the node's body, or what is wrong with the form,
// the same on Channels & payments and in the Settings area's QR group.

import { describe, expect, it } from "vitest";

import { hoursFormOf, QR_DEFAULTS, qrFormOf, qrGuardrailsOf } from "../src/lib/qr-guardrails";

describe("QR guardrails", () => {
  it("build the node's body, hours only when they are on", () => {
    const off = { on: false, open: "x", close: "", offset: "" };
    expect(qrGuardrailsOf({ ...QR_DEFAULTS, per_table_limit: 7 }, off)).toEqual({ ...QR_DEFAULTS, per_table_limit: 7 });
    const on = { on: true, open: "10", close: "22", offset: "420" };
    expect(qrGuardrailsOf(QR_DEFAULTS, on)).toMatchObject({ business_hours: { open_hour: 10, close_hour: 22, tz_offset_minutes: 420 } });
  });

  it("name what is wrong: a negative or fractional number, or an hour outside the day", () => {
    const off = hoursFormOf(QR_DEFAULTS);
    expect(qrGuardrailsOf({ ...QR_DEFAULTS, per_table_limit: -1 }, off)).toBe("channels.qrNumbersInvalid");
    expect(qrGuardrailsOf({ ...QR_DEFAULTS, rate_window_secs: 1.5 }, off)).toBe("channels.qrNumbersInvalid");
    expect(qrGuardrailsOf(QR_DEFAULTS, { on: true, open: "24", close: "1", offset: "0" })).toBe("channels.qrHoursInvalid");
  });

  it("fill a form from a node that leaves guardrails out, with the defaults the store runs", () => {
    expect(qrFormOf({})).toEqual(QR_DEFAULTS);
    expect(hoursFormOf({ ...QR_DEFAULTS, business_hours: { open_hour: 9, close_hour: 21, tz_offset_minutes: 0 } })).toEqual({
      on: true,
      open: "9",
      close: "21",
      offset: "0",
    });
  });
});
