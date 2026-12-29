// The counter's tenders (`src/screens/Takeaway.tsx`): Take cash, Card and QR each wait for the payment
// already out, as Exact does, so a double tap sends one: a settle, or a card to the terminal (`docs/ui-ux.md`, the counter).

import { afterEach, describe, expect, it, vi } from "vitest";

const order = {
  order_id: "01J00000000000000000000001",
  bill_id: "01J0000000000000000000000B",
  queue_number: 7,
  items: [],
  total_due: { currency_code: "VND", amount_minor: 97_900 },
};
let release = () => {};
const settles: unknown[] = [];

vi.mock("../src/api/client", async (actual) => ({
  ...(await actual<typeof import("../src/api/client")>()),
  api: {
    openOrders: async () => [order],
    billCheck: async () => ({ bill_id: order.bill_id, state: "BILL_STATE_OPEN", total_due: order.total_due }),
    // No card holds the bill: the edge answers 404, and the mock an error the till reads as nothing known.
    parkedCard: () => Promise.reject(new Error("no card on this bill")),
    takeCard: (_billId: string, body: unknown) => {
      settles.push(body);
      return new Promise((resolve) => {
        release = () => resolve({ bill_id: order.bill_id, payment_id: "", outcome: "PAYMENT_OUTCOME_DECLINED" });
      });
    },
    settleBill: (_billId: string, body: unknown) => {
      settles.push(body);
      return new Promise((resolve) => {
        release = () => resolve({ bill_id: order.bill_id, state: "BILL_STATE_SETTLED" });
      });
    },
  },
}));

const { MemoryRouter, createMemoryHistory } = await import("@solidjs/router");
const { render } = await import("solid-js/web");
const { Takeaway } = await import("../src/screens/Takeaway");

let dispose: (() => void) | undefined;

afterEach(() => {
  release();
  dispose?.();
  dispose = undefined;
  settles.length = 0;
  document.body.innerHTML = "";
});

/** The counter at `/counter` with its one order's pad open. */
async function padOpen() {
  const history = createMemoryHistory();
  history.set({ value: "/counter" });
  const target = document.createElement("div");
  document.body.append(target);
  dispose = render(() => MemoryRouter({ history, children: [{ path: "/counter", component: Takeaway }] }), target);
  const find = (step: string) => target.querySelector<HTMLButtonElement>(`[data-step="${step}"]`);
  await vi.waitFor(() => expect(find("charge")).not.toBeNull());
  find("charge")?.click();
  // Every tender waits for the bill's own figure.
  await vi.waitFor(() => expect(find("payCash")?.disabled).toBe(false));
  return find;
}

describe("a counter tender", () => {
  it.each(["payCash", "payCard", "payQr"])("%s sends one payment for a double tap, and takes no tap while it is out", async (step) => {
    const find = await padOpen();
    const button = find(step);
    button?.click();
    button?.click();
    expect(settles).toHaveLength(1);
    expect(button?.disabled).toBe(true);
    expect(button?.getAttribute("aria-busy")).toBe("true");
    for (const other of ["payCash", "payCard", "payQr", "payExact"]) {
      find(other)?.click();
    }
    expect(settles).toHaveLength(1);
  });
});
