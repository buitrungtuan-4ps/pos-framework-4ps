// The live link connects at once when the device pairs (`api/live.ts`, `reconnectNow`).
//
// Before it, the link waited out the backoff its refusals while unpaired had grown to five seconds.
// A debug edge that signs in quickly let a till seat a table inside that wait, the resync read that
// followed could not say how many guests sat at a table with nothing ordered yet, and the till never
// asked the count its flow requires (replay "a required guest count is asked with no Skip, …", CI
// run 51268888963). The browser half is that replay; this pins the timer half deterministically.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { CredentialStore } from "../src/api/credentials";

/** A WebSocket that records every socket made and lets the test refuse or open each one. */
class FakeSocket {
  static made: FakeSocket[] = [];
  readonly listeners = new Map<string, ((event: unknown) => void)[]>();
  constructor(readonly url: string) {
    FakeSocket.made.push(this);
  }
  addEventListener(type: string, listener: (event: unknown) => void): void {
    this.listeners.set(type, [...(this.listeners.get(type) ?? []), listener]);
  }
  emit(type: string, event: unknown = {}): void {
    for (const listener of this.listeners.get(type) ?? []) listener(event);
  }
  close(): void {
    this.emit("close");
  }
}

/** A fresh link over an in-memory credential store, as the app wires the two. */
async function fresh() {
  vi.resetModules();
  const held = new Map<string, string>();
  const store: CredentialStore = {
    read: (key) => held.get(key) ?? null,
    write: (key, value) => void held.set(key, value),
    clear: (key) => void held.delete(key),
  };
  const credentials = await import("../src/api/credentials");
  credentials.installCredentials(store);
  const { LiveLink } = await import("../src/api/live");
  const link = new LiveLink({
    onEvent: () => {},
    onResync: () => Promise.resolve(),
    onConfigApplied: () => {},
    onStatus: () => {},
  });
  credentials.whenPaired(() => link.reconnectNow());
  return { credentials, link };
}

/** The edge refuses the newest socket, as it refuses an unpaired device. */
function refuseNewest(): void {
  FakeSocket.made.at(-1)?.emit("error");
}

describe("a link that is waiting out its backoff", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    FakeSocket.made = [];
    vi.stubGlobal("WebSocket", FakeSocket);
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("connects the moment the device pairs, not when the wait ends", async () => {
    const { credentials, link } = await fresh();
    link.start();
    // Refused four times while unpaired: 0.5 s, 1 s, 2 s, 4 s, and now waiting 5 s.
    refuseNewest();
    for (const wait of [500, 1_000, 2_000, 4_000]) {
      vi.advanceTimersByTime(wait);
      refuseNewest();
    }
    expect(FakeSocket.made).toHaveLength(5);

    credentials.rememberPairing("", "token-1");
    expect(FakeSocket.made, "pairing opened a socket at once").toHaveLength(6);

    // The wait it replaced does not open a second one.
    vi.advanceTimersByTime(5_000);
    expect(FakeSocket.made).toHaveLength(6);
    link.stop();
  });

  it("leaves a socket that is already open or opening alone", async () => {
    const { credentials, link } = await fresh();
    link.start();
    FakeSocket.made[0]?.emit("open");
    credentials.rememberPairing("", "token-1");
    expect(FakeSocket.made).toHaveLength(1);
    link.stop();
  });

  it("does not open one once the link is stopped", async () => {
    const { credentials, link } = await fresh();
    link.start();
    refuseNewest();
    link.stop();
    credentials.rememberPairing("", "token-1");
    expect(FakeSocket.made).toHaveLength(1);
  });
});
