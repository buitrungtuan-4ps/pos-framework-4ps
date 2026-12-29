// `lib/store-lan-tls.ts` (ADR-0281 decisions 3 and 5): when the till moves to HTTPS, when it shows the
// trust step, and that the token crosses once and only into an HTTPS page that has none.

import { describe, expect, it, vi } from "vitest";

import type { CredentialStore } from "../src/api/credentials";
import type { StoreTrust } from "../src/lib/store-lan-tls";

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
  const tls = await import("../src/lib/store-lan-tls");
  return { credentials, tls, held };
}

const trust = (mode: string, https_port: number | null = 8443): StoreTrust => ({
  mode,
  root_pem: null,
  fingerprint: "3F2A 9C01 77B0 0D1E 5A6C 2B90 11FE 4C3D",
  fingerprint_sha256: "3F:2A",
  https_port,
});
const onHttp = { protocol: "http:", hostname: "192.168.1.20", base: "" };

describe("the decision", () => {
  it("changes nothing for a store that is OFF, unspecified, or does not serve the route", async () => {
    const { tls } = await fresh();
    for (const facts of [trust("STORE_LAN_TLS_MODE_OFF"), trust("STORE_LAN_TLS_MODE_UNSPECIFIED"), null]) {
      expect(tls.decide({ ...onHttp, trust: facts, httpsAnswers: true })).toEqual({ kind: "stay" });
    }
  });

  it("stays on a page already on HTTPS, in a shell with its own base, or with no HTTPS port", async () => {
    const { tls } = await fresh();
    const offered = trust("STORE_LAN_TLS_MODE_OFFERED");
    expect(tls.decide({ ...onHttp, protocol: "https:", trust: offered, httpsAnswers: true }).kind).toBe("stay");
    expect(tls.decide({ ...onHttp, base: "http://edge:8080", trust: offered, httpsAnswers: true }).kind).toBe("stay");
    expect(tls.decide({ ...onHttp, trust: trust("STORE_LAN_TLS_MODE_OFFERED", null), httpsAnswers: true }).kind).toBe(
      "stay",
    );
  });

  it("moves when HTTPS answers, under OFFERED and REQUIRED alike", async () => {
    const { tls } = await fresh();
    for (const mode of ["STORE_LAN_TLS_MODE_OFFERED", "STORE_LAN_TLS_MODE_REQUIRED"]) {
      expect(tls.decide({ ...onHttp, trust: trust(mode), httpsAnswers: true })).toEqual({
        kind: "move",
        origin: "https://192.168.1.20:8443",
      });
    }
  });

  it("shows the trust step when HTTPS does not answer, and only REQUIRED takes HTTP away", async () => {
    const { tls } = await fresh();
    expect(tls.decide({ ...onHttp, trust: trust("STORE_LAN_TLS_MODE_OFFERED"), httpsAnswers: false })).toEqual({
      kind: "trust",
      origin: "https://192.168.1.20:8443",
      required: false,
    });
    expect(tls.decide({ ...onHttp, trust: trust("STORE_LAN_TLS_MODE_REQUIRED"), httpsAnswers: false })).toMatchObject({
      required: true,
    });
  });

  it("brackets an IPv6 host and leaves the default port out", async () => {
    const { tls } = await fresh();
    expect(tls.httpsOrigin({ hostname: "fd00::20" }, 8443)).toBe("https://[fd00::20]:8443");
    expect(tls.httpsOrigin({ hostname: "till.local" }, 443)).toBe("https://till.local");
  });
});

describe("the token crosses once", () => {
  it("carries the token in the fragment, and nothing when there is none", async () => {
    const { tls } = await fresh();
    expect(tls.moveUrl("https://h:8443", "/floor", "?x=1", "a b")).toBe("https://h:8443/floor?x=1#handover=a%20b");
    expect(tls.moveUrl("https://h:8443", "/pair", "?code=123456", null)).toBe("https://h:8443/pair?code=123456");
  });

  it("is kept on an HTTPS page with no token, and the fragment is removed", async () => {
    const { tls, credentials } = await fresh();
    const replace = vi.spyOn(window.history, "replaceState");
    tls.takeHandover({ protocol: "https:", hash: "#handover=a%20b", pathname: "/floor", search: "" });
    expect(credentials.deviceToken()).toBe("a b");
    expect(replace).toHaveBeenCalledWith(null, "", "/floor");
  });

  it("never replaces a token the page already holds, and never lands on HTTP", async () => {
    const { tls, credentials } = await fresh();
    credentials.rememberPairing("", "mine");
    tls.takeHandover({ protocol: "https:", hash: "#handover=theirs", pathname: "/", search: "" });
    expect(credentials.deviceToken()).toBe("mine");

    const second = await fresh();
    second.tls.takeHandover({ protocol: "http:", hash: "#handover=t", pathname: "/", search: "" });
    expect(second.credentials.deviceToken()).toBeNull();
  });
});

describe("a shell that owns the connection", () => {
  it("is never moved, and its page reads nothing", async () => {
    const { tls, held } = await fresh();
    held.set("pos-edge.shell", "pos-station");
    const fetch = vi.spyOn(globalThis, "fetch");
    expect((await tls.storeTrustDecision()).decision).toEqual({ kind: "stay" });
    expect(fetch).not.toHaveBeenCalled();
  });
});

describe("reading the store", () => {
  it("reads the JSON variant, and treats a missing route or a failed read as no route", async () => {
    const { tls } = await fresh();
    const fetch = vi.spyOn(globalThis, "fetch");
    fetch.mockResolvedValueOnce(new Response(JSON.stringify(trust("STORE_LAN_TLS_MODE_OFFERED")), { status: 200 }));
    expect(await tls.readStoreTrust()).toEqual(trust("STORE_LAN_TLS_MODE_OFFERED"));
    expect(fetch).toHaveBeenCalledWith("/api/pair/ca?format=json", {
      cache: "no-store",
      signal: expect.any(AbortSignal),
    });
    fetch.mockResolvedValueOnce(new Response("", { status: 404 }));
    expect(await tls.readStoreTrust()).toBeNull();
    fetch.mockRejectedValueOnce(new TypeError("offline"));
    expect(await tls.readStoreTrust()).toBeNull();
  });

  it("probes HTTPS: a refused handshake is untrusted", async () => {
    const { tls } = await fresh();
    const fetch = vi.spyOn(globalThis, "fetch");
    fetch.mockResolvedValueOnce(new Response(null, { status: 200 }));
    expect(await tls.httpsAnswers("https://h:8443")).toBe(true);
    fetch.mockRejectedValueOnce(new TypeError("certificate"));
    expect(await tls.httpsAnswers("https://h:8443")).toBe(false);
  });
});
