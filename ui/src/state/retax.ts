// A bill whose tax rates changed after it opened (ADR-0355 decision 6): the edge takes no payment on it
// until somebody takes the store's current rates, so the guest is shown the new total before paying.
// The mark is per bill, so every way of paying that is refused for it leads to the one act.

import { createSignal } from "solid-js";

import { ApiError } from "../api/client";

const [changed, setChanged] = createSignal<string | null>(null);

/** Whether a payment on `billId` was refused because its rates changed and nobody has taken them yet. */
export const ratesChanged = (billId: string | null): boolean => billId !== null && changed() === billId;

/** `payment` on `billId`, marking the bill where the edge refuses it for its rates. */
export function notingRates<T>(billId: string, payment: Promise<T>): Promise<T> {
  return payment.catch((caught: unknown) => {
    if (caught instanceof ApiError && caught.reason === "BILL_RATES_CHANGED") {
      setChanged(billId);
    }
    throw caught;
  });
}

/** The bill has its rates, or is gone. */
export const ratesTaken = (): void => {
  setChanged(null);
};
