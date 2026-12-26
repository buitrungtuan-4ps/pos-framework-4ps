// A node the cloud keeps a saved draft of (ADR-0331) is pending from that draft while memory holds no
// body for it, and applies through the draft's own publish. A body memory holds still wins.

import { afterEach, describe, expect, it, vi } from "vitest";

import { type PendingApi, previewPair, publishPair } from "../src/lib/pending-calls";
import { clearStaged, stage } from "../src/lib/staged";

const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";

function api() {
  const previewDraft = vi.fn(async () => ({ unchanged: false, diff: { channels: { enabled: ["SALES_CHANNEL_DINE_IN"] } } }));
  const previewNode = vi.fn(async () => ({ unchanged: false, diff: { tender: {} } }));
  const publishConfigDraft = vi.fn(async () => ({}));
  const publishTender = vi.fn(async () => ({}));
  const fake = { previewDraft, previewNode, publishConfigDraft, publishTender } as unknown as PendingApi;
  return { fake, previewDraft, previewNode, publishConfigDraft, publishTender };
}

afterEach(() => clearStaged());

describe("a saved draft in the bar", () => {
  it("is previewed and applied from the cloud while memory holds nothing", async () => {
    const calls = api();
    expect(await previewPair(calls.fake, "01TENANT", "channels", STORE)).toEqual({
      unchanged: false,
      diff: { channels: { enabled: ["SALES_CHANNEL_DINE_IN"] } },
    });
    expect(calls.previewDraft).toHaveBeenCalledWith("01TENANT", STORE, "channels");
    await publishPair(calls.fake, "01TENANT", "channels", STORE);
    expect(calls.publishConfigDraft).toHaveBeenCalledWith("01TENANT", STORE, "channels");
  });

  it("gives way to a body memory holds, which applies through the node's own route", async () => {
    const calls = api();
    stage({ node: "tender", storeId: STORE, args: { accepted: ["TENDER_CASH"] } });
    await previewPair(calls.fake, "01TENANT", "tender", STORE);
    expect(calls.previewNode).toHaveBeenCalledWith("01TENANT", STORE, "tender", { accepted: ["TENDER_CASH"] });
    expect(calls.previewDraft).not.toHaveBeenCalled();
    await publishPair(calls.fake, "01TENANT", "tender", STORE);
    expect(calls.publishTender).toHaveBeenCalledWith("01TENANT", STORE, ["TENDER_CASH"]);
    expect(calls.publishConfigDraft).not.toHaveBeenCalled();
  });

  it("leaves register settings to their own preview", async () => {
    const calls = api();
    const fake = { ...calls.fake, effectiveSettings: async () => [] } as unknown as PendingApi;
    await previewPair(fake, "01TENANT", "settings", STORE);
    expect(calls.previewDraft).not.toHaveBeenCalled();
  });
});
