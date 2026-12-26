// A vendor-policy form (step 4.3): what it sends or what is wrong with it, and which bodies hold
// policies the Settings area's vendor group may edit.

import { describe, expect, it } from "vitest";

import type { VendorPolicy } from "../src/api/schemas";
import { newVendorPolicy, policiesIn, vendorPoliciesBody } from "../src/lib/vendors";

describe("vendor policies", () => {
  it("send prep minutes as numbers, and refuse a blank name or a bad prep time", () => {
    const typed = { ...newVendorPolicy(), vendor: "Fake Eats", prep_minutes: "15" as unknown as number };
    expect(vendorPoliciesBody([typed])).toEqual([{ ...typed, prep_minutes: 15 }]);
    expect(vendorPoliciesBody([newVendorPolicy()])).toBe("channels.vendorNameRequired");
    expect(vendorPoliciesBody([{ ...newVendorPolicy(), vendor: "x", prep_minutes: -1 }])).toBe("channels.vendorPrepInvalid");
  });

  it("read policies from a body, and tell Integrations' delivery connections apart", () => {
    const policy = { ...newVendorPolicy(), vendor: "Fake Eats" } as VendorPolicy;
    expect(policiesIn({ policies: [policy] })).toEqual([policy]);
    expect(policiesIn({ vendors: [{}] })).toBe("integrations");
    expect(policiesIn(null)).toBeNull();
    expect(policiesIn({})).toBeNull();
  });
});
