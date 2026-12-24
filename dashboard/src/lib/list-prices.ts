// A placement's prices typed for price lists ([ADR-0302](../../../docs/adr/0302-a-sale-line-records-the-price-list-that-priced-it-and-a-list-may-type-an-items-price.md)
// decision 1): a delivery app's own price for one item, on the list the app's connection names.
//
// The editor holds each as a channel, a code and an amount; this module turns them into the wire
// rows and says, before the request goes, whether POS Cloud would refuse them. The server keeps the
// same rules (`list_price_violations`) and stays the authority. Nothing here is personal data.

import type { components } from "../api/generated/admin";
import { PRICE_LIST_CODE } from "./price-rules";

export type ListPrice = components["schemas"]["ListPrice"];

/** The most list prices one placement carries: POS Cloud's `MAX_PRICE_LISTS`. */
export const MOST_LIST_PRICES = 16;

/** One list price as the editor holds it. */
export interface ListPriceDraft {
  readonly channel: string;
  readonly code: string;
  /** Minor units; `null` while nothing is typed. */
  readonly amount: number | null;
}

/** A new row: delivery, no code and no price yet. */
export function newListPrice(): ListPriceDraft {
  return { channel: "SALES_CHANNEL_DELIVERY", code: "", amount: null };
}

/** The stored list prices as drafts, in their order. */
export function listPriceDrafts(prices: readonly ListPrice[] | undefined): ListPriceDraft[] {
  return (prices ?? []).map((price) => ({
    channel: price.sales_channel,
    code: price.price_list_code,
    amount: price.unit_price.amount_minor,
  }));
}

/**
 * The drafts as wire rows in `currency`, or `null` when POS Cloud would refuse them: a code that is
 * not 1 to 32 of A–Z, 0–9 and _ starting with a letter, a missing or negative price, a repeated
 * channel and list, or more than {@link MOST_LIST_PRICES}.
 */
export function listPricesFrom(drafts: readonly ListPriceDraft[], currency: string): ListPrice[] | null {
  const seen = new Set<string>();
  const prices: ListPrice[] = [];
  for (const draft of drafts) {
    const key = `${draft.channel}/${draft.code}`;
    if (!PRICE_LIST_CODE.test(draft.code) || draft.amount === null || draft.amount < 0 || seen.has(key)) {
      return null;
    }
    seen.add(key);
    prices.push({
      sales_channel: draft.channel,
      price_list_code: draft.code,
      unit_price: { currency_code: currency, amount_minor: draft.amount },
    });
  }
  return prices.length > MOST_LIST_PRICES ? null : prices;
}
