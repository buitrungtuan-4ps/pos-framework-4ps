// The till's half of HTTPS on the store LAN (ADR-0281 decisions 3 and 5).
//
// The store server answers on two ports once its `store_lan_tls` node leaves `OFF`: the HTTP port the
// till has always used, and an HTTPS port whose certificate chains to the deployment's own store-LAN
// root. A device moves to `https://` (and so to `wss://`, which `liveSocketUrl` derives from the
// page's own scheme) once it trusts that root. This module decides when, and nothing here runs for a
// store whose node is `OFF`: the edge then answers the CA route with `mode: OFF` (an older store server
// does not serve it at all), and
// every caller below returns before it touches the page.
//
// # Why the move is a navigation, not a new base URL
//
// The till is served by the box it talks to. Under `REQUIRED` the HTTP port stops serving the app
// (decision 4), so a till that only pointed its API calls at HTTPS would still load its own code over
// HTTP, which is exactly the traffic A7 is about. The page itself moves to the HTTPS origin.
//
// # The token crosses once, in the fragment
//
// A browser keeps storage per origin, so the HTTPS page starts with no device token. A device that
// pairs after its store left `OFF` never needs one carried: the trust step comes before the code, and
// the code is redeemed on the HTTPS page. A device that paired over HTTP before the rollout carries
// its token across once, in the URL fragment of the one navigation: a fragment is never sent to a
// server, and the HTTPS page removes it from the address bar and its history entry before anything
// else runs. The token had already crossed the LAN in the clear on every call before the move, so
// carrying it adds no exposure; re-pairing every till of a store on the day it reaches `OFFERED` would
// cost a manager and a fresh code per device, which decision 3 does not ask for.

import { deviceToken, edgeBase, inShell, rememberPairing } from "../api/credentials";

/** The three values of the `store_lan_tls` node, as the edge names them on the wire. */
export type StoreLanTlsMode =
  | "STORE_LAN_TLS_MODE_UNSPECIFIED"
  | "STORE_LAN_TLS_MODE_OFF"
  | "STORE_LAN_TLS_MODE_OFFERED"
  | "STORE_LAN_TLS_MODE_REQUIRED";

/** What `GET /api/pair/ca?format=json` tells a device about its store's root and mode. */
export interface StoreTrust {
  mode: StoreLanTlsMode;
  /** The root's short fingerprint (8 groups of 4 hex digits): what the person compares by eye with the
   * POS Console's Devices screen. `null` until the store server holds the root. */
  fingerprint: string | null;
  /** The full SHA-256 of the root, colon-separated hex: for pinning and MDM, not for reading aloud. */
  fingerprint_sha256: string | null;
  /** The store server's HTTPS port, or `null` while there is no listener. */
  https_port: number | null;
}

/** What the till should do about HTTPS at this moment. */
export type TrustDecision =
  /** Nothing: the store is `OFF`, the page is already on HTTPS, or a shell owns the connection. */
  | { kind: "stay" }
  /** The root is trusted and HTTPS answers: go there. */
  | { kind: "move"; origin: string }
  /** HTTPS does not answer yet: show the trust step. `required` says HTTP is no fallback. */
  | { kind: "trust"; origin: string; required: boolean };

/** Whether a mode asks devices to move at all. An unknown or unspecified mode is `OFF`. */
export function httpsWanted(mode: StoreLanTlsMode | undefined): boolean {
  return mode === "STORE_LAN_TLS_MODE_OFFERED" || mode === "STORE_LAN_TLS_MODE_REQUIRED";
}

/** The HTTPS origin of the store server this page came from: same host, the HTTPS port. */
export function httpsOrigin(location: Pick<Location, "hostname">, port: number): string {
  const host = location.hostname.includes(":") ? `[${location.hostname}]` : location.hostname;
  return port === 443 ? `https://${host}` : `https://${host}:${port}`;
}

/**
 * The decision, from facts already gathered. Pure, so every branch is a unit test.
 *
 * - A page already on `https:`, a shell that set its own base or owns the connection (POS Desktop
 *   handles its own trust, ADR-0281 decision 3), or a store whose node is `OFF` or has no port: stay.
 * - HTTPS answers: move.
 * - HTTPS does not answer: the trust step, which under `OFFERED` may be skipped (HTTP keeps working)
 *   and under `REQUIRED` may not.
 */
export function decide(facts: {
  protocol: string;
  hostname: string;
  base: string;
  trust: StoreTrust | null;
  httpsAnswers: boolean;
}): TrustDecision {
  const { trust } = facts;
  if (facts.protocol === "https:" || facts.base !== "" || trust === null) {
    return { kind: "stay" };
  }
  if (!httpsWanted(trust.mode) || trust.https_port === null) {
    return { kind: "stay" };
  }
  const origin = httpsOrigin({ hostname: facts.hostname }, trust.https_port);
  if (facts.httpsAnswers) {
    return { kind: "move", origin };
  }
  return { kind: "trust", origin, required: trust.mode === "STORE_LAN_TLS_MODE_REQUIRED" };
}

/** Reads the store's trust facts. `null` for a store server older than the route (ADR-0281), or a failed read. */
export async function readStoreTrust(): Promise<StoreTrust | null> {
  try {
    const response = await fetch(`${edgeBase()}/api/pair/ca?format=json`, { cache: "no-store" });
    if (!response.ok) {
      return null;
    }
    const body = (await response.json()) as Partial<StoreTrust>;
    if (typeof body.mode !== "string") {
      return null;
    }
    return {
      mode: body.mode,
      fingerprint: body.fingerprint ?? null,
      fingerprint_sha256: body.fingerprint_sha256 ?? null,
      https_port: typeof body.https_port === "number" ? body.https_port : null,
    };
  } catch {
    return null;
  }
}

/** How long a probe may take. A LAN handshake is milliseconds; this only bounds a dead port. */
const PROBE_MS = 3000;

/**
 * Whether the HTTPS port answers with a certificate this device trusts.
 *
 * `no-cors` because the answer's body is not wanted, only whether the TLS handshake succeeded: an
 * untrusted certificate rejects the fetch, a trusted one resolves it (opaquely). The store server
 * adds this origin to the HTTP page's `connect-src` while the node is not `OFF`.
 */
export async function httpsAnswers(origin: string): Promise<boolean> {
  const abort = new AbortController();
  const timer = setTimeout(() => abort.abort(), PROBE_MS);
  try {
    await fetch(`${origin}/healthz`, { mode: "no-cors", cache: "no-store", signal: abort.signal });
    return true;
  } catch {
    return false;
  } finally {
    clearTimeout(timer);
  }
}

/** Gathers the facts and decides. One read and at most one probe, at boot or on the pairing screen. */
export async function storeTrustDecision(): Promise<{ decision: TrustDecision; trust: StoreTrust | null }> {
  // A native shell that owns the connection reads as a shell with its own base: it decides HTTPS.
  const facts = {
    protocol: window.location.protocol,
    hostname: window.location.hostname,
    base: inShell() ? "shell" : edgeBase(),
  };
  const trust = facts.base === "" && facts.protocol !== "https:" ? await readStoreTrust() : null;
  const first = decide({ ...facts, trust, httpsAnswers: false });
  if (first.kind === "stay") {
    return { decision: first, trust };
  }
  const answers = await httpsAnswers(first.origin);
  return { decision: decide({ ...facts, trust, httpsAnswers: answers }), trust };
}

/** The fragment key that carries a token across, once. */
const HANDOVER = "handover";

/**
 * The URL to move to: the same path and query on the HTTPS origin, carrying this device's token in
 * the fragment when it has one (see the module header).
 */
export function moveUrl(origin: string, path: string, search: string, token: string | null): string {
  const fragment = token === null ? "" : `#${HANDOVER}=${encodeURIComponent(token)}`;
  return `${origin}${path}${search}${fragment}`;
}

/** Moves this page to HTTPS. */
export function moveTo(origin: string): void {
  window.location.replace(moveUrl(origin, window.location.pathname, window.location.search, deviceToken()));
}

/**
 * On the HTTPS page, before anything else: keep a token carried in the fragment, then remove the
 * fragment from the address and the history entry. A token is taken only on an HTTPS page with no
 * token of its own, so a crafted link cannot replace a device's pairing.
 */
export function takeHandover(location: Pick<Location, "protocol" | "hash" | "pathname" | "search">): void {
  if (!location.hash.startsWith(`#${HANDOVER}=`)) {
    return;
  }
  const token = decodeURIComponent(location.hash.slice(HANDOVER.length + 2));
  if (location.protocol === "https:" && token !== "" && deviceToken() === null && edgeBase() === "") {
    rememberPairing("", token);
  }
  window.history.replaceState(null, "", `${location.pathname}${location.search}`);
}

/** Where a device downloads the root: DER for Android's installer, or an Apple configuration profile. */
export function rootDownloadUrl(format: "der" | "mobileconfig"): string {
  return `/api/pair/ca?format=${format}`;
}
