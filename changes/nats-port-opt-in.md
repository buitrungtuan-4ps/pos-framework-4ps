---
kind: security
upgrade_note: The event bus's port 4222 is now published only where the deployer opts in with NATS_PUBLIC=1 (ADR-0310); stores send their events over HTTPS by default (ADR-0143). On the first bootstrap run after this release, a box that already published the port keeps it published when cloud.toml has an active [nats] table (the cloud reads the bus, so a fleet on NATS keeps working with nothing to do) and closes it when it has none; the run prints which, and records NATS_PUBLIC in secrets/caddy.env, where every later run, the deploy workflow's included, keeps it. A fleet on NATS whose box closed the port, or whose cloud.toml could not be read, runs `NATS_PUBLIC=1 ./bootstrap.sh` once on the box; a fleet that never used NATS but kept the port open runs it once with NATS_PUBLIC=0. With the port closed the cloud's own cursor must use `nats://:TOKEN@nats:4222`, and bootstrap warns when cloud.toml still names `tls://…:4222`.
---
- **The event bus no longer opens to the internet by default.** `bootstrap.sh` publishes NATS on
  `4222` only when run with `NATS_PUBLIC=1`, which it then remembers; otherwise the port stays on
  loopback, and go-live gates P1 and H12 apply only where it is open. (ADR-0310)
