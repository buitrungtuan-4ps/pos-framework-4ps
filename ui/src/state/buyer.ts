// The corporate buyer, when a company asks for a tax invoice (ADR-0107), as the pay screen and the
// counter's pad hold it: for the length of one settle, and never stored. The till keeps no customer
// list, which is the point: a cross-bill index of buyers is a profiling feature with its own consent
// posture, not a side effect of issuing invoices.

import { createSignal } from "solid-js";

import type { BuyerRequest } from "../api/schemas";

export function useBuyer() {
  const [name, setName] = createSignal("");
  const [taxCode, setTaxCode] = createSignal("");
  const [address, setAddress] = createSignal("");
  const [email, setEmail] = createSignal("");
  const optional = (value: string) => (value.trim() === "" ? undefined : value.trim());
  return {
    name,
    setName,
    taxCode,
    setTaxCode,
    address,
    setAddress,
    email,
    setEmail,
    /**
     * What the cashier typed, or nothing. A blank name means no buyer: the one field both Japan's
     * qualified invoice and India's Rule 46 require is the name, so a tax code with no name beside it
     * is an incomplete document rather than a partial one.
     */
    request: (): BuyerRequest | undefined => {
      const buyer = optional(name());
      return buyer === undefined
        ? undefined
        : { name: buyer, tax_code: optional(taxCode()), address: optional(address()), email: optional(email()) };
    },
    clear: () => [setName, setTaxCode, setAddress, setEmail].forEach((set) => set("")),
  };
}

export type Buyer = ReturnType<typeof useBuyer>;
