// The pay pad the table and the counter share (`src/state/pay-pad.ts`): what a tender records, the
// change, and what is cleared between guests.

import { createSignal } from "solid-js";
import { describe, expect, it } from "vitest";

import { usePayPad } from "../src/state/pay-pad";

const vnd = (amount: number) => ({ amount_minor: amount, currency_code: "VND" });

function padFor(amount: number, share = amount) {
  const [due, setDue] = createSignal(share);
  return { pad: usePayPad({ total: () => amount, due, currency: () => "VND" }), setDue };
}

describe("the pay pad", () => {
  it("takes exactly the sale plus the tip when no note is chosen", () => {
    const { pad } = padFor(97_900);
    pad.setTip(9_790);
    expect(pad.cash()).toEqual({
      method: "PAYMENT_METHOD_CASH",
      tendered: vnd(107_690),
      applied_to_bill: vnd(97_900),
      tip: vnd(9_790),
    });
    expect(pad.exactly("PAYMENT_METHOD_CARD").tendered).toEqual(vnd(107_690));
    expect(pad.quickCash()[0]).toBe(107_690);
  });

  it("gives change after the tip, and none for a card whatever note was tapped first", () => {
    const { pad } = padFor(97_900);
    pad.setTip(2_100);
    pad.choose(200_000);
    expect(pad.change()).toBe(100_000);
    expect(pad.cash().tendered).toEqual(vnd(200_000));
    expect(pad.exactly("PAYMENT_METHOD_QR").tendered).toEqual(vnd(100_000));
  });

  it("says how much a typed figure falls short, and a tapped key puts the typed one aside", () => {
    const { pad } = padFor(97_900);
    pad.typeTender();
    expect(pad.invalid()).toBe(true);
    pad.setTypedText("90000");
    expect(pad.shortBy()).toBe(7_900);
    expect(pad.invalid()).toBe(true);
    pad.choose(100_000);
    expect(pad.invalid()).toBe(false);
    expect(pad.change()).toBe(2_100);
    pad.typeTender();
    expect(pad.typedText()).toBe("90000");
  });

  it("pays a share of a split bill while the tip keys stay a share of the whole", () => {
    const { pad, setDue } = padFor(300_000, 100_000);
    expect(pad.cash().applied_to_bill).toEqual(vnd(100_000));
    setDue(100_001);
    expect(pad.quickCash()[0]).toBe(100_001);
    expect(pad.tipKeys()).toEqual([15_000, 30_000, 45_000]);
  });

  it("carries nothing to the next guest", () => {
    const { pad } = padFor(97_900);
    pad.setTip(9_790);
    pad.typeTender();
    pad.setTypedText("1");
    pad.clear();
    expect([pad.tip(), pad.typing(), pad.typedText(), pad.tender()]).toEqual([0, false, "", null]);
  });
});
