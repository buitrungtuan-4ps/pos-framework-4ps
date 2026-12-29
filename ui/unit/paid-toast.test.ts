// The floor's "Paid" toast (`src/state/paid-toast.ts`, `src/components/PaidToast.tsx`, ADR-0339
// decision 3): one bill at a time, gone by itself after its time unless something holds it, and a
// copy of the receipt in one tap for a person who may print one, said back in the toast.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render } from "solid-js/web";

import { api } from "../src/api/client";
import type { SessionState } from "../src/api/client";
import type { ReprintResponse } from "../src/api/schemas";
import { PaidToast } from "../src/components/PaidToast";
import { t } from "../src/i18n";
import { PAID_TOAST_MS, holdPaid, paidBill, releasePaid, showPaid } from "../src/state/paid-toast";
import { adoptSession } from "../src/state/permissions";

let dispose: (() => void) | undefined;

function signedIn(permissions: string[]) {
  adoptSession({ permissions_enforced: true, permissions, permissions_with_approval: [] } as unknown as SessionState);
}

function draw(): HTMLElement {
  const target = document.createElement("div");
  document.body.append(target);
  dispose = render(PaidToast, target);
  return target;
}

const toast = (root: HTMLElement) => root.querySelector<HTMLElement>('[data-outcome="settled"]');
const button = (root: HTMLElement, label: string) =>
  [...root.querySelectorAll("button")].find((found) => found.textContent === label);

beforeEach(() => {
  vi.useFakeTimers();
  signedIn(["billing.receipt.reprint"]);
});

afterEach(() => {
  showPaid(null);
  dispose?.();
  dispose = undefined;
  document.body.replaceChildren();
  vi.useRealTimers();
});

describe("the paid toast's time", () => {
  it("shows one bill and leaves by itself", () => {
    showPaid("b1");
    expect(paidBill()).toBe("b1");
    vi.advanceTimersByTime(PAID_TOAST_MS - 1);
    expect(paidBill()).toBe("b1");
    vi.advanceTimersByTime(1);
    expect(paidBill()).toBeNull();
  });

  it("is replaced by the next settle, whose time starts afresh", () => {
    showPaid("b1");
    vi.advanceTimersByTime(PAID_TOAST_MS - 1);
    showPaid("b2");
    vi.advanceTimersByTime(PAID_TOAST_MS - 1);
    expect(paidBill()).toBe("b2");
    vi.advanceTimersByTime(1);
    expect(paidBill()).toBeNull();
  });

  it("stays while held, and its whole time starts again on release", () => {
    showPaid("b1");
    holdPaid();
    vi.advanceTimersByTime(PAID_TOAST_MS * 3);
    expect(paidBill()).toBe("b1");
    releasePaid();
    vi.advanceTimersByTime(PAID_TOAST_MS - 1);
    expect(paidBill()).toBe("b1");
    vi.advanceTimersByTime(1);
    expect(paidBill()).toBeNull();
  });

  it("is not brought back by a release after it has gone", () => {
    showPaid("b1");
    showPaid(null);
    releasePaid();
    expect(paidBill()).toBeNull();
  });
});

describe("the paid toast's time as a design token", () => {
  /** `showPaid` from a fresh module, which reads the token on its first toast, under `token`. */
  async function freshUnder(token: string | null) {
    document.documentElement.style.removeProperty("--duration-toast-paid");
    if (token !== null) document.documentElement.style.setProperty("--duration-toast-paid", token);
    vi.resetModules();
    return import("../src/state/paid-toast");
  }

  afterEach(() => document.documentElement.style.removeProperty("--duration-toast-paid"));

  it.each([["12s", 12_000], ["7500ms", 7500], ["5.5s", 5500], ["1ms", 5000], ["0.5s", 5000], [null, PAID_TOAST_MS], ["0s", PAID_TOAST_MS], ["soon", PAID_TOAST_MS]])(
    "under %s stays %d ms, and reads it once",
    async (token, ms) => {
      const fresh = await freshUnder(token);
      fresh.showPaid("b1");
      document.documentElement.style.setProperty("--duration-toast-paid", "60s");
      vi.advanceTimersByTime(ms - 1);
      expect(fresh.paidBill()).toBe("b1");
      vi.advanceTimersByTime(1);
      expect(fresh.paidBill()).toBeNull();
      fresh.showPaid("b2");
      vi.advanceTimersByTime(ms);
      expect(fresh.paidBill()).toBeNull();
    },
  );
});

describe("the paid toast on the floor", () => {
  it("draws nothing until a bill settles, then says so in a polite live region", () => {
    const root = draw();
    expect(toast(root)).toBeNull();
    showPaid("b1");
    expect(toast(root)?.querySelector('[role="status"]')?.textContent).toBe(t("pay.settled"));
  });

  it("offers the copy only to a person who may print one, and its dismiss to everyone", () => {
    const root = draw();
    showPaid("b1");
    expect(button(root, t("pay.print_again"))).toBeDefined();
    signedIn([]);
    expect(button(root, t("pay.print_again"))).toBeUndefined();
    button(root, t("common.dismiss"))?.click();
    expect(toast(root)).toBeNull();
  });

  it("stays while it has focus, and goes its time after focus leaves", () => {
    const root = draw();
    showPaid("b1");
    toast(root)?.dispatchEvent(new FocusEvent("focusin", { bubbles: true }));
    vi.advanceTimersByTime(PAID_TOAST_MS * 2);
    expect(toast(root)).not.toBeNull();
    toast(root)?.dispatchEvent(new FocusEvent("focusout", { bubbles: true }));
    vi.advanceTimersByTime(PAID_TOAST_MS);
    expect(toast(root)).toBeNull();
  });

  it("prints the copy of that bill in one tap, says what came of it, and starts its time again", async () => {
    vi.useRealTimers();
    const reprint = vi
      .spyOn(api, "reprintReceipt")
      .mockResolvedValue({ bill_id: "b1", copy_number: 2, receipt_number: 42, receipt_print: "PRINTED" } as ReprintResponse);
    const root = draw();
    showPaid("b1");
    button(root, t("pay.print_again"))?.click();
    await vi.waitFor(() =>
      expect(root.querySelector('[data-outcome="receipt-reprinted"]')?.textContent).toBe(t("pay.copy_printed", { number: 2 })),
    );
    expect(reprint).toHaveBeenCalledExactlyOnceWith("b1");
    expect(paidBill()).toBe("b1");
  });

  it("says a copy the edge did not answer for is not confirmed, as an alert", async () => {
    vi.useRealTimers();
    vi.spyOn(api, "reprintReceipt").mockRejectedValue(new TypeError("connection reset"));
    const root = draw();
    showPaid("b1");
    button(root, t("pay.print_again"))?.click();
    await vi.waitFor(() => expect(root.querySelector('[role="alert"]')?.textContent).toBe(t("print.unconfirmed")));
    expect(toast(root)).not.toBeNull();
  });

  it("draws the next settle's toast afresh, without the last one's copy line", async () => {
    vi.useRealTimers();
    vi.spyOn(api, "reprintReceipt").mockResolvedValue({ bill_id: "b1", copy_number: 1, receipt_number: 42, receipt_print: "NO_PRINTER" } as ReprintResponse);
    const root = draw();
    showPaid("b1");
    button(root, t("pay.print_again"))?.click();
    await vi.waitFor(() => expect(root.querySelector('[data-outcome="receipt-reprinted"]')).not.toBeNull());
    showPaid("b2");
    expect(root.querySelector('[data-outcome="receipt-reprinted"]')).toBeNull();
    expect(toast(root)).not.toBeNull();
  });
});
