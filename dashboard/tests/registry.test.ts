// The chain's stores are read once and shared, and never kept past the moment they may be wrong.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Store } from "../src/api/schemas";
import { chainStores, forgetStores } from "../src/lib/registry";
import { setAuthed } from "../src/state/session";

const listStores = vi.fn<(tenant: string) => Promise<Store[]>>();
const api = { listStores };
const named = (name: string) => [{ store_id: name, name } as Store];

beforeEach(() => {
  vi.useFakeTimers();
  listStores.mockImplementation((tenant) => Promise.resolve(named(`${tenant}-${listStores.mock.calls.length}`)));
});
afterEach(() => {
  vi.useRealTimers();
  vi.clearAllMocks();
});

describe("the chain's stores", () => {
  it("are one read for everybody who asks at once, and for a minute after", async () => {
    const [header, bar, screen] = await Promise.all([chainStores(api, "a"), chainStores(api, "a"), chainStores(api, "a")]);
    expect(bar).toBe(header);
    expect(screen).toBe(header);
    vi.advanceTimersByTime(59_000);
    await chainStores(api, "a");
    expect(listStores).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(2_000);
    expect(await chainStores(api, "a")).toEqual(named("a-2"));
  });

  it("are read again once a store was written, and for another chain", async () => {
    await chainStores(api, "a");
    forgetStores();
    expect(await chainStores(api, "a")).toEqual(named("a-2"));
    expect(await chainStores(api, "b")).toEqual(named("b-3"));
  });

  it("are not kept when the read failed, and a late failure does not drop a newer list", async () => {
    let fail: (reason: Error) => void = () => undefined;
    listStores.mockImplementationOnce(() => new Promise((_, reject) => (fail = reject)));
    const first = chainStores(api, "a");
    forgetStores();
    const second = await chainStores(api, "a");
    fail(new Error("offline"));
    await expect(first).rejects.toThrow("offline");
    expect(await chainStores(api, "a")).toBe(second);

    forgetStores();
    listStores.mockRejectedValueOnce(new Error("offline"));
    await expect(chainStores(api, "a")).rejects.toThrow("offline");
    await expect(chainStores(api, "a")).resolves.toBeTruthy();
  });

  it("go with the session, so the next person's are asked for", async () => {
    const first = await chainStores(api, "a");
    setAuthed(false);
    expect(await chainStores(api, "a")).not.toBe(first);
  });
});
