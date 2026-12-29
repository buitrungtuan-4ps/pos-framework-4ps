// `api/storeClock.ts`: the device learns the store server's time from its answers, and does not
// follow the header's own rounding.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const NOON = Date.UTC(2026, 11, 29, 12);

/** A fresh copy of the module that has seen answers dated `dates`, on a device reading noon. */
async function seen(...dates: (number | null)[]) {
  vi.resetModules();
  const module = await import("../src/api/storeClock");
  for (const date of dates) {
    const headers: HeadersInit = date === null ? {} : { date: new Date(date).toUTCString() };
    module.observeStoreClock(new Response(null, { headers }));
  }
  return module;
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(NOON);
});

afterEach(() => {
  vi.useRealTimers();
});

describe("the store server's clock", () => {
  it("is the device's own until an answer names a time", async () => {
    expect((await seen()).storeTime(NOON)).toBe(NOON);
    expect((await seen(null)).storeTime(NOON)).toBe(NOON);
  });

  it("is followed when the device is fast or slow", async () => {
    expect((await seen(NOON - 600_000)).storeTime(NOON)).toBe(NOON - 599_500);
    expect((await seen(NOON + 600_000)).storeTime(NOON)).toBe(NOON + 600_500);
  });

  it("does not move for a second's difference, and moves again for a corrected clock", async () => {
    expect((await seen(NOON - 1_000)).storeTime(NOON)).toBe(NOON);
    expect((await seen(NOON - 600_000, NOON - 601_000)).storeTime(NOON)).toBe(NOON - 599_500);
    expect((await seen(NOON - 600_000, NOON)).storeTime(NOON)).toBe(NOON + 500);
  });
});
