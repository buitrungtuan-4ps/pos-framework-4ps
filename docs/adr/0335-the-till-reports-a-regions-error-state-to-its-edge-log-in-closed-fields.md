# ADR-0335 — The till reports a region's error state to its edge's log, in closed fields

**Status** Accepted 2026-12-27 under the owner's decision of 2026-12-27 · **Owner**
@maintainers-architecture · **Date** 2026-12-27 · Adds a route under
[ADR-0111](0111-a-second-origin-may-address-the-edge.md) · Relates to
[ADR-0117](0117-a-headless-store-keeps-a-log.md),
[ADR-0190](0190-a-screen-is-drawn-from-the-package.md),
[ADR-0320](0320-one-ui-standard-independent-regions-css-tokens-a-kit-grown-in-slices-and-gates.md),
[ADR-0333](0333-the-tills-entry-may-weigh-two-hundred-and-twelve-kilobytes-gzip-for-the-kit.md)

## Context

- Step 2.8 draws each of a screen's regions inside the kit's `Region` (`ui/src/kit/Region.tsx`,
  `ui/src/package/bounded-regions.tsx`): a region that throws shows its own error state with Try
  again, and the rest of the screen keeps working. Nobody learns that it happened. The cashier taps
  Try again and moves on; a broken release looks healthy until somebody phones.
- The edge already keeps a log (`crates/pos-edge/src/telemetry.rs`, ADR-0117). Where
  `POS_EDGE_LOG_FILE` is set (the Windows installers) the file holds **2 runs**, the current one and
  one previous one renamed aside at start-up, each capped at **8 MiB** (`RUN_BYTE_CAP`), so at most
  16 MiB. It is not a time period: a box restarted nightly keeps about 2 days, one never restarted
  keeps everything since its last start. On Linux journald is the sink, under the host's own limits;
  `deploy/` sets none. Nothing ships these lines to the cloud today.
- A `Region` is named by its package component id (`order_bill`, `menu_buttons`, …), from the
  catalogue `pos-proto` already holds (`docs/snapshots/components.txt`).

## Options considered

| | Option | Against it |
|---|---|---|
| A | **A small edge route; the edge writes a line to its existing log** | One more published route, never removable (ADR-0111) |
| B | Send it to the cloud as an event or heartbeat field | Touches `pos-proto` and the event schema; useless offline |
| C | Keep it in the till's `localStorage` | Lost with the device; nobody at the store can read it |
| D | Do nothing | A broken region stays invisible |

**A.**

## Decision

1. **One route: `POST /api/region_errors`.** A paired device's own errand (`RouteGate::NoPerson`),
   so it works before sign-in. It answers `204`, or `400` when the body breaks a rule below.
2. **Closed fields only.** `ui_version` (at most 32 characters of `[0-9A-Za-z.+-]`), `device_class`
   (a `DEVICE_CLASS_*` value), `window_start_time`, and `reports`: at most 16 of
   `{ component_id, count }`, where `component_id` must be in the release's component catalogue and
   `count` is 1 to 10,000. Body at most 2 KiB; unknown fields refused. **No** error text, stack,
   staff, table, bill, order or device identifier, and the edge does not log the caller's device id
   with it. It holds no personal data.
3. **Bounded on both sides.** The till counts per region and sends at most one request a minute,
   carrying the minute's counts. The edge sums into an in-memory map keyed by
   `(component_id, ui_version, device_class)`, at most 32 keys, and writes one `INFO` line per key a
   minute; a report past 32 keys adds to one overflow count written in the same minute.
4. **Fire-and-forget.** `fetch` with `keepalive`, no retry, no queue, nothing awaited by a tap or a
   render. Unreachable edge, refusal or timeout: the minute's counts are dropped. It works offline
   because the edge is on the store's network.
5. **No new store.** The line goes to the existing edge log and inherits its rotation (2 runs, 8 MiB
   each, above). It is read by whoever reads the store's log. Sending these counts to the cloud is a
   **separate, future decision**: it would touch `pos-proto`.
6. **No per-store switch.** The bounds are fixed safety limits, the data is non-personal, and no
   country's law needs it off.
7. **The till's part fits the entry ceiling** (ADR-0333's 217,088 B) without raising it. The code
   pull request regenerates `docs/snapshots/routes.txt` with its generator
   (`POS_UPDATE_SNAPSHOTS=1 cargo test -p pos-edge --test routes_snapshot`), adds the route to
   `ROUTE_PERMISSIONS`, regenerates `openapi-edge.json` and the till's types, and updates
   `docs/ui-ux.md`.

## Consequences accepted

- A published route stays forever (ADR-0111), so it carries only what step 2.8 needs: no generic
  "client log" shape that could grow free text.
- **Multi-country, nothing hardcoded:** region names come from the package catalogue, device classes
  from `pos-proto`; no list of its own, no words, no country branch.
- **Not configurable**, against ADR-0160's "a store runs differently by configuration": a switch would
  only let a store hide its own failures. A real need for one is a new record.
- **Performance:** one small request a minute at most, only while a region is failing; nothing on the
  tap path. The worst case, 33 lines of about 160 B a minute, takes about 26 hours to fill a run's
  8 MiB, after which the run's other diagnostics go to stdout only. The common case, one broken
  region, is about 230 kB a day.
- **UX:** nothing changes on screen; the operator still sees the region's error state and Try again.
- Counts from a till whose clock is wrong carry a wrong `window_start_time`; the edge's own line time
  is the one to trust.
- No `pos-proto`, event, permission, setting or retention change.
