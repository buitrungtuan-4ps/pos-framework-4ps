# Capacity and reliability

**Status** Accepted · **Owner** @maintainers-cloud · **Last reviewed** 2026-08-21

Sizing numbers, load limits, and what happens when things break.

**How to read these numbers:** they are **design estimates** on the target hardware (4 cores, 24 GB RAM, local NVMe), covering compute, disk, and pipeline scheduling. **Network latency is excluded** — it is additive and depends on where the cloud sits. The pilot measures reality and these tables get updated.

---

## 1. Store resources (per store, 200 bills/day)

| Metric | Value |
|---|---|
| `pos_edge` memory | 200–400 MB |
| CPU | under 1% average, under 5% at peak |
| Disk | 150–300 MB (90-day retention, ADR-0145) + ~20 MB menu images + WAL |
| SQLite writes | 1–3 per second at peak (ceiling above 10,000/s) |
| LAN clients | 3–30, WebSocket fan-out under 50 ms |
| QR ordering load | **none** — guests hit the cloud; the store only receives the resulting order |

**The edge's hot paths have budgets, and `just bench` measures them.** At 30,000 settled orders of history with 40 tables open, in a release build: `GET /api/orders/live` p95 under 20 ms, adding a line p95 under 5 ms, and adding a line while another device reads the live orders in a loop p95 under 10 ms (`crates/pos-edge/tests/perf_budget.rs`, ignored by `just test` because a timing assertion in a debug build measures the runner; the nightly workflow runs them in a release build every night, over the in-memory store and over SQLite). Measured on a 4-vCPU container over SQLite: 1.05 ms, 0.42 ms and 0.84 ms. Before the projection indexed its orders the same run gave ~65 ms for the read and ~61 ms for the contended add — the store got slower with every order it had ever sold. **Retention bounds the log** ([ADR-0145](adr/0145-the-edge-keeps-events-until-synced-and-n-days-old.md)): once an hour the edge deletes events that are synced, older than the store's retention (90 days unless the cloud sets another figure) and needed by nothing still open. A store offline for months keeps everything until it syncs. SQLite reuses the freed pages, so the file stops growing rather than shrinking. **Memory holds the last days, not the log:** the same hourly sweep drops from memory each order that ended more than two days ago, with its lines, bills and receipts, and the start-up replay drops them day by day as it goes. An order still owing, a bill in a shift still open, one waiting for its e-invoice and one HQ was asked to correct stay, and so does the last order of each table.

**The till's taps have a budget, and `just perf-gate` holds it** ([ADR-0208](adr/0208-a-tap-is-measured-to-its-frame-ready-and-gated-per-pull-request.md)). For every act the till's harness measures (asking a free table's guest count and seating it with the count, adding a line, changing a quantity, the switches between the floor and an order, opening the move list and moving a table, and on the pay screen a cash note key and a tip key on a 30-line bill open for a split by item, each on a terminal and on a phone, the two layouts `pay_layout` draws, [ADR-0337](adr/0337-the-pay-screens-panes-scroll-on-their-own-under-a-pinned-amount-drawn-by-a-pay-layout-component.md) decision 4), from the tap's `pointerdown` to the frame that answers it being ready to paint, the wait for the display left out: the gate fails an act whose p50 is over 10 ms, or that has under 100 samples, at a 2× CPU throttle, against a release edge and a production till (`ui/perf/gate.mjs` over `ui/perf/tap-to-paint.spec.mjs`). Each act's p95 and its missed frames are printed and recorded, not enforced; ADR-0197's 10 ms at p95 stays the target, and phase 9 tightens the gate towards it on a reference NUC. A failing act is measured once more, and the gate fails only for one that fails both runs. 2× stands in for a store PC until then; the nightly run also records 4×, which is not enforced. The reload keeps ADR-0173's 300 ms, enforced nightly.

**What a device downloads before its first screen has a budget too** ([ADR-0320](adr/0320-one-ui-standard-independent-regions-css-tokens-a-kit-grown-in-slices-and-gates.md) decision 9). Boot weight is not on the tap path, so the tap gate never sees it grow. After `pnpm build`, `pnpm budget` gzips (level 9) the script and stylesheets each front end's `dist/index.html` loads before anything else, and CI fails a pull request over the ceiling: the till's entry at 159,852 bytes (157,804 on 2026-12-28 plus 2,048, the reset [ADR-0333](adr/0333-the-tills-entry-may-weigh-two-hundred-and-twelve-kilobytes-gzip-for-the-kit.md) set for the end of phase 3, after phase 6 moved every catalogue but `en` and the rare screens into lazy chunks; it was 217,088 while the kit was adopted; not room for a new dependency or an eagerly imported screen, and a new language is its own chunk; the rules WebAssembly keeps its own 400 kB ceiling, ADR-0202), the console's at 77,501 (74,521 on 2026-12-25 plus 4%, with no catalogue in it: each language is a filled chunk fetched when wanted, `docs/languages.md`). The guest page is held where it is served, in `crates/pos-cloud/src/qr_http/page.rs` (ADR-0324 decision 2): its own files (shell, scripts, styles, the shared money formatter) together within 18.5 kB gzip, 18,944 bytes, a ceiling that only falls ([ADR-0332](adr/0332-the-guest-pages-own-files-may-weigh-eighteen-and-a-half-kilobytes-gzip-for-hydration.md); `the_page_stays_within_its_gzip_ceiling`), and each language's strings on their own ceiling of 1,187 bytes, the largest catalogue (`ja.json`, 1,141) plus 4% (`each_languages_strings_stay_within_their_budget`). Each ceiling sits beside its figure in `ui/scripts/bundle-budget.mjs` or `dashboard/scripts/bundle-budget.mjs` and only ratchets down: a pull request that makes a build smaller lowers it, and one that raises it says why beside it. The guest's menu answer gets its ceiling from the 96-dish fixture when step 5.1 measures it. **The till's fonts have a ceiling per script** in the same script ([ADR-0341](adr/0341-the-till-draws-in-noto-sans-served-by-its-edge.md) decision 5), in bytes on disk, since a `woff2` is already compressed: Latin (latin and latin-ext, 203,780 bytes) within 200 KiB, Vietnamese (14,456) within 15 KiB, Cyrillic (90,760) within 89 KiB, Greek (21,776) within 22 KiB, and all of them (330,772) within 324 KiB. A font file that belongs to no listed script fails, so a CJK face cannot add megabytes to every store's binary unnoticed. Fonts are not entry: a face is fetched after first paint, and only when its `unicode-range` is painted (35,820 bytes for an English till, 50,276 for a Vietnamese one, once per release).

**A sale's commit reuses compiled statements.** The single writer thread keeps the statements every sale runs — reading the chain head, inserting the event and its outbox row — and the outbox read, its acknowledgement and the event read, in its connection's statement cache, so SQLite parses and plans each once per connection rather than once per event (`crates/adapters/store-sqlite/src/writer.rs`). Measured over 12 interleaved runs of 5,000 sale-shaped commits of four events each, in a release build on a shared 4-vCPU container: median CPU 1.43 s before and 1.27 s after (−12%), median per-commit p50 235 µs before and 196 µs after (−17%). The gain is CPU on the store PC; the till never waits on it, because its writes leave after the frame (ADR-0208).

**A store's file has 8 KiB pages.** An event row is just over the ~1,000 bytes a 4 KiB page keeps locally for the `WITHOUT ROWID` log, so at 4 KiB nearly every event would take a page of its own, about 4.7 KB of disk; at 8 KiB it takes about 1.2 KB. The retention figure in the table above assumes the latter.

## 2. Cloud resources at three scales (QR ordering included)

| | **A** 300 stores · 200 bills · 30% QR | **B** 1,000 stores · 500 bills · 50% QR | **C** 400 small stores · 80 bills · 20% QR |
|---|---|---|---|
| Events per day | 480k | 4M | 256k |
| Peak ingest | 27/s (bursts 60–80) | 222/s (bursts 500–700) | 25/s |
| QR sessions per day | 9k | 250k | 6k |
| Concurrent QR sessions (peak) | ~150 | ~4,200 | ~100 |
| Peak HTTP requests | ~40/s | ~200/s | ~30/s |
| CPU | under 10% | 30–50% | under 5% |
| Memory | 9–10 GB | 12–16 GB | 8–9 GB |
| **Disk per day** | 290 MB → 9 GB/month | **2.4 GB → 72 GB/month** | 160 MB |
| **Bandwidth per day** | 9–15 GB | **~250 GB (7.5 TB/month)** | 6–10 GB |
| Verdict | Target VPS is heavily over-provisioned | Needs 500 GB–1 TB of disk **and** a check on the transfer allowance | Infrastructure idles |

The tenant/brand/store *shape* is irrelevant to the machine; only the totals matter. Two exceptions: dashboard concurrency scales with the number of tenants, and configuration fan-out scales with the number of stores. Neither is significant at these scales.

**Sizing formulas**

```
PostgreSQL disk  GB/month ≈ bills_per_day × 0.15 ÷ 1000
Peak ingest      events/s ≈ bills_per_day ÷ 1260        (ceiling 2,000–5,000/s)
Mobile data      MB/day per store ≈ bills_per_day × 0.003 + 2–5
Backup storage   GB ≈ stores × 0.03–0.08
```

**Which size to give a cell.** `CELL_SIZE` names a file in `deploy/sizes/` that sets what PostgreSQL and `pos_cloud` may take on one box; the others keep the limits in `deploy/compose.yml`. On Kubernetes, put the same figures in `k8s/pos-cloud.yaml`, where they are `resources`, the `postgres` arguments and the `pgdata` claim.

| Size | For | Box | PostgreSQL | `pos_cloud` | Database disk, 12 months kept |
|---|---|---|---|---|---|
| `small` (default) | A few dozen stores, a pilot | 2 GB of memory | 512 MB, 1 CPU, 128 MB `shared_buffers` | 384 MB, 1 CPU | 20 GB |
| `a` | Scenario A, and C | 4 cores, 8 GB | 4 GB, 2 CPU, 1 GB | 1 GB, 2 CPU | 110 GB |
| `b` | Scenario B | 4 cores, 16 GB or more, local NVMe | 10 GB, 3 CPU, 2.5 GB | 2 GB, 2 CPU | 870 GB |

The figures follow from the table above and are starting points: no live cell of size `a` or `b` has been measured. The disk is each scenario's gigabytes a month for a year; events leave it sooner where a retention policy archives them ([ADR-0308](adr/0308-events-stay-hot-for-a-configured-time-then-a-month-is-archived.md)). PostgreSQL ends a container that passes its memory limit, so raise the limit before `shared_buffers`. One box is still one failure for the database, the bus and the object store; stores keep selling through it (§5).

## 3. Latency

| Path | Cost |
|---|---|
| Touch → persisted → visible on other store devices | **1–4 ms** |
| Store event → cloud dashboard | 5–25 ms compute; 60–300 ms including pipeline scheduling |
| QR order submitted → cloud processed | 5–15 ms |
| QR order → kitchen display | 0.5–2 s |
| QR menu load (server side) | 2–10 ms |
| Webhook: event → HTTP request leaves the cloud | +100–300 ms after ingest |
| API read (rollup) | under 10 ms |
| Configuration change → applied in store | under 1 s |

At peak, latency does not change — every tier stays far below the point where queues form.

## 4. Stress tests

| Test | Result |
|---|---|
| Ingest burst of 700 events/s (scenario B peak) | ~30% of the PostgreSQL write ceiling; NVMe `fsync` is the deciding factor |
| 200 stores offline for a full day, then reconnecting | 800k events drained in ~9 minutes, ~1 GB buffered — inside the configured stream limits |
| A tenant's webhook endpoint dead for 24 hours, then recovering | Its cursor falls behind; drain is rate-capped; no memory growth anywhere |
| QR adoption spiking to 80% for one hour | ~2.7 order submissions/s, ~2,400 concurrent sessions — compute is negligible, bandwidth scales linearly |
| 1,000 stores receiving a new configuration version | Saved one store after another, 5.5 ms each ([§11](#11-configuration-polls-and-publishes-at-fleet-scale-measured)). Each save ends the order request its store holds open, and the store pulls after a random wait of up to 300 ms ([ADR-0376](adr/0376-the-configuration-wake-travels-on-the-order-request-a-store-holds-open.md)). Where a cell runs several nodes, a store held by another node is told within 5 s |
| OTA ring of 500 stores downloading a 50 MB artifact | 25 GB total — must be batched, which the ring mechanism already does |

**Cloud ingest, measured (not modelled).** The cloud's `EventStore::append` writes a whole batch in one statement: the rows go in as parallel arrays, unnested in batch order, so a batch costs a fixed handful of database round trips instead of four per event (`store-postgres`, `store.rs`). The edge sends what a command wrote about 200 ms after its commit and at most once a second, so a batch carries what a store sold in that time: about 4 events per store at a fleet peak of 3,500 events/s over 1,000 stores. These figures were taken with batches of 17, when it sent every 5 s. The setup: a local PostgreSQL 16 with `fsync` and synchronous commit on, the 16-connection pool, envelopes captured from the template-by-country matrix (about 760 bytes each), and batches of 16 spread over 1,000 store ids, on a 4-vCPU container. With the container otherwise quiet, the old one-row-at-a-time loop reached about 9,600 events/s with nothing pacing it, at about 230 ms of PostgreSQL CPU and 60 ms of cloud-process CPU per 1,000 events. One statement a batch reaches about 34,000 events/s, at about 85 ms and 13 ms. Paced at 3,500 events/s, batch p99 falls from 44 ms to 32 ms. With the container shared and CPU-starved (load average about 30), the old loop could not hold 3,500 events/s: it managed 2,200, at p99 227 ms. One statement a batch held 3,500 at p99 61 ms and 7,000 at p99 59 ms. A batch of one event costs the same either way. Those runs wrote about 2.5 KB of WAL and 2.1 KB of table and index per event, of which about 1 KB was an `event_outbox` copy that nothing read. The cloud no longer writes it ([ADR-0307](adr/0307-the-cloud-keeps-no-outbox.md)): in a bulk load of 200,000 synthetic 695-byte envelopes, the outbox copy was 890 of 1,892 bytes of table and index per event (47%) and 950 of 2,124 bytes of WAL (45%). Network latency between the cloud and its database is not in these figures; it adds about five round trips per batch, where the old loop added four per event.

## 5. Failure and recovery matrix

| Failure | Blast radius | Detection | Fallback | Recovery | Data loss |
|---|---|---|---|---|---|
| Store server hardware dies | That store stops selling | Staff immediately; heartbeat in 30–60 s | — | Replace machine + activation code: **5–10 min** | ≤ WAL RPO (seconds); synced events already safe |
| Power loss mid-transaction | One store | On restart | UPS if fitted | Seconds (SQLite WAL recovery) | Only the uncommitted transaction |
| Store disk full | One store | `store_disk_low` alert ([ADR-0284](adr/0284-a-store-reports-its-free-disk-and-the-cloud-alerts-before-it-fills.md)): the heartbeat carries the database volume's free and total bytes, a warning below `alert_store_disk_free_percent` (10) or `alert_store_disk_free_mib` (2048), critical below half of either; the Fleet screen's **Disk** column shows it | — | Minutes | None |
| Store network down | Store **keeps selling**; marketplaces see "busy"; **QR ordering stops** | Heartbeat | Staff take orders directly | Automatic on reconnect | None |
| A store's events reach the cloud out of order (a gap re-pushed, a clock set back) | None: every reader of the log takes events in the order they arrive | `events_arrived_late` alert ([ADR-0349](adr/0349-a-reader-of-the-log-pages-by-where-the-event-was-stored.md)), a warning with the count, for 24 hours after the last one | — | Automatic; check the store's clock and its connection | None |
| A cloud node dies, where the cell runs two or more ([§10](#10-more-than-one-cloud-node)) | Its HTTP requests fail over at the load balancer; its background jobs pause | Task health; the log of the node that takes over | Other nodes serve | Another node takes each job over within about 25 s, or 65 s if the node died silently | None |
| **Cloud VPS down** | Dashboards, QR, webhooks, ingest stop — **every store keeps selling** | External ping / user report | Stores are autonomous | One command on a new server ([runbook](deploy-runbook.md#after-the-server-is-lost)); a small database took 7 s to recover in the test, and getting the server takes longer | At most a few minutes with continuous backup set up ([ADR-0388](adr/0388-the-cloud-recovers-to-minutes-and-grows-by-adding-a-server.md)); without it everything since the last dump, up to a day |
| PostgreSQL corruption | All cloud data | Integrity checks | Stores autonomous | Restore, **or replay from the edges** (the replay command is not built yet) | Recoverable within each store's retention, 90 days by default (ADR-0145) |
| JetStream stream full | Sync halts; events wait in store outboxes | Queue-depth alert | — | Minutes | None |
| Bad OTA release | At most one ring | Self-test + canary | Automatic rollback, kill switch | Minutes | None — the database is copied before migration |
| Printer or display failure | One station | Print queue + red badge | Backup printer or the screen | Immediate | None |
| Payment terminal offline | Card payments handled manually | Staff | Cash or QR; bill parked for reconciliation | Immediate | None |
| E-invoicing provider down | Invoices queue | Queue depth | Issue offline against pre-allocated numbers | Provider-dependent | None |
| QR order abuse | One store's kitchen | Staff see an odd order | **Staff confirmation before firing** | Immediate | None |
| TLS certificate expiry | HTTPS and QR stop | Monitoring | — | Caddy auto-renews | None |
| Edge clock drift or tampering | Timestamps, shift boundaries | SNTP drift alarm past 2 s, within 15 min: the edge log and the till's Devices screen. Not yet the cloud or the audit log | The OS's own time sync; the edge measures and never corrects | When the OS clock is put right | None; a sale already filed under the wrong day stays there |

**The one property worth memorising:** no failure in this table stops a store from selling, except that store's own hardware — and that is a 5–10 minute swap. A cloud outage costs administration and QR ordering, never revenue.

## 6. Findings from the QR-ordering load review

| # | Finding | Action |
|---|---|---|
| 1 | **Bandwidth became a constraint for the first time.** QR ordering makes the cloud serve menu images to guests; scenario B reaches ~7.5 TB/month, above some VPS transfer allowances. | Thumbnails ≤30 KB, lazy loading, `Cache-Control: immutable` on hashed URLs; if needed, serve **images only** from a CDN — legally clean because menu images contain no personal data, unlike everything else. |
| 2 | **The cloud is now customer-visible.** Before QR, a cloud outage was invisible outside the office. | State the degradation openly: the guest page says "please ask a staff member", staff remain the primary path, and no end-customer SLA is promised for QR. |
| 3 | Cloud RPO depended on backup cadence (up to 24 hours). | **Closed** by [ADR-0388](adr/0388-the-cloud-recovers-to-minutes-and-grows-by-adding-a-server.md) once `deploy/recovery/install.sh` has run: the WAL leaves the server each minute and a base backup each day. Until it has, the console alerts. |
| 4 | **The cloud can be rebuilt from the stores**, because each edge keeps its synced events for its retention, 90 days by default (ADR-0145). | Add an internal "reset cursor and replay from ULID" command. Cloud data loss inside that window becomes recoverable at almost no cost — the data is already there. |
| 5 | A printed static QR code can be photographed and used from outside the venue. | **Staff confirmation on by default**, per-table rate limits, orders accepted only during opening hours and only while the store is online. |
| 6 | Online payment for QR would pull in a large new scope. | v1 pays at the counter; payment gateways become a sixth adapter group later. |
| 7 | QR needs a second image size. | The image pipeline produces a ≤30 KB thumbnail and a ≤150 KB detail image. |

## 7. Feasibility verdict

- **Scenarios A and C** run comfortably on a single target VPS with every tier below 10% utilisation.
- **Scenario B** (1,000 busy stores) is feasible on one VPS for CPU and memory, but requires 500 GB–1 TB of disk and a check on the bandwidth allowance. These are the only two linear walls, and both are predictable from the formulas in §2.
- **QR ordering** is architecturally cheap — it reuses the existing `OrderIn` port — but it changes the system's character by placing the cloud in front of customers. That is a conscious trade-off, not a design flaw.
- **The first bottleneck under growth is disk `fsync`**, which is why local NVMe is a hard requirement for the cloud host.

## 8. The executable model (`pos-simulator`, P12)

The numbers above began as design estimates. As of P12 they are also **executable and self-checking**: `crates/pos-simulator` encodes the §2 scenarios as data and the sizing formulas as pure integer functions, so a formula that drifts from a table fails a test rather than rotting quietly. `just simulate` prints the envelope and the reconciliation report; the assertions live in the crate's tests.

What the model reproduces from the formulas, checked against the tables: **events/day** exactly (recovering the table's own implied 8 events per bill), **PostgreSQL storage** within 5% (the model gives scenario B 75 GB/month where §2 rounds to 72), **daily bandwidth** inside each published range (QR sessions × ~1 MB of menu imagery — scenario B's ~250 GB/day wall), and the §2 `÷1260` peak-ingest formula shown to be a conservative ceiling every scenario's stated peak sits under. The §4 behavioural stress tests are modelled too: the offline drain reproduces "200 stores → 800k events" and shows the ~9-minute drain is feasible within the ingest ceiling; the webhook backpressure shows a dead endpoint's cursor lag grows while its in-memory footprint stays one batch; the nightly reconciliation is the missing-id set difference; and the OTA ring rollout runs over the real `pos_core::ota::decide_rollout`.

**One standing discrepancy, filed for the pilot.** The model derives scenario A at ~18,000 QR sessions/day (bills × QR-share), where the §2 table states **9,000** — scenarios B and C both agree with the share. It is left as published and pinned by `pos-simulator`'s reconciliation report rather than silently changed, because whether A's QR share is of *bills* or of *guests*, or 9,000 is a transcription of 18,000, is a question the pilot settles.

**What is deliberately not modelled here.** The real sustained soak — 222 events/s against a live PostgreSQL with NVMe `fsync` the deciding factor, run for hours without leaking — needs the target hardware and wall-clock time, so it is an operations/pilot exercise (like the WAL-on-Windows spike and the hardware matrix), not something the deterministic model measures. `pos-simulator` is the harness that soak plugs into; the throughput figure itself is confirmed at the pilot.

## 9. The rollup projector at fleet scale (measured)

Every `projector_interval_secs` (30 s), the projector visits every active store, `[projector] concurrency` of them at a time (default 8). Since [ADR-0305](adr/0305-the-rollup-is-kept-in-rows-by-day-and-by-bill-and-projected-concurrently.md) a store's rollup is kept in rows: a head with the cursor in its own column, a row per business day, and a row per settled bill and per order a later event may correct. A pass reads the cursor column, then the events after it; a store with nothing new costs those two reads. Otherwise it loads the head, the kept rows its new events name and the days they touch, folds, and writes back only what changed, with the cursor, in one transaction.

Measured against PostgreSQL 16 for one store selling 500 bills a day (synthetic full-service data, one void in fifty bills), debug build, loopback:

| Trading days | One blob (before): idle pass | One blob: pass with one new bill, WAL written | Rows: idle pass | Rows: pass with one new bill, WAL written |
|---|---|---|---|---|
| 1 | 30 ms | 89 ms, 25 KB | 14 ms | 24 ms, 3.6 KB |
| 10 | 207 ms | 506 ms, 197 KB | 6 ms | 11 ms, 4.3 KB |
| 30 | 390 ms | 1,000 ms, 300 KB | 3 ms | 20 ms, 3.6 KB |

The blob was 7.5 MB at day 30 and grew every day. The head stays a few kilobytes (2.5 KB at day 30) and a day row about 2 KB, whatever the store's age. Kept rows average about 650 bytes a bill and 360 bytes an order; they are not loaded unless an event names them.

Settled bills and orders are kept `[projector] kept_days` business days (default 7) from the store's newest day, then deleted after a pass that folded events; at 500 bills a day that is about 8,000 rows a store. The same store's 30 days pruned to 7 went from 28 MB to 7 MB of kept rows.

A whole fleet, measured the same way: 1,000 stores, each with 30 day rows and one day of kept rows (about a million kept rows in all), events in PostgreSQL, on a shared 4-core machine at load average 13–16, so the figures are pessimistic:

| Fleet pass, 1,000 stores | Concurrency 1 | Concurrency 8 | Concurrency 32 |
|---|---|---|---|
| Nothing new anywhere | 0.6–2.3 s | 0.6 s | 0.6–0.9 s |
| One new bill (18 events) at every store | 17.1 s | 7.0 s | 6.6 s |

Both fit inside the 30 s interval. The one-blob projector, from the single-store figures above, would have taken about 390 s for the idle pass and about 1,000 s for the busy one at day 30, and both grew with every trading day. Concurrency overlaps database round trips on one task; above about 8 the folds' own CPU, on that one task, is what remains, and the database pool (16 connections) caps it.

### What a live, checked report costs

Measured on the same shared machine ([ADR-0385](adr/0385-a-report-is-live-says-up-to-when-it-is-complete-and-is-checked-against-the-log.md)), PostgreSQL 16, 1,000 stores with 90 trading days each and 80 dishes a day:

| What | How often | Time of one |
|---|---|---|
| Asking which stores have events to count | 4 a second a cell | 0.5 ms |
| Reading every store's cursor for the open consoles | 4 a second a node, while one is open | 0.2 ms |
| How complete a chain's report is | At most once in 5 s an open chain screen | 1 ms |
| The chain's stores compared, newest 90 days | At most once in 5 s an open chain screen, when a figure moved | 40 ms (713 ms before the day's three figures were kept in its index) |
| A closed day worked out again from its events and compared, 4,000 events a day | Once a day a store | 0.18 s in a release build |

From the moment a store's batch is posted to the cloud until the open store page shows its figure: 0.35 s in the middle of 150 sales, 0.52 s for 95 in a hundred and 0.86 s for the slowest. That is with 1,000 stores and 55 sales a second beside, in a debug build on the same machine, with the cloud, its database, the browser and the load all on it. A quarter of a second of it at most is the wait for the next question.

So 20 open chain screens cost the database about 0.17 of one core while the chain sells, and next to nothing while it does not: a store in contact moves only the time it has reported up to, and no figure is read again for that. The checks of 1,000 stores take about 3 minutes of one core a day.

## 10. More than one cloud node

A cell may run more than one `pos_cloud` node over its one PostgreSQL ([ADR-0309](adr/0309-the-clouds-background-jobs-run-on-one-node-under-a-postgresql-lease.md)). Every node serves HTTP. The background jobs that must not run twice each run on **one node at a time**, the one that holds the job's lease: a PostgreSQL session advisory lock (`pos_cloud.job/<name>`) on a connection each node keeps outside its pool.

| Runs on one node at a time (leased) | Runs on every node |
|---|---|
| `ingest_cursor` (with `[nats]`), `rollup_projector`, `retention`, `operational_retention`, `order_expiry`, `people_retention`, `archive_retention` (with archives), `event_archive` (unless `[event_archive]` turns off both halves), `webhook_dispatcher`, `alert_evaluator`, `scheduled_publish`, `people_republish`, `einvoice_submitter`, `key_reseal` (with keys) | the package catch-up worker (this node's requests), the metrics heartbeat, the cell-directory reload |

A new periodic job goes in one of these two columns in the pull request that adds it.

**How it behaves.** `cloud.toml`'s optional `[job_lease]` sets `heartbeat_secs` (5) and `lease_secs` (20, at least twice the heartbeat; a shorter one refuses the boot). Every heartbeat a node runs one statement on its lease connection and asks for the leases it does not hold. A node that wins a lease starts the job **one lease later**, and a node that has not proven its connection for a whole lease, or whose connection fails, stops every job it runs. PostgreSQL ends a lease connection that stays quiet for twice the lease (`idle_session_timeout`, set on that connection), so a holder that lost the database has always stopped before another node can win. The log says `this node now runs the job` and `this node stopped running the job`, each with the job's name; task health is one table, so any node's health route answers for every job.

| Event | Jobs stop for | Why |
|---|---|---|
| A node crashes or is killed | about one lease plus a heartbeat (≈ 25 s) | its socket closes, PostgreSQL frees its leases at once, another node wins at its next heartbeat and waits one lease |
| A node or its network dies silently | at most three leases plus a heartbeat (≈ 65 s) | the server ends the quiet session at two leases, then the winner waits one |
| A node shuts down cleanly (SIGINT) | as for a crash | it stops its jobs and closes its lease connection |
| A single node boots | one lease (≈ 20 s) before the jobs start | the same wait, for a lease nobody held |

Selling never waits on any of these: stores trade without the cloud.

**Boot.** The migrations and QR ordering's one switch run under a blocking session lock (`pos_cloud.boot`), so nodes started together migrate one after the other.

**Limits that stay per node.** The admin sign-in throttle, the `/sync` and orders throttles, the per-API-key limit ([ADR-0293](adr/0293-each-api-key-has-its-own-rate-limit-under-its-tenants.md) option D), the QR scan limiter and the gateway's circuit breakers are counted in each node's memory, so *N* nodes allow up to *N* times each figure. The relay wake ([ADR-0062](adr/0062-the-relay-wake.md)) is in-process too: a waiter on another node than the writer falls back to its timer, slower but never wrong. Each is its own decision before a cell runs several nodes at load.

**What the connection needs.** The lease connection must reach PostgreSQL directly, or through a pooler in session mode; a transaction-mode pooler would hand a lock to whichever client used the connection next. The cell ships no pooler. Each node holds one extra connection.

**Measured.** Two `pos-cloud` binaries started at the same moment over one PostgreSQL 16 (`crates/pos-cloud/tests/boot.rs`, `[job_lease]` 1 s / 2 s) boot without racing on the migration, run each of the default jobs exactly once between them, and when the leading process is killed with `SIGKILL` the other runs every job within the test's 30-second limit. The lease rules themselves (no two copies at once when a session is ended or goes silent) are tested against an in-memory server in `crates/pos-cloud/src/job_lease/tests.rs` and against PostgreSQL in `crates/pos-cloud/tests/job_lease_store_postgres.rs` and `crates/adapters/store-postgres/tests/integration/job_leases.rs`.

## 11. Configuration polls and publishes at fleet scale (measured)

A store does not wait for its poll. The order request it holds open says which configuration version it was last told of, and a save on the node that holds the request ends it at once; the store then pulls after a random wait of up to 300 ms, so that a publish to a whole fleet does not bring every store back together ([ADR-0376](adr/0376-the-configuration-wake-travels-on-the-order-request-a-store-holds-open.md)). A store is told at most once a second. A request held by another node than the one that saved finds the change at its next look, within 5 s, and a store whose order request fails keeps the poll. Each held request reads the tree's head beside the order queue every 5 s, about 200 one-row reads a second for 1,000 stores. A store's heartbeat says which it is, `config_wake`, with the 95th-percentile and longest time from hearing of a version to applying it over its latest 128, and the console's fleet view shows both.

Every store polls `GET /sync/stores/{id}/config` every 30 s with the version it holds, which is about 33 polls a second for 1,000 stores. The cloud reads only the tree's head and answers *up to date* without reading a document; a store that is behind reads the current version, and a publish reads the current version and writes one version row ([ADR-0306](adr/0306-config-history-lives-in-its-own-table-and-an-up-to-date-poll-reads-only-the-head.md)). Each store keeps its newest `config_history.versions_kept` versions (default 100).

One price changed on a menu of 300 dishes with four channels and three languages is 73 kB to each store, compressed by the proxy, where a dropped delta and the whole behind it were 1,383 kB ([ADR-0387](adr/0387-a-changed-configuration-travels-whole-and-compressed.md)). A change to the whole chain reaches 1,000 stores over about 5 s and costs the proxy about 4.4 s of processor time (4 cores, made-up data).

Measured end to end through the `ConfigTreeStore` (SQL, decode and the decision what to send, a delta at the time), single-threaded, release build, PostgreSQL 16 on loopback, with menu-shaped documents of about 31 KB (about 2.3 KB each once PostgreSQL compresses them; real menus compress less), on a shared 4-vCPU box under load. Before is the layout where the row held every version:

| Versions a store has published | Up-to-date poll, before | Up-to-date poll, after | Poll one version behind, before | Poll one version behind, after |
|---|---|---|---|---|
| 20 | 6.0 ms | 0.35 ms | 5.2 ms | 2.9 ms |
| 100 | 28 ms | 0.30 ms | 24 ms | 2.7 ms |
| 500 | 172 ms | 0.32 ms | 140 ms | 2.7 ms |

A publish to 1,000 stores holding 20 versions each (load, compose, conditional save, one after another) took 18.5 s before (17.9 ms a store) and 5.6 s after (5.5 ms a store). The up-to-date poll no longer depends on how much a store has published; the liveness write each poll also makes is unchanged and not included.
