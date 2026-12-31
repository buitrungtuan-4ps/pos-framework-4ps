# ADR-0389 — A server joins a cell with one command, and a person moves the master

**Status** Proposed; needs a human security reviewer, because decisions 2 and 3 hand over keys and choose how
servers trust each other · **Owner** @maintainers-cloud · **Date** 2026-12-31 · Builds option B of
[ADR-0388](0388-the-cloud-recovers-to-minutes-and-grows-by-adding-a-server.md) · Relates to
[ADR-0090](0090-tls-postures.md), [ADR-0179](0179-cells-the-directory-and-the-front-door.md),
[ADR-0280](0280-every-key-belongs-to-the-deployment-that-generated-it.md),
[ADR-0309](0309-the-clouds-background-jobs-run-on-one-node-under-a-postgresql-lease.md)

## Context

`pos_cloud` already runs on several nodes over one database (ADR-0309). What a second server lacks is the
cell's secrets, a copy of the database, a private way to talk to the first, and a share of the visitors.
`store-postgres` connects without TLS and Garage's own traffic is authenticated but not meant for the open
internet, so two servers cannot simply be pointed at each other.

## Decision

1. **Two commands, one on each side.** On a server of the cell, `deploy/server.sh invite` prints one line,
   `deploy/server.sh join <address> <code>`. The code is 160 random bits, works once and for 30 minutes, and
   is kept only as a hash. On the new server that line is all a person types.
2. **What travels on it (for the security reviewer).** The cell's `secrets/`, which are every key of the
   deployment. Recommended: over HTTPS to the cell's own name, whose public certificate the new server
   checks, on a route that exists only while an invitation is open. The alternative is SSH from the new
   server to the old: no new route, but a person must first arrange an account.
3. **How servers speak to each other (for the security reviewer).** Recommended: a WireGuard tunnel made at
   joining, each server making its own key, carrying PostgreSQL, Garage and health checks, so that none of
   them needs TLS of its own. The alternative is TLS in PostgreSQL and in `store-postgres`, with a
   certificate authority of the cell, which still leaves Garage. A provider's private network is accepted as
   it is only if the deployer says so.
4. **What the new server then does by itself.** Checks itself (`doctor.sh`); takes the secrets; copies the
   database with `pg_basebackup` and follows; becomes the confirming standby once it has caught up; joins
   Garage's layout, which copies the objects (two copies, so that either server holds all); starts `pos_cloud`
   and Caddy; answers `/ready`; and only then is reported ready to receive visitors. Until it has caught up it
   slows nobody. Every `pos_cloud` names all servers in `database_url` with
   `target_session_attrs=read-write`, so it finds the master wherever it is.
5. **Taking over is `deploy/server.sh take-over`, on the standby, by a person.** It asks the old master to
   stop. If that does not answer, the person must confirm that it is switched off. It then promotes, which
   starts a new timeline. The old master cannot have confirmed a write alone, since every write waited for
   this server, unless somebody had run `alone` there (decision 6): the command asks, and says from when
   writes would be lost. A server that starts, and every 5 seconds while it runs, asks the others for their timeline;
   one that finds a newer timeline stops its PostgreSQL and `pos_cloud` and rejoins as a standby
   (`pg_rewind`). One that was master and reaches nobody at start does not serve.
6. **When the standby is lost, writes wait, and `deploy/server.sh alone` ends the wait.** The console alert
   says so. The master never decides it itself (ADR-0388, "why B needs a person").
7. **Finding a living server.** No store is changed: its `cloud_url` is a name. The three ways, each usable:

   | Way | What it gives | How fast a dead server is left |
   |---|---|---|
   | The name has both addresses in DNS | Works with any provider and between two; costs nothing | Each client tries the other address itself: at once if the server refuses, after its own connect timeout if it is silent. Clients that try only one address fail for as long as the record is cached after somebody removes it |
   | A floating address | One address; Caddy's certificate needs nothing special | Seconds after somebody or something moves it. One provider and usually one site; the other server is idle for visitors |
   | The provider's load balancer | Health-checks `/ready`; spreads visitors | Its check interval times its failures, usually 10 to 30 s. Costs a monthly fee, one provider, and is itself outside our control |

   DNS with both addresses is the default. With it, a certificate by HTTP-01 fails when the check reaches the
   other server, so a cell of two uses `acme-dns01` or `byo-cert`; `join` refuses `acme-http01` and says so.
8. **Upgrades go one server at a time**: standby first, then `take-over`, then the old master. The two
   versions share one schema meanwhile, so a migration may only add; one that removes ships a release later.
   PostgreSQL's own major version cannot follow this way and stays a planned stop.
9. **Leaving is `deploy/server.sh leave`** on the server itself, or `forget <server>` on another when it is
   dead: it drains Caddy, moves the objects, drops the replication slot, and returns the cell to A. It refuses
   to remove the master. A slot of a dead standby keeps WAL, so it is bounded (`max_slot_wal_keep_size`).

## Consequences

- With two servers the loss of either stops the console's writes until a person acts; with one server only
  the loss of that one did. B buys "nothing lost", not "always up". That is C.
- A join code is worth the whole deployment while it is open. It is shown once and never logged.
- Every commit waits for a round trip to the other server. Two servers in one city add about a millisecond;
  two countries add tens, and ADR-0179 keeps failover inside one country.
- Limits counted in memory (ADR-0309) allow up to twice their figure.
- Nothing of this is built. It waits for the two reviewed decisions.

## Questions for the owner

| Question | Options | Recommended |
|---|---|---|
| When the standby is lost | Writes wait for a person (nothing is ever lost) · or the master goes on alone after a minute (always writable, but a cut line followed by a take-over loses what it took alone) | Wait: the console waits, stores do not |
| Where the second server stands | Same provider and site (fast, floating address possible, one fire takes both) · another site in the same country (survives a site, a few milliseconds a commit) | Another site, same country |
| When to go to C | Now · when the cell passes some number of stores · never | After B has run a real take-over drill |
