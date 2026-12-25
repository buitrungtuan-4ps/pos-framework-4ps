// The discount panel's inputs: the signed-in person's own ceiling, as the session read sends it
// (ADR-0313), and a typed percentage as an exact rate (ADR-0314).

import { describe, expect, it } from "vitest";

import type { SessionState } from "../src/api/client";
import { parsePercent } from "../src/lib/money";
import { adoptSession, discountCeiling, forgetPermissions } from "../src/state/permissions";

function read(extra: Partial<Record<string, unknown>>): SessionState {
  return { permissions_enforced: true, permissions: [], permissions_with_approval: [], ...extra } as unknown as SessionState;
}

describe("the person's discount ceiling", () => {
  it("is the figure the edge sent, in minor units", () => {
    adoptSession(read({ discount_ceiling: { currency_code: "VND", amount_minor: 20_000 } }));
    expect(discountCeiling()).toBe(20_000);
  });

  it("is zero where the edge says zero: every discount needs a manager", () => {
    adoptSession(read({ discount_ceiling: { currency_code: "VND", amount_minor: 0 } }));
    expect(discountCeiling()).toBe(0);
  });

  it("is unknown from an edge too old to send it, and once nobody is signed in", () => {
    adoptSession(read({}));
    expect(discountCeiling()).toBeNull();
    adoptSession(read({ discount_ceiling: { currency_code: "VND", amount_minor: 5_000 } }));
    forgetPermissions();
    expect(discountCeiling()).toBeNull();
  });
});

describe("a percentage the cashier typed", () => {
  it("is an exact rate in basis points, never a float", () => {
    expect(parsePercent("10")).toEqual({ numerator: 1_000, denominator: 10_000 });
    expect(parsePercent("12.5")).toEqual({ numerator: 1_250, denominator: 10_000 });
    expect(parsePercent("12,25")).toEqual({ numerator: 1_225, denominator: 10_000 });
    expect(parsePercent("100")).toEqual({ numerator: 10_000, denominator: 10_000 });
    expect(parsePercent("0.01")).toEqual({ numerator: 1, denominator: 10_000 });
  });

  it("is nothing outside 0% to 100% or with more than two decimals", () => {
    for (const typed of ["", "0", "0.00", "100.01", "101", "12.345", "-5", "1e2", "abc", "1.2.3"]) {
      expect(parsePercent(typed), typed).toBeNull();
    }
  });
});
