// The previews priced by POS Cloud as the operator types (#1650): sent once the typing pauses, an
// older answer never painting over a newer draft, a refused draft shown as its refusal.

import { createRoot, createSignal } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { ApiError } from "../src/api/client";
import type { DraftsQuoteView, QuoteDraftsRequest } from "../src/api/quote";
import { setLocale } from "../src/i18n";
import { createDraftQuote } from "../src/lib/draft-quote";

const request = (menu_id: string) => ({ tenant_id: "T", store_id: "S", menu_id, menu_item_ids: ["A"] }) as QuoteDraftsRequest;
const answer = (channel: string) => ({ sales_channel: channel, items: [] }) as unknown as DraftsQuoteView;

describe("a draft priced as it is typed", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    setLocale("en");
  });
  afterEach(() => vi.useRealTimers());

  it("is sent once the typing pauses, with the latest draft only", async () => {
    const send = vi.fn((body: QuoteDraftsRequest) => Promise.resolve(answer(body.menu_id)));
    const { quote, setBody, dispose } = createRoot((dispose) => {
      const [body, setBody] = createSignal<QuoteDraftsRequest | null>(request("M1"));
      return { quote: createDraftQuote(body, send, 300), setBody, dispose };
    });
    expect(quote.pricing()).toBe(true);
    vi.advanceTimersByTime(100);
    setBody(request("M2"));
    vi.advanceTimersByTime(299);
    expect(send).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    await vi.runAllTimersAsync();
    expect(send).toHaveBeenCalledTimes(1);
    expect(send.mock.calls[0]?.[0].menu_id).toBe("M2");
    expect(quote.view()?.sales_channel).toBe("M2");
    expect(quote.pricing()).toBe(false);
    dispose();
  });

  it("drops an answer to an older draft than the one on screen", async () => {
    let release: (view: DraftsQuoteView) => void = () => {};
    const send = vi
      .fn<(body: QuoteDraftsRequest) => Promise<DraftsQuoteView>>()
      .mockImplementationOnce(() => new Promise((resolve) => (release = resolve)))
      .mockImplementationOnce(() => Promise.resolve(answer("new")));
    await createRoot(async (dispose) => {
      const [body, setBody] = createSignal<QuoteDraftsRequest | null>(request("M1"));
      const quote = createDraftQuote(body, send, 10);
      await vi.advanceTimersByTimeAsync(10);
      setBody(request("M2"));
      await vi.advanceTimersByTimeAsync(10);
      release(answer("old"));
      await vi.runAllTimersAsync();
      expect(quote.view()?.sales_channel).toBe("new");
      dispose();
    });
  });

  it("shows a refused draft as its refusal, and clears for no draft", async () => {
    const send = vi.fn(() =>
      Promise.reject(new ApiError(422, "min_select 3 is above max_select 1", "UNPROCESSABLE", [{ field: "assignments[0].min_select", reason: "OUT_OF_RANGE" }])),
    );
    await createRoot(async (dispose) => {
      const [body, setBody] = createSignal<QuoteDraftsRequest | null>(request("M1"));
      const quote = createDraftQuote(body, send, 10);
      await vi.runAllTimersAsync();
      expect(quote.error()).toContain("min_select 3 is above max_select 1");
      setBody(null);
      expect(quote.error()).toBeNull();
      expect(quote.view()).toBeNull();
      dispose();
    });
  });
});
