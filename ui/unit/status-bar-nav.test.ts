// The bar's destinations (ux-store #20): "Pair" is a once-per-device job, so a paired device does
// not offer it. A device with no token still reaches the pairing screen, from sign-in and from here.

import { afterEach, describe, expect, it } from "vitest";

import { installCredentials } from "../src/api/credentials";
import { navDestinations } from "../src/components/StatusBar";

function withToken(token: string | null) {
  const held = new Map<string, string>();
  installCredentials({
    read: (key) => (key === "pos-edge.device-token" && token !== null ? token : (held.get(key) ?? null)),
    write: (key, value) => void held.set(key, value),
    clear: (key) => void held.delete(key),
  });
}

describe("the bar's destinations", () => {
  afterEach(() => withToken(null));

  it("leave out pairing on a paired device", () => {
    withToken("fake-device-token");
    expect(navDestinations().map((item) => item.href)).not.toContain("/pair");
  });

  it("offer pairing to a device that is not paired", () => {
    withToken(null);
    expect(navDestinations().map((item) => item.href)).toContain("/pair");
  });
});
