// The reports redraw by themselves (ADR-0385 decisions 2 and 3): the first change at once, then no more often
// than the gap, only for the store in context, and every 30 seconds where there is no stream.

import { cleanup, render } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { CHAIN_GAP_MS, followReports, STORE_GAP_MS, WITHOUT_STREAM_MS } from "../src/lib/follow-reports";
import { selectStore, selectTenant } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01STOREAAAAAAAAAAAAAAAAAAA";

/** The browser's stream, as far as this uses it. */
class FakeStream {
  static open: FakeStream[] = [];
  static readonly CLOSED = 2;
  readyState = 1;
  onopen: (() => void) | null = null;
  onerror: (() => void) | null = null;
  private heard = new Map<string, (event: MessageEvent<string>) => void>();
  constructor(readonly url: string) {
    FakeStream.open.push(this);
  }
  addEventListener(name: string, heard: (event: MessageEvent<string>) => void) {
    this.heard.set(name, heard);
  }
  close() {
    this.readyState = FakeStream.CLOSED;
    FakeStream.open = FakeStream.open.filter((open) => open !== this);
  }
  says(...stores: string[]) {
    this.tell("changed", stores);
  }
  tell(name: string, stores: string[]) {
    this.heard.get(name)?.({ data: JSON.stringify({ store_ids: stores }) } as MessageEvent<string>);
  }
}

const stream = () => FakeStream.open[0]!;
const setHidden = (hidden: boolean) => {
  Object.defineProperty(document, "hidden", { configurable: true, value: hidden });
  document.dispatchEvent(new Event("visibilitychange"));
};

function follow(of: "store" | "chain", options?: { alsoTime?: boolean }) {
  const read = vi.fn(() => Promise.resolve());
  render(() => {
    followReports(of, read, options);
    return null;
  });
  return read;
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("EventSource", FakeStream);
  selectTenant(TENANT, "Chain (demo)");
  selectStore(STORE, "Bến Thành (demo)");
});
afterEach(() => {
  cleanup();
  selectStore("", "");
  vi.unstubAllGlobals();
  vi.useRealTimers();
  setHidden(false);
});

describe("following the reports", () => {
  it("reads at once, then at most once a gap, and the last change is never lost", async () => {
    const [store, chain] = [follow("store"), follow("chain")];
    expect(FakeStream.open).toHaveLength(1);
    expect(stream().url).toContain(TENANT);
    for (let i = 0; i < 5; i += 1) stream().says(STORE);
    expect([store.mock.calls.length, chain.mock.calls.length]).toEqual([1, 1]);
    await vi.advanceTimersByTimeAsync(STORE_GAP_MS + 1);
    expect([store.mock.calls.length, chain.mock.calls.length]).toEqual([2, 1]);
    await vi.advanceTimersByTimeAsync(CHAIN_GAP_MS);
    expect([store.mock.calls.length, chain.mock.calls.length]).toEqual([2, 2]);
  });

  it("hears another store for the chain and not for the store", () => {
    const [store, chain] = [follow("store"), follow("chain")];
    stream().says("01ANOTHERAAAAAAAAAAAAAAAAA");
    expect([store.mock.calls.length, chain.mock.calls.length]).toEqual([0, 1]);
    stream().says();
    expect(store).toHaveBeenCalledTimes(1);
  });

  it("reads figures for figures, and what shows the time for the time too", () => {
    const [figures, coverage] = [follow("chain"), follow("chain", { alsoTime: true })];
    stream().tell("reported", [STORE]);
    expect([figures.mock.calls.length, coverage.mock.calls.length]).toEqual([0, 1]);
    stream().says(STORE);
    expect(figures).toHaveBeenCalledTimes(1);
  });

  it("holds no stream while hidden, and one again when seen", () => {
    follow("store");
    setHidden(true);
    expect(FakeStream.open).toHaveLength(0);
    setHidden(false);
    expect(FakeStream.open).toHaveLength(1);
    cleanup();
    expect(FakeStream.open).toHaveLength(0);
  });

  it("reads every 30 seconds while the stream is refused, and tries it again", async () => {
    const read = follow("store");
    const refused = stream();
    refused.close();
    refused.onerror?.();
    expect(read).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(WITHOUT_STREAM_MS);
    expect(read).toHaveBeenCalledTimes(1);
    expect(FakeStream.open).toHaveLength(1);
    stream().onopen?.();
    await vi.advanceTimersByTimeAsync(3 * WITHOUT_STREAM_MS);
    expect(read).toHaveBeenCalledTimes(1);
  });
});
