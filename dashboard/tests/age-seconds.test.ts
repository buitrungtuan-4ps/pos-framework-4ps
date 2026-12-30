import { afterEach, expect, it, vi } from "vitest";

import { ageSeconds } from "../src/lib/clock";

afterEach(() => vi.useRealTimers());

it("counts from now, and never below zero for a clock that runs ahead", () => {
  vi.useFakeTimers({ now: 60_000 });
  expect(ageSeconds(45_000)).toBe(15);
  vi.setSystemTime(90_000);
  expect(ageSeconds(45_000)).toBe(45);
  expect(ageSeconds(120_000)).toBe(0);
});
