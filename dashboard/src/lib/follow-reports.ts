// Following the reports as the cloud counts them (ADR-0385 decisions 2 and 3).
//
// The cloud says which stores changed, and no figure: what a screen shows it reads again through the
// route it has. A tab holds one connection for all that follows on it, closes it while it is hidden, and
// reads when it is seen again. Where there is no connection, everything is read every 30 seconds.
//
// How often one thing is read is bounded here and not by the cloud: at once for the first change, then a
// store's figures at most once a second and a chain's at most once in five.

import { createEffect, onCleanup } from "solid-js";

import { storeId, tenantId } from "../state/session";

/** The least time between two reads of one store's figures, and of a chain's. */
export const STORE_GAP_MS = 1_000;
export const CHAIN_GAP_MS = 5_000;
/** How often everything is read while there is no connection, and how often one is tried. */
export const WITHOUT_STREAM_MS = 30_000;

/**
 * What changed: the stores' figures, or only the time up to which they have reported, which every store in
 * contact moves once a minute.
 */
export type ReportChange = "figures" | "time";

/** The stores that changed, by id in upper case; none named means that any may have. */
type Changed = (stores: readonly string[], what: ReportChange) => void;

type Stream = { readonly followers: Set<Changed>; close: () => void };

const streams = new Map<string, Stream>();

function openStream(tenant: string): Stream {
  const followers = new Set<Changed>();
  const say = (stores: readonly string[], what: ReportChange) =>
    followers.forEach((follower) => follower(stores, what));
  let source: EventSource | null = null;
  let timer: ReturnType<typeof setInterval> | undefined;

  const withoutStream = (on: boolean) => {
    clearInterval(timer);
    timer = on
      ? setInterval(() => {
          say([], "figures");
          if (source === null) connect();
        }, WITHOUT_STREAM_MS)
      : undefined;
  };
  const connect = () => {
    if (typeof EventSource === "undefined") return withoutStream(true);
    source = new EventSource(`/admin/reports/live?tenant_id=${encodeURIComponent(tenant)}`);
    source.onopen = () => withoutStream(false);
    const hear = (name: string, what: ReportChange) =>
      source?.addEventListener(name, (event) => say(storesOf((event as MessageEvent<string>).data), what));
    hear("changed", "figures");
    hear("reported", "time");
    source.onerror = () => {
      // The browser opens an ended stream again by itself. A refused one it gives up on, and so it is
      // tried again with the next read.
      if (source?.readyState === EventSource.CLOSED) source = null;
      if (timer === undefined) withoutStream(true);
    };
  };
  const disconnect = () => {
    withoutStream(false);
    source?.close();
    source = null;
  };
  // The first event of a new stream asks for a read of everything, which is what coming back needs.
  const onVisibility = () => (document.hidden ? disconnect() : connect());
  document.addEventListener("visibilitychange", onVisibility);
  if (!document.hidden) connect();
  return {
    followers,
    close: () => {
      document.removeEventListener("visibilitychange", onVisibility);
      disconnect();
    },
  };
}

function storesOf(data: string): readonly string[] {
  try {
    const read = JSON.parse(data) as { store_ids?: unknown };
    return Array.isArray(read.store_ids) ? read.store_ids.map((id) => String(id).toUpperCase()) : [];
  } catch {
    return [];
  }
}

function follow(tenant: string, changed: Changed): () => void {
  const stream = streams.get(tenant) ?? openStream(tenant);
  streams.set(tenant, stream);
  stream.followers.add(changed);
  return () => {
    stream.followers.delete(changed);
    if (stream.followers.size === 0) {
      stream.close();
      streams.delete(tenant);
    }
  };
}

/** Runs `read` now, and again after `gapMs` if it was asked for in between, never two at a time. */
export function atMostEvery(gapMs: number, read: () => Promise<unknown>): { ask: () => void; stop: () => void } {
  let resting = false;
  let asked = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const ask = () => {
    if (resting) {
      asked = true;
      return;
    }
    resting = true;
    asked = false;
    void read()
      .catch(() => undefined)
      .finally(() => {
        timer = setTimeout(() => {
          resting = false;
          if (asked) ask();
        }, gapMs);
      });
  };
  return { ask, stop: () => clearTimeout(timer) };
}

/**
 * Reads again when the reports of the store in context change, or of any of the chain's: `read` is what the
 * screen would call by hand. What shows only figures is not read again for the time alone.
 */
export function followReports(
  of: "store" | "chain",
  read: () => Promise<unknown>,
  { alsoTime = false }: { alsoTime?: boolean } = {},
): void {
  createEffect(() => {
    const [tenant, store] = [tenantId(), storeId()];
    if (!tenant || (of === "store" && !store)) return;
    const { ask, stop } = atMostEvery(of === "store" ? STORE_GAP_MS : CHAIN_GAP_MS, read);
    const leave = follow(tenant, (stores, what) => {
      if (what === "time" && !alsoTime) return;
      if (of === "chain" || stores.length === 0 || stores.includes(store.toUpperCase())) ask();
    });
    onCleanup(() => {
      leave();
      stop();
    });
  });
}
