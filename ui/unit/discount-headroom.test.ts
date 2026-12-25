// What a person may still take off one bill alone (ADR-0325): the ceiling less the bill's discounts
// so far, never below zero, in integer minor units; and when the panel asks for a manager or offers
// "apply what is left instead".

import { describe, expect, it } from "vitest";

import { aboveHeadroom, discountHeadroom, offersHeadroom } from "../src/lib/discount-headroom";

describe("the headroom on a bill", () => {
  it("is the ceiling less the bill's discounts so far", () => {
    expect(discountHeadroom(20_000, 0)).toBe(20_000);
    expect(discountHeadroom(20_000, 15_000)).toBe(5_000);
  });

  it("is zero under a zero ceiling: every discount on the bill needs a manager", () => {
    expect(discountHeadroom(0, 0)).toBe(0);
    expect(aboveHeadroom(1, discountHeadroom(0, 0))).toBe(true);
    expect(offersHeadroom(1, discountHeadroom(0, 0))).toBe(false);
  });

  it("is zero when the bill's discounts already reach the ceiling", () => {
    expect(discountHeadroom(20_000, 20_000)).toBe(0);
    expect(offersHeadroom(5_000, 0)).toBe(false);
    expect(offersHeadroom(null, 0, true)).toBe(false);
  });

  it("clamps to zero when a manager let the bill past the ceiling", () => {
    expect(discountHeadroom(20_000, 35_000)).toBe(0);
  });

  it("is unknown until both figures are", () => {
    expect(discountHeadroom(null, 0)).toBeNull();
    expect(discountHeadroom(20_000, null)).toBeNull();
    expect(aboveHeadroom(50_000, null)).toBe(false);
    expect(offersHeadroom(50_000, null)).toBe(false);
  });
});

describe("an amount against the headroom", () => {
  const left = discountHeadroom(20_000, 15_000);

  it("equal to it goes through alone, and nothing is offered instead", () => {
    expect(aboveHeadroom(5_000, left)).toBe(false);
    expect(offersHeadroom(5_000, left)).toBe(false);
  });

  it("one minor unit above it needs a manager, and the headroom is offered instead", () => {
    expect(aboveHeadroom(5_001, left)).toBe(true);
    expect(offersHeadroom(5_001, left)).toBe(true);
  });

  it("a percentage is judged by the edge: offered only once the edge refused it", () => {
    expect(aboveHeadroom(null, left)).toBe(false);
    expect(offersHeadroom(null, left)).toBe(false);
    expect(offersHeadroom(null, left, true)).toBe(true);
  });
});
