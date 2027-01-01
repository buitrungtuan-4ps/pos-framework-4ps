# ADR-0310 — The event bus's port opens only when the deployer opts in

**Status** Superseded by
[ADR-0363](0363-events-reach-the-cloud-over-https-only-and-a-cell-runs-no-bus.md) · **Owner** @maintainers-cloud · **Date** 2026-12-25 · Supersedes in part
[ADR-0089](0089-edge-event-bus-transport.md) (its first decision: "the `nats` container publishes
`4222`", which `bootstrap.sh` made automatic once a certificate exists) · Relates to
[ADR-0143](0143-the-device-credential-syncs-and-events-travel-over-https.md),
[ADR-0090](0090-tls-postures.md), [ADR-0276](0276-pos-cloud-encrypts-at-rest-its-backups-before-they-leave-and-its-bus-always.md)

## Context

ADR-0089 made the broker internet-facing so that stores could publish their events to it, and
`deploy/bootstrap.sh` publishes `4222` on `0.0.0.0` with TLS on the first run that finds a
certificate in `secrets/tls` (on the ACME modes, the second deploy). Since ADR-0143 an activated
store sends its events over HTTPS with its device credential and needs no broker port: NATS stays
only for fleets that chose it (`POS_EDGE_NATS_URL` set on the store). Yet every ACME deployment
opens the port, whether anything uses it or not, and two go-live gates follow from that: **H12**
(firewall `4222`) and **P1** (prove it is reachable). Round-2 finding E6 D1 asked whether it should
stay automatic; the owner decided it becomes opt-in.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| A. Keep it automatic | No change | A broker exposed by default to the internet on cells that do not use it |
| B. **Opt in with one flag the box remembers; an upgraded box keeps the posture it is observed to use** | Closed by default; a fleet on NATS keeps working through the upgrade; the flag is supplied configuration like `TLS_MODE` | One more value to know about |
| C. Opt in, and close the port on every box at upgrade until the flag is set | Smallest surface at once | A fleet on NATS stops reaching the cloud at its next deploy (events wait in store outboxes until someone sets the flag) |
| D. Remove the published port altogether | Simplest | Takes NATS away from fleets that chose it; ADR-0143 keeps it as an option |

Option **B**.

## Decision

1. **`NATS_PUBLIC` decides whether the bus is published.** `1` publishes `4222` on `0.0.0.0` with
   TLS, exactly as ADR-0089 described, and still only once `secrets/tls` holds a certificate (the
   port never opens without TLS). `0` keeps it on `127.0.0.1` with TLS off, reachable from the
   compose network alone, as a box with no certificate has it today. Anything else is refused.
   The default is `0`.
2. **The box remembers it.** `NATS_PUBLIC` given in the environment is written to
   `secrets/caddy.env` beside the TLS posture (where ADR-0276 records `DISK_ENCRYPTION`), and a run
   without it keeps the recorded value, including the runs the deploy workflow makes, which do not
   pass it. Setting it is one manual run on the box (`NATS_PUBLIC=1 ./bootstrap.sh`).
3. **An upgraded box keeps the posture it is observed to use.** On the first run after this change,
   a box with no recorded value whose `nats.conf` already serves TLS on a published port records
   `NATS_PUBLIC=1` when `cloud.toml` arms the ingest cursor (an active `[nats]` table: the cloud
   reads the bus, so stores publish to it), and `0` otherwise (nothing consumes what a store would
   publish). When `cloud.toml` cannot be read, it records `1` and says so. Each case is printed.
4. **Bootstrap says what the cloud must use.** With the bus closed, the cloud's own cursor must
   use `nats://:TOKEN@nats:4222` over the compose network; with it open, `tls://:TOKEN@DOMAIN:4222`
   (ADR-0089, production-readiness D2). A run that finds the other shape in `cloud.toml` warns.
5. **Gates.** H12 and P1 apply only where `NATS_PUBLIC=1`.

## Consequences accepted

- A new cell exposes `80` and `443` only. A fleet that wants stores on NATS sets one flag once.
- ADR-0089's TLS, token and firewall reasoning stands unchanged for a box that opts in.
- ADR-0276 decision 4 (a private CA so the bus speaks TLS in every posture) is not implemented
  today and is not changed here; when it lands, the closed posture gains TLS on the compose network.
- The change is in `deploy/bootstrap.sh` and the documents only: no code, protocol, event,
  permission or migration change. Its `changes/` entry carries an `upgrade_note`.
