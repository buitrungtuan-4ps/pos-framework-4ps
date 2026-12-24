// The bar's destinations (ux-store #20): "Pair" is a once-per-device job, so a paired device does
// not offer it. A device with no token still reaches the pairing screen, from sign-in and from here.

import { afterEach, describe, expect, it } from "vitest";

import type { SessionState } from "../src/api/client";
import { installCredentials } from "../src/api/credentials";
import { landingFor, navDestinations } from "../src/components/StatusBar";
import { adoptSession } from "../src/state/permissions";

function withToken(token: string | null) {
  const held = new Map<string, string>();
  installCredentials({
    read: (key) => (key === "pos-edge.device-token" && token !== null ? token : (held.get(key) ?? null)),
    write: (key, value) => void held.set(key, value),
    clear: (key) => void held.delete(key),
  });
}

describe("the bar's destinations", () => {
  afterEach(() => withToken(null));

  it("leave out pairing on a paired device", () => {
    withToken("fake-device-token");
    expect(navDestinations().map((item) => item.href)).not.toContain("/pair");
  });

  it("offer pairing to a device that is not paired", () => {
    withToken(null);
    expect(navDestinations().map((item) => item.href)).toContain("/pair");
  });
});

// The bar by what a person may do (ux-store #1, UX Phase 3): keyed on catalogue permissions, never a
// role's name, so the sets below are what a preset grants and not its name.
function signedIn(permissions: string[], enforced = true, withApproval: string[] = []) {
  adoptSession({
    permissions_enforced: enforced,
    permissions,
    permissions_with_approval: withApproval,
  } as unknown as SessionState);
}

const CASHIER = [
  "sales.table.manage", "sales.line.add", "sales.line.fire", "billing.bill.open", "billing.payment.take",
  "sales.order.confirm_qr", "sales.item.mark_unavailable", "cash.shift.open", "cash.shift.close",
  "cash.movement.record",
];
const COOK = ["sales.ticket.bump", "sales.item.mark_unavailable", "inventory.waste.record"];

describe("the bar by what the signed-in person may do", () => {
  afterEach(() => signedIn([], false));

  const hrefs = () => navDestinations().map((item) => item.href);

  it("offers a cashier the floor, the counter, Today and the shift, and no devices or kitchen", () => {
    withToken("fake-device-token");
    signedIn(CASHIER);
    expect(hrefs()).toEqual(["/", "/counter", "/guests", "/today", "/shift"]);
  });

  it("offers a cook the kitchen and the pass only, and lands them on the kitchen", () => {
    withToken("fake-device-token");
    signedIn(COOK);
    expect(hrefs()).toEqual(["/kds", "/expo"]);
    expect(landingFor("/")).toBe("/kds");
  });

  it("offers a manager the devices", () => {
    withToken("fake-device-token");
    signedIn([...CASHIER, "sales.ticket.bump", "admin.device.manage", "reports.takings.view"]);
    expect(hrefs()).toContain("/devices");
    expect(landingFor("/")).toBe("/");
  });

  it("keeps a screen whose act is held only with approval", () => {
    withToken("fake-device-token");
    signedIn(COOK, true, ["billing.bill.void_settled"]);
    expect(hrefs()).toContain("/today");
  });

  it("hides nothing where the store does not enforce each person's own set", () => {
    withToken("fake-device-token");
    signedIn([], false);
    expect(hrefs()).toEqual(expect.arrayContaining(["/", "/counter", "/today", "/shift", "/devices", "/kds"]));
    expect(landingFor("/")).toBe("/");
  });
});
