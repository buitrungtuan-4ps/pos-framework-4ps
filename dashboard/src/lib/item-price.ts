// An item's price as the item form shows it (UX Phase 2): one default price, and a price of its own
// for each channel that differs.
//
// The cloud keeps no default price. A placement on a menu carries one price per sales channel
// (ADR-0066, ADR-0069), and a channel without one is not sold on. So the default is the form's
// shorthand: it is written into every channel that has no price of its own, and read back as the
// price most channels share. Nothing new reaches the wire, and the menu screen's price sheet shows
// the same placement, channel by channel.

import type { ChannelPrice, TaxRate } from "../api/schemas";

/** The form's view of one placement's prices. */
export type PriceForm = {
  /** The price every channel without one of its own gets, in minor units, or `null`. */
  default: number | null;
  /** The channels whose price differs from the default, in minor units. */
  overrides: Record<string, number | null>;
};

/**
 * Splits a placement's per-channel prices into a default and the channels that differ.
 *
 * The default is the price the most channels share, the first such in `channels` order on a tie, so
 * an item priced the same everywhere has no overrides at all. A channel this console does not know
 * keeps its price as an override, so saving the form never drops it.
 */
export function splitPrices(prices: readonly ChannelPrice[], channels: readonly string[]): PriceForm {
  const byChannel = new Map<string, number>();
  for (const price of prices) {
    if (price.sales_channel) {
      byChannel.set(price.sales_channel, price.unit_price.amount_minor);
    }
  }
  const counts = new Map<number, number>();
  for (const channel of channels) {
    const amount = byChannel.get(channel);
    if (amount !== undefined) {
      counts.set(amount, (counts.get(amount) ?? 0) + 1);
    }
  }
  let chosen: number | null = null;
  let best = 0;
  for (const channel of channels) {
    const amount = byChannel.get(channel);
    if (amount !== undefined && (counts.get(amount) ?? 0) > best) {
      chosen = amount;
      best = counts.get(amount) ?? 0;
    }
  }
  const overrides: Record<string, number | null> = {};
  for (const [channel, amount] of byChannel) {
    if (amount !== chosen || !channels.includes(channel)) {
      overrides[channel] = amount;
    }
  }
  // A known channel with no price while others have one is not sold there, and stays that way.
  if (chosen !== null) {
    for (const channel of channels) {
      if (!byChannel.has(channel)) {
        overrides[channel] = null;
      }
    }
  }
  return { default: chosen, overrides };
}

/**
 * The per-channel prices the form means: each channel's own price, else the default.
 *
 * A channel whose override is `null` while it is listed (left blank on purpose) is not sold on; a
 * channel not listed takes the default.
 */
export function joinPrices(
  form: PriceForm,
  currency: string,
  channels: readonly string[],
): ChannelPrice[] {
  const prices: ChannelPrice[] = [];
  const extra = Object.keys(form.overrides).filter((channel) => !channels.includes(channel));
  for (const channel of [...channels, ...extra]) {
    const amount = channel in form.overrides ? form.overrides[channel] : form.default;
    if (amount !== null && amount !== undefined) {
      prices.push({ sales_channel: channel, unit_price: { currency_code: currency, amount_minor: amount } });
    }
  }
  return prices;
}

/** Whether two price lists say the same thing, whatever their order. */
export function samePrices(a: readonly ChannelPrice[], b: readonly ChannelPrice[]): boolean {
  const key = (list: readonly ChannelPrice[]) =>
    list
      .map((price) => `${price.sales_channel ?? ""}=${price.unit_price.currency_code}:${price.unit_price.amount_minor}`)
      .sort()
      .join("|");
  return key(a) === key(b);
}

/** A basis-points rate as a percent, `800` → `"8"`, `850` → `"8.5"`. */
function percent(bps: number): string {
  return String(bps / 100);
}

/**
 * The percent a tax class charges, as the item form shows it beside the class's name: `"8%"`, or
 * `"8–10%"` when its channels differ, or `null` when no channel has a rate yet.
 */
export function taxPercent(taxClassId: string, rates: readonly TaxRate[]): string | null {
  const all = rates.filter((rate) => rate.tax_class_id === taxClassId).map((rate) => rate.rate_bps);
  if (all.length === 0) {
    return null;
  }
  const low = Math.min(...all);
  const high = Math.max(...all);
  return low === high ? `${percent(low)}%` : `${percent(low)}–${percent(high)}%`;
}
