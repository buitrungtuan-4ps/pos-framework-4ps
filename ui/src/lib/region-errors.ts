// A region's error state, counted and told to the edge's log (ADR-0335). When a kit `Region` shows
// its error state (`../package/bounded-regions.tsx`), this counts it under the region's component
// id. The first count of a quiet spell starts a minute; at its end one request carries the minute's
// counts to `POST /api/region_errors`, so a till sends at most one a minute, and none while nothing
// fails.
//
// Fire-and-forget: one `keepalive` fetch, never awaited by a tap or a render, no retry and no
// queue. An unreachable edge, a refusal or a timeout drops the minute's counts. The body carries
// closed fields only: the release, the device class, the minute's start and at most 16 component
// ids with their counts. Nothing about the error, the person, the table or the device.

import { deviceToken, edgeBase } from "../api/credentials";
import { MINIMUM_EDGE_VERSION } from "../api/edgeVersion";
import type { EdgeUrlFor } from "../api/paths";
import type { RegionErrorReport } from "../api/schemas";
import { deviceClass } from "./device-class";

const MINUTE_MS = 60_000;
/** The most regions one request carries, and the largest count, as the edge takes them. */
const REPORTS_MAX = 16;
const COUNT_MAX = 10_000;
const PATH: EdgeUrlFor<"POST"> = "/api/region_errors";

let counts = new Map<string, number>();
let windowStart = 0;
let pending = false;

/** Counts one showing of `componentId`'s error state. */
export function countRegionError(componentId: string): void {
  if (!pending) {
    pending = true;
    windowStart = Date.now();
    setTimeout(send, MINUTE_MS);
  }
  const count = counts.get(componentId);
  if (count !== undefined || counts.size < REPORTS_MAX) {
    counts.set(componentId, Math.min((count ?? 0) + 1, COUNT_MAX));
  }
}

function send(): void {
  const body: RegionErrorReport = {
    ui_version: MINIMUM_EDGE_VERSION,
    device_class: deviceClass(),
    window_start_time: new Date(windowStart).toISOString(),
    reports: [...counts].map(([component_id, count]) => ({ component_id, count })),
  };
  counts = new Map();
  pending = false;
  const headers: Record<string, string> = { "content-type": "application/json" };
  const token = deviceToken();
  if (token !== null) {
    headers["authorization"] = `Bearer ${token}`;
  }
  // Not awaited, and a failure is dropped, as a refusal is.
  fetch(edgeBase() + PATH, { method: "POST", keepalive: true, headers, body: JSON.stringify(body) }).catch(() => undefined);
}
