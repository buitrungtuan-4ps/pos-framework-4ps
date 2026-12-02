// Every button that cites a reason says why it is greyed out (UX Phase 1, ux-store #4, #11, #17).
//
// "Void", "Discount" and "Open drawer" are disabled while the store has no reason for the act. The
// till said so only while the reason list was loading or had failed; a list that loaded and named
// no reason for the act left the button grey with nothing under it.

import { afterEach, describe, expect, it } from "vitest";
import { render } from "solid-js/web";

import { WhyNoReason } from "../src/components/StoreData";
import { applyReasonCodes } from "../src/state/store";

const VOID_LINE = "REASON_ACTION_VOID_LINE";

function mount(): HTMLElement {
  const target = document.createElement("div");
  document.body.append(target);
  render(() => WhyNoReason({ action: VOID_LINE, id: "why" }), target);
  return target;
}

describe("why a reason button is disabled", () => {
  afterEach(() => {
    document.body.innerHTML = "";
    applyReasonCodes({ reasons: [] } as never);
  });

  it("says a manager must add a reason when the list names none for the act", () => {
    applyReasonCodes({
      reasons: [{ reason_code_id: "01FAKEREASONAAAAAAAAAAAAAA", label: "Out of stock", applies_to: ["REASON_ACTION_REFUSE_ORDER"] }],
    } as never);
    expect(mount().textContent).toContain("Ask a manager to add one on the console");
  });

  it("says nothing once there is a reason to pick", () => {
    applyReasonCodes({
      reasons: [{ reason_code_id: "01FAKEREASONAAAAAAAAAAAAAA", label: "Wrong item", applies_to: [VOID_LINE] }],
    } as never);
    expect(mount().textContent).toBe("");
  });
});
