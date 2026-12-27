// `lib/region-errors.ts` (ADR-0335): a region's error state is counted per component id, and at most
// one request a minute carries the minute's counts, fire-and-forget, with nothing kept on failure.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

type Sent = { url: string; init: RequestInit };

async function fresh(answer: () => Promise<Response> = () => Promise.resolve(new Response(null, { status: 204 }))) {
  vi.resetModules();
  const sent: Sent[] = [];
  vi.stubGlobal("fetch", (url: string, init: RequestInit) => {
    sent.push({ url, init });
    return answer();
  });
  const errors = await import("../src/lib/region-errors");
  return { count: errors.countRegionError, sent };
}

const bodyOf = (sent: Sent) => JSON.parse(sent.init.body as string) as Record<string, unknown>;

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date("2026-12-27T03:00:00Z"));
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("a region's error state, told to the edge", () => {
  it("sends nothing while nothing fails, and one request carrying the minute's counts", async () => {
    const { count, sent } = await fresh();
    vi.advanceTimersByTime(120_000);
    expect(sent).toHaveLength(0);
    count("menu_buttons");
    count("menu_buttons");
    count("order_bill");
    vi.advanceTimersByTime(59_999);
    expect(sent).toHaveLength(0);
    vi.advanceTimersByTime(1);
    expect(sent).toHaveLength(1);
    const [only] = sent as [Sent];
    expect(only.url).toBe("/api/region_errors");
    expect(only.init).toMatchObject({ method: "POST", keepalive: true });
    expect(bodyOf(only)).toEqual({
      ui_version: "0.0.0",
      device_class: expect.stringMatching(/^DEVICE_CLASS_/) as unknown,
      window_start_time: "2026-12-27T03:02:00.000Z",
      reports: [
        { component_id: "menu_buttons", count: 2 },
        { component_id: "order_bill", count: 1 },
      ],
    });
  });

  it("starts a fresh minute after a send, so requests are at least a minute apart", async () => {
    const { count, sent } = await fresh();
    count("menu_buttons");
    vi.advanceTimersByTime(60_000);
    count("menu_buttons");
    vi.advanceTimersByTime(30_000);
    count("menu_buttons");
    expect(sent).toHaveLength(1);
    vi.advanceTimersByTime(30_000);
    expect(sent).toHaveLength(2);
    expect(bodyOf(sent[1] as Sent)["reports"]).toEqual([{ component_id: "menu_buttons", count: 2 }]);
  });

});

describe("the bounds on the till's side", () => {
  it("carries at most 16 regions and counts of at most 10,000", async () => {
    const { count, sent } = await fresh();
    for (let n = 0; n < 20; n += 1) {
      count(`region_${n}`);
    }
    for (let n = 0; n < 10_005; n += 1) {
      count("region_0");
    }
    vi.advanceTimersByTime(60_000);
    const reports = bodyOf(sent[0] as Sent)["reports"] as { component_id: string; count: number }[];
    expect(reports).toHaveLength(16);
    expect(reports[0]).toEqual({ component_id: "region_0", count: 10_000 });
  });

  it("drops the minute's counts when the edge refuses or cannot be reached, and never retries", async () => {
    const { count, sent } = await fresh(() => Promise.reject(new TypeError("offline")));
    count("menu_buttons");
    vi.advanceTimersByTime(60_000);
    await Promise.resolve();
    vi.advanceTimersByTime(600_000);
    expect(sent).toHaveLength(1);
    count("order_bill");
    vi.advanceTimersByTime(60_000);
    expect(bodyOf(sent[1] as Sent)["reports"]).toEqual([{ component_id: "order_bill", count: 1 }]);
  });
});
