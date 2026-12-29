// A bill line's own menu (`src/components/RepriceLine.tsx`): offered on a line the edge has, never on
// one still being sent, whose id the edge does not know.

import { afterEach, expect, it } from "vitest";
import { createComponent, render } from "solid-js/web";

import type { SessionState } from "../src/api/client";
import { PRICE_OVERRIDE, RepriceLine } from "../src/components/RepriceLine";
import { adoptSession } from "../src/state/permissions";
import { PENDING, setState } from "../src/state/slices/core";
import type { OrderLine } from "../src/state/store";

afterEach(() => {
  setState("reasonCodes", []);
  document.body.replaceChildren();
});

function menus(orderLineId: string): number {
  adoptSession({ permissions_enforced: true, permissions: ["billing.price.override"], permissions_with_approval: [] } as unknown as SessionState);
  setState("reasonCodes", [{ reason_code_id: "r1", display_name: "Wrong price", applies_to: [PRICE_OVERRIDE] }] as never);
  const line = { orderLineId, orderId: "o1", name: "Iced tea", state: "ORDER_LINE_STATE_ADDED" } as OrderLine;
  const target = document.createElement("div");
  document.body.append(target);
  const dispose = render(() => createComponent(RepriceLine, { line, billOpen: false }), target);
  const count = target.querySelectorAll("button").length;
  dispose();
  return count;
}

it("offers the menu on a line the edge has, and not on one still being sent", () => {
  expect(menus("01J0000000000000000000000A")).toBe(1);
  expect(menus(`${PENDING}1`)).toBe(0);
});
