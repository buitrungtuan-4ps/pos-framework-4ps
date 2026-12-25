# ADR-0309 — The cloud's background jobs run on one node at a time, under a PostgreSQL lease

**Status** Accepted 2026-12-25 under the owner's decision 6 of round 3 ("cho phép nhiều bản
`pos_cloud` chạy an toàn") · **Owner** @maintainers-cloud · **Date** 2026-12-25 · Relates to
[ADR-0036](0036-materialised-rollups.md) (the projector is the rollup's single writer),
[ADR-0044](0044-fork-and-deploy.md), [ADR-0062](0062-the-relay-wake.md),
[ADR-0068](0068-fleet-liveness.md) (task health), [ADR-0179](0179-cells-the-directory-and-the-front-door.md)

## Context

`pos_cloud` starts a dozen background loops in its own process (`crates/pos-cloud/src/startup/loops.rs`,
`startup/keys.rs`). Several of them assume they are the only copy running: the rollup projector is
the rollup's **single writer** (ADR-0036); the webhook dispatcher, the alert evaluator and its
e-mail channel, the scheduled-publish activator and the e-invoice submitter all act outside the
database, so two copies send a webhook twice, e-mail an alert twice or submit an invoice to a tax
authority twice. Nothing elects one copy, so `k8s/pos-cloud.yaml` says `replicas: 1` and a cell
cannot run a second app node, not even for a rolling update or for a node that dies (round-2
finding E3 D6). Boot is unsafe too: every boot applies the migrations and QR ordering's one switch,
and two nodes starting together run the same DDL at once.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| A. Stay at one node and restart fast | Nothing to build | A dead node stops dashboards, webhooks and alerts until it is back; no rolling update |
| B. A lock service (etcd, Consul, a Kubernetes `Lease`) | Mature leases | New infrastructure on every cell; compose has none; ADR-0044 keeps a cell to PostgreSQL, NATS and S3 |
| C. A lease row the leader renews with a timestamp | Plain SQL | Clocks of two machines decide who leads; needs fencing written by hand |
| D. **A PostgreSQL session advisory lock per job, held on one dedicated connection that heartbeats** | No new infrastructure or dependency; the database the jobs write to decides; a node that dies loses its locks with its session | Needs a direct (session-mode) connection, not a transaction pooler |

Option **D**.

## Decision

1. **Which jobs hold a lease.** Each job below runs on exactly one node at a time, under its own
   lock key `pos_cloud.job/<name>` (`pg_try_advisory_lock(hashtextextended(key, 0))`): the NATS
   ingest cursor (one consumer, so ingest order stays what it is today), the rollup projector, the
   retention cron, the operational retention sweep, the store-archive retention sweep, the webhook
   dispatcher, the alert evaluator, the scheduled-publish activator, the people republisher, the
   e-invoice submitter and the key re-seal pass. **Per node**, because their input is in that
   node's memory or about that node: the config wake sender (it drains the node's own queue of
   saves), the package catch-up worker (fed by the node's own requests), the metrics heartbeat and
   the cell-directory reload. A new periodic job is added to one of the two lists in the same
   pull request; the list lives in `docs/capacity-and-reliability.md`.
2. **One lease connection per node.** A node opens one connection outside the pool, takes no
   transaction on it, and holds every lock it wins on it. Every `heartbeat_secs` it runs one
   statement on it; at the same tick it tries each job it does not run. Winning a key starts that
   job; a job that ends on its own gives its key back.
3. **A node that cannot prove it holds its locks stops its jobs first.** If no heartbeat has
   succeeded for `lease_secs`, the node aborts every job it runs, closes the lease connection and
   starts again with a new one. The database ends a session that has gone quiet with
   `idle_session_timeout = 2 × lease_secs` and TCP keepalives set on that connection, so the old
   holder has always stopped before another node can win the key. A process that exits or crashes
   closes its socket and its keys are free at once.
4. **Timings are configuration.** `cloud.toml` gains an optional `[job_lease]` table:
   `heartbeat_secs` (default 5) and `lease_secs` (default 20, at least twice `heartbeat_secs`;
   a boot with a shorter lease refuses to start). They are the cell's deployment settings, not a
   tenant's: one cell runs one set of jobs for every tenant it serves, so they sit beside
   `projector_interval_secs` rather than in the settings register.
5. **Boot is serialised.** The migrations and QR ordering's one switch run under a blocking session
   lock `pos_cloud.boot` on their own connection, so a second node waits for the first and then
   finds nothing to do.
6. **Health is unchanged.** Task health is already a table every node reads (ADR-0068), so any
   node's `/admin` health answers for the jobs wherever they run. A node logs each job it starts
   and stops leading.

## Consequences accepted

- `replicas` may be more than one in `k8s/pos-cloud.yaml`, and compose may run a second app
  container. Failover after a crash is immediate; after a node or network dies silently it takes at
  most `2 × lease_secs + heartbeat_secs` (45 s by default), during which the jobs do not run and
  stores keep selling.
- The lease connection must reach PostgreSQL directly or through a pooler in **session** mode; a
  transaction pooler would hand the lock to whichever client used the connection next. The cell
  ships no pooler; the runbook says so.
- A job aborted mid-statement may still have that one statement commit. Every leased job keeps its
  progress in the database (cursors, queue rows, submission rows) and is written to survive a
  restart at any point, which is what a takeover is; webhook delivery is at-least-once already
  (ADR-0032). So the next leader resumes from the last committed step and may redo one. Fencing
  tokens on every write are not added.
- **Still per node, and not changed here:** the in-memory rate limits (admin sign-in, `/sync`,
  orders, API keys — ADR-0293 option D), the QR scan limiter, the gateway's circuit breakers and
  the relay wake (ADR-0062). With *N* nodes a limit allows up to *N* times its figure, and a relay
  waiter on another node falls back to its timer (slower, never wrong). Each is its own decision
  once a cell runs more than one node at load.
- One extra PostgreSQL connection per node, idle but for one statement per heartbeat.
- No new dependency, port, event, permission or `pos-proto` change.
