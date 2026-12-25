// `state/permissions.ts`: the signed-in person's own discount ceiling, as the session read sends it
// (ADR-0313).

import { describe, expect, it } from "vitest";

import type { SessionState } from "../src/api/client";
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
