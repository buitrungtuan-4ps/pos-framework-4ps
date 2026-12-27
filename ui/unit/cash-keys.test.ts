// The cash keys (`src/components/CashKeys.tsx`, ADR-0321 decision 8, ADR-0336): the key for exactly
// what is owed reads Exact with that amount under it and takes the cash in one tap, tip or not; a
// note key only chooses; and every key waits until the edge's figure is in. Amounts are integer minor
// units throughout.

import { afterEach, describe, expect, it } from "vitest";
import { createSignal } from "solid-js";
import { render } from "solid-js/web";

import { CashKeys } from "../src/components/CashKeys";

let dispose: (() => void) | undefined;

afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.body.replaceChildren();
});

/** The sale before any tip, and the one note the store publishes. */
const SALE = 245_000;
const NOTE = 500_000;

function draw(options: { waiting: () => boolean; tip: () => number }) {
  const exacts: number[] = [];
  const chosen: number[] = [];
  const target = document.createElement("div");
  document.body.append(target);
  dispose = render(
    () =>
      CashKeys({
        get amounts() {
          return [SALE + options.tip(), NOTE];
        },
        get due() {
          return SALE + options.tip();
        },
        currency: "VND",
        tender: null,
        typing: false,
        get waiting() {
          return options.waiting();
        },
        busy: false,
        setTender: (amount) => chosen.push(amount),
        payExact: (amount) => exacts.push(amount),
        typeTender: () => undefined,
      }) as Node,
    target,
  );
  const exactKey = () => target.querySelector<HTMLButtonElement>('[data-step="payExact"]');
  return { target, exacts, chosen, exactKey };
}

describe("the exact key", () => {
  it("takes the sale alone in one tap when there is no tip", () => {
    const { exacts, chosen, exactKey } = draw({ waiting: () => false, tip: () => 0 });
    expect(exactKey()?.querySelector("[data-tender-label]")?.textContent).toBe("Exact");
    exactKey()?.click();
    expect(exacts).toEqual([SALE]);
    expect(chosen).toEqual([]);
  });

  it("follows the tip as it is chosen and takes the sale plus the tip in the same one tap", () => {
    const [tip, setTip] = createSignal(0);
    const { target, exacts, chosen, exactKey } = draw({ waiting: () => false, tip });
    setTip(24_500);
    // Still the one exact key, still drawn as Exact, and no note key took its place.
    expect(target.querySelectorAll('[data-step="payExact"]')).toHaveLength(1);
    expect(exactKey()?.querySelector("[data-tender-label]")?.textContent).toBe("Exact");
    expect(exactKey()?.querySelector("[data-tender-amount]")?.textContent).toBe("VND 269,500");
    exactKey()?.click();
    expect(exacts).toEqual([SALE + 24_500]);
    expect(Number.isInteger(exacts[0])).toBe(true);
    expect(chosen).toEqual([]);
  });

  it("is disabled until the edge's figure is in, then takes a tap", () => {
    const [waiting, setWaiting] = createSignal(true);
    const { target, exacts, exactKey } = draw({ waiting, tip: () => 24_500 });
    const keys = target.querySelector("fieldset");
    expect(keys?.disabled).toBe(true);
    expect(exactKey()?.matches(":disabled")).toBe(true);
    setWaiting(false);
    expect(keys?.disabled).toBe(false);
    expect(exactKey()?.matches(":disabled")).toBe(false);
    exactKey()?.click();
    expect(exacts).toEqual([SALE + 24_500]);
  });
});

describe("a note key", () => {
  it("only chooses the tender, with or without a tip, for Take cash to take", () => {
    const { target, exacts, chosen } = draw({ waiting: () => false, tip: () => 24_500 });
    target.querySelector<HTMLButtonElement>('[data-step="setTender"]')?.click();
    expect(chosen).toEqual([NOTE]);
    expect(exacts).toEqual([]);
  });
});
