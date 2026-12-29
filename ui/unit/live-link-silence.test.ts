// A live link that dies without closing (`api/live.ts`, ADR-0365): nothing tells the page, so ten
// seconds in which not even a heartbeat arrived do.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { LiveLink, type LinkStatus, SILENCE_LIMIT_MS } from "../src/api/live";

/** A socket on a path that may be dead: closing it brings no `close` event. */
class DeadableSocket {
  static made: DeadableSocket[] = [];
  readonly listeners = new Map<string, ((event: unknown) => void)[]>();
  closed = false;
  constructor(readonly url: string) {
    DeadableSocket.made.push(this);
  }
  addEventListener(type: string, listener: (event: unknown) => void): void {
    this.listeners.set(type, [...(this.listeners.get(type) ?? []), listener]);
  }
  emit(type: string, event: unknown = {}): void {
    for (const listener of this.listeners.get(type) ?? []) listener(event);
  }
  says(message: object): void {
    this.emit("message", { data: JSON.stringify(message) });
  }
  close(): void {
    this.closed = true;
  }
}

const made = () => DeadableSocket.made;
const newest = () => DeadableSocket.made.at(-1)!;
const fired = (sequence: number) => ({ type: "event", event_type: "e", payload: null, stream_id: "S", sequence });

let status: LinkStatus[] = [];
let events = 0;
let resyncs = 0;
let link: LiveLink;

beforeEach(() => {
  vi.useFakeTimers();
  // The longest wait before a retry: no random part taken off it.
  vi.spyOn(Math, "random").mockReturnValue(0);
  vi.stubGlobal("WebSocket", DeadableSocket);
  DeadableSocket.made = [];
  status = [];
  events = 0;
  resyncs = 0;
  link = new LiveLink({
    onEvent: () => (events += 1),
    onResync: () => {
      resyncs += 1;
      return Promise.resolve();
    },
    onConfigApplied: () => {},
    onStatus: (now) => status.push(now),
  });
  link.start();
});
afterEach(() => {
  link.stop();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe("a live link", () => {
  it("that brings nothing for ten seconds is closed and made again from where it was", () => {
    const first = newest();
    first.emit("open");
    first.says(fired(7));
    vi.advanceTimersByTime(SILENCE_LIMIT_MS - 1);
    expect(first.closed).toBe(false);
    vi.advanceTimersByTime(1);
    expect(first.closed).toBe(true);
    expect(status.at(-1)).toBe("closed");
    vi.advanceTimersByTime(500);
    expect(made()).toHaveLength(2);
    expect(newest().url).toContain("stream_id=S&after_sequence=7");
  });

  it("stays while heartbeats arrive, and one moves no position and applies nothing", () => {
    const first = newest();
    first.emit("open");
    first.says(fired(7));
    for (let beat = 0; beat < 12; beat += 1) {
      vi.advanceTimersByTime(5_000);
      first.says({ type: "heartbeat" });
    }
    expect(made()).toHaveLength(1);
    first.says(fired(8));
    expect({ events, resyncs }, "8 follows 7: the heartbeats left no gap").toEqual({ events: 2, resyncs: 0 });
  });

  it("at full rush is never taken for dead, though no heartbeat gets a turn", () => {
    newest().emit("open");
    for (let sequence = 1; sequence <= 600; sequence += 1) {
      vi.advanceTimersByTime(100);
      newest().says(fired(sequence));
    }
    expect(made()).toHaveLength(1);
    expect(events).toBe(600);
  });

  it("given up is not heard again, whatever it still brings or when it closes at last", () => {
    const first = newest();
    first.emit("open");
    vi.advanceTimersByTime(SILENCE_LIMIT_MS + 500);
    expect(made()).toHaveLength(2);
    newest().emit("open");
    first.says(fired(9));
    first.emit("close");
    expect(events).toBe(0);
    expect(status.at(-1)).toBe("open");
    expect(made()).toHaveLength(2);
  });

  it("gives an attempt to connect the same ten seconds", () => {
    vi.advanceTimersByTime(SILENCE_LIMIT_MS);
    expect(made()[0]!.closed).toBe(true);
    vi.advanceTimersByTime(500);
    expect(made()).toHaveLength(2);
  });

  it("comes back after a restart of the store server, which closes it, and not in step with the others", () => {
    vi.spyOn(Math, "random").mockReturnValue(0.5);
    newest().emit("open");
    newest().emit("close");
    vi.advanceTimersByTime(374);
    expect(made()).toHaveLength(1);
    vi.advanceTimersByTime(1);
    expect(made()).toHaveLength(2);
  });

  it("is looked at as the tablet wakes, once, and is not made again and again", () => {
    newest().emit("open");
    // Asleep: the clock went on and no timer fired.
    vi.setSystemTime(Date.now() + 60_000);
    document.dispatchEvent(new Event("visibilitychange"));
    expect(made()[0]!.closed).toBe(true);
    vi.advanceTimersByTime(500);
    expect(made()).toHaveLength(2);
    newest().emit("open");
    document.dispatchEvent(new Event("visibilitychange"));
    window.dispatchEvent(new Event("online"));
    vi.advanceTimersByTime(SILENCE_LIMIT_MS - 1);
    expect(made()).toHaveLength(2);
  });

  it("waiting out its back-off connects at once when the device is back on a network", () => {
    newest().emit("close");
    window.dispatchEvent(new Event("online"));
    expect(made()).toHaveLength(2);
    vi.advanceTimersByTime(5_000);
    expect(made()).toHaveLength(2);
  });
});
