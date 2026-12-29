// A node the cloud keeps a saved draft of (ADR-0331) is pending from that draft, and applies through
// the draft's own publish. The menu a copy chose is read only while the store names none of its own.

import { afterEach, describe, expect, it, vi } from "vitest";

import { type PendingApi, previewPair, publishPair } from "../src/lib/pending-calls";
import { clearCopiedMenus, copiedMenu, copyMenu, MAX_COPIED } from "../src/lib/copied-menu";

const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";

function api() {
  const previewDraft = vi.fn(async () => ({ unchanged: false, diff: { channels: { enabled: ["SALES_CHANNEL_DINE_IN"] } } }));
  const previewNode = vi.fn(async () => ({ unchanged: false, diff: { tender: {} } }));
  const publishConfigDraft = vi.fn(async () => ({}));
  const publishTender = vi.fn(async () => ({}));
  const fake = { previewDraft, previewNode, publishConfigDraft, publishTender } as unknown as PendingApi;
  return { fake, previewDraft, previewNode, publishConfigDraft, publishTender };
}

afterEach(() => clearCopiedMenus());

describe("a saved draft in the bar", () => {
  it("is previewed and applied from the cloud", async () => {
    const calls = api();
    expect(await previewPair(calls.fake, "01TENANT", "channels", STORE)).toEqual({
      unchanged: false,
      diff: { channels: { enabled: ["SALES_CHANNEL_DINE_IN"] } },
    });
    expect(calls.previewDraft).toHaveBeenCalledWith("01TENANT", STORE, "channels");
    await publishPair(calls.fake, "01TENANT", "channels", STORE);
    expect(calls.publishConfigDraft).toHaveBeenCalledWith("01TENANT", STORE, "channels");
  });

  it("leaves register settings to their own preview", async () => {
    const calls = api();
    const fake = { ...calls.fake, effectiveSettings: async () => [] } as unknown as PendingApi;
    await previewPair(fake, "01TENANT", "settings", STORE);
    expect(calls.previewDraft).not.toHaveBeenCalled();
  });
});

describe("a menu copied for a new store", () => {
  const MENU = "01MENUAAAAAAAAAAAAAAAAAAAA";
  function store(named?: string) {
    const previewNode = vi.fn(async () => ({ unchanged: false, diff: {} }));
    const publishMenu = vi.fn(async () => ({}));
    const configNodes = async () => ({ nodes: named === undefined ? [] : [{ node: "menu", menu_id: named }] });
    return { fake: { previewNode, publishMenu, configNodes } as unknown as PendingApi, previewNode, publishMenu };
  }

  it("is applied to a store that names none", async () => {
    copyMenu(STORE, MENU);
    const { fake, publishMenu } = store();
    expect((await previewPair(fake, "01TENANT", "menu", STORE)).unchanged).toBe(false);
    await publishPair(fake, "01TENANT", "menu", STORE);
    expect(publishMenu).toHaveBeenCalledWith("01TENANT", STORE, MENU);
  });

  it("never replaces the menu the store has been given since", async () => {
    copyMenu(STORE, MENU);
    const later = "01MENUBBBBBBBBBBBBBBBBBBBB";
    const { fake, previewNode } = store(later);
    await previewPair(fake, "01TENANT", "menu", STORE);
    expect(previewNode).toHaveBeenCalledWith("01TENANT", STORE, "menu", { menu_id: later });
  });

  it("is kept once per store, for a bounded number of them", () => {
    copyMenu(STORE, MENU);
    copyMenu(STORE, "later");
    expect(copiedMenu(STORE)).toBe("later");
    for (let at = 0; at < MAX_COPIED; at += 1) {
      copyMenu(`store-${at}`, MENU);
    }
    expect(copiedMenu(STORE)).toBeUndefined();
    expect(copiedMenu(`store-${MAX_COPIED - 1}`)).toBe(MENU);
  });
});
