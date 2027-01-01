# ADR-0389 — A server joins a cell with one command, and a person moves the master

**Status** Accepted 2026-12-31 (design review, delegated by the owner; the tunnel between sites waits for a human
security reviewer) · **Owner** @maintainers-cloud · **Date** 2026-12-31 · Builds option B of
[ADR-0388](0388-the-cloud-recovers-to-minutes-and-grows-by-adding-a-server.md) · Relates to
[ADR-0090](0090-tls-postures.md), [ADR-0179](0179-cells-the-directory-and-the-front-door.md),
[ADR-0280](0280-every-key-belongs-to-the-deployment-that-generated-it.md),
[ADR-0309](0309-the-clouds-background-jobs-run-on-one-node-under-a-postgresql-lease.md),
[ADR-0376](0376-the-configuration-wake-travels-on-the-order-request-a-store-holds-open.md)

## Context

`pos_cloud` already runs on several nodes over one database (ADR-0309). What a second server lacks is the
cell's secrets, a copy of the database, a private way to talk to the first, and a share of the visitors.

## Decision

1. **Joining.** On a server of the cell, once: `deploy/server.sh share`. It opens PostgreSQL and Garage on the
   server's private address and prints the line for the next server, which holds nothing secret: that address
   and the cell's id. On the new server: `deploy/server.sh join <private address> --bundle <file>`. The file
   is the key bundle (ADR-0280), which the deployer already keeps off the server for ADR-0388; the command
   asks for its passphrase. No route hands out keys, and there is no code whose theft is worth the deployment.
2. **How servers speak to each other.** Over the provider's private network, with PostgreSQL's own password
   authentication and Garage's own shared secret, and without encryption. **That trusts the network**: whoever
   can read it reads the cell's data. The deployer states so in one setting, `PRIVATE_NETWORK_TRUSTED=1` in
   `secrets/server.env`, and both commands refuse without it, as they refuse an address that is not a private
   one. Two sites, or a provider without such a network, need a tunnel or TLS between the servers. That is a
   later change with a human security reviewer.
3. **What the new server then does by itself.** Checks itself (`doctor.sh`); opens the bundle; copies the
   database and follows it; becomes the confirming standby once it has caught up, so that it slows nobody
   before; takes a copy of the objects; starts `pos_cloud` and Caddy; and reports itself ready only when
   `/ready` answers.
4. **Every `pos_cloud` finds the master itself.** `database_url` names all servers with
   `target_session_attrs=read-write`. The Rust client was read and does this: it tries the hosts in order and
   passes over one that is read only. One thing must change with it: today the time to open a connection
   equals the time the pool allows in all, so a first host that is silent would use it up before the second is
   tried. The limit per host becomes the pool's divided by the number of hosts.
5. **Taking over is `deploy/server.sh take-over`, on the standby, by a person.** It asks the old master to
   stop. If that does not answer, the person must confirm that it is switched off. It then promotes, which
   starts a new timeline. A server that starts, and every 5 seconds while it runs, asks the other for its
   timeline; one that finds a newer timeline than its own stops its PostgreSQL and `pos_cloud`. It rejoins as
   a standby with `deploy/server.sh rejoin`.
   - **Two masters can exist in one way only**: people confirm a take-over on one side and run `alone`
     (decision 6) on the other while both live and cannot reach each other. No software on two servers can
     prevent that; both commands say so before they ask.
   - **A commit that was cancelled while it waited for the standby is already on the old master's disk.**
     Nobody was told that it succeeded, and `pg_rewind` discards it when that server rejoins.
6. **While the standby is lost, the cloud refuses writes at once and goes on answering reads.** Left alone,
   every commit would wait and fill the pool until reads stop too. So each `pos_cloud` asks the database every
   second whether a confirming standby is there. While it is not, a request that writes is answered `503` with
   `Retry-After`, and reads are served. `deploy/server.sh alone` ends it: the master goes on without a
   standby, as option A, until one joins again. The master never decides that itself (ADR-0388, "why B needs a
   person"). The console alert says which command to run.
   - **PostgreSQL answers a cancelled wait with success and a warning.** A statement timeout during the wait
     is such a cancel, and `pos_cloud` sets one. The pool therefore closes a connection on which that warning
     arrives, so that the caller sees a failure and not a sale that only one disk holds.
7. **Finding a living server.** No store is changed: its `cloud_url` is a name. The three ways, each usable:

   | Way | What it gives | How fast a dead server is left |
   |---|---|---|
   | The name has both addresses in DNS | Works with any provider; costs nothing | Each client tries the other address itself: at once if the server refuses, after its own connect timeout if it is silent. A client that tries only one address fails for as long as the record is cached after somebody removes it |
   | A floating address | One address; Caddy's certificate needs nothing special | Seconds after somebody moves it. One provider and usually one site; the other server is idle for visitors |
   | The provider's load balancer | Health-checks `/ready`; spreads visitors | Its check interval times its failures, usually 10 to 30 s. Costs a monthly fee, and is itself outside our control |

   DNS with both addresses is the default. A store server's connect timeout must then be a few seconds, or a
   silent server holds each call for minutes. With two addresses a certificate by HTTP-01 fails when the check
   reaches the other server, so a cell of two uses `acme-dns01` or `byo-cert`; `join` refuses `acme-http01`
   and says so.
8. **Upgrades go one server at a time**: standby first, then `take-over`, then the old master. The two
   versions share one schema meanwhile, so a migration may only add; one that removes ships a release later.
   PostgreSQL's own major version cannot follow this way and stays a planned stop.
9. **Leaving** is `deploy/server.sh leave` on the server itself, or `alone` on the master when it is dead. It
   drops the replication slot. A dead standby's slot keeps WAL, so it is bounded (`max_slot_wal_keep_size`). A
   master is never removed: take over first.
10. **A wake between nodes, due with B.** A store holds one order request open on one node. An order or a
    configuration saved on the other node reaches it only when that request asks the database again, up to 5
    seconds later. PostgreSQL's own `LISTEN`/`NOTIFY` closes that: the statement that queues an order or saves
    a configuration also notifies the store's id, in the same transaction, so nothing is heard that was not
    committed; each node listens on one connection outside the pool and passes the id to the wake it already
    has. A lost notification costs those 5 seconds and nothing else, so nothing is retried. It carries ids
    only. No new part.

## What stays by hand

Getting the server and its private address; adding its public address to DNS; choosing and setting the
certificate way; bringing the key bundle; `take-over`, `alone` and `leave`; and turning a dead server off.
Everything between is the command's.

## Consequences

- With two servers the loss of the standby stops writes until a person runs `alone`: console changes, store
  events, and orders from guests and vendors. Stores keep selling and send later; guest and vendor orders are
  refused, and their senders are told. With one server, only the loss of that one did this. B buys "nothing
  lost", not "always up". That is C.
- Every commit waits for a round trip to the other server, well under a millisecond inside one site. ADR-0179
  keeps failover inside one country.
- Limits counted in memory (ADR-0309) allow up to twice their figure.
- Two servers at one site share its fire and its power. The copies of ADR-0388 rest elsewhere and stay needed.

## Questions for the owner

| Question | Options | Recommended |
|---|---|---|
| When the standby is lost | Writes are refused until a person acts (nothing is ever lost) · or the master goes on alone after a minute (always writable, but a cut line followed by a take-over loses what it took alone) | Refuse: the console waits, stores do not |
| Where the second server stands | Same provider and site (buildable now, one fire takes both) · another site in the same country (survives a site; needs the tunnel and its security review) | Same site now, with the copies of ADR-0388 at another provider |
| When to go to C | Now · when somebody must not be woken at night · never | After B has run a real take-over drill |

## Amendment 1, 2027-01-01: what building it showed

- **To decision 3.** The new server makes its object store one of two and does not copy the objects itself. The
  master does its part without being asked: a watch, started by cron, finds the newcomer, waits until it has
  caught up, lays the objects out on both, and only then lets writes wait for it.
- **To decision 5.** `rejoin` uses `pg_rewind` where the new master still has the log since the two were equal,
  and else makes a new copy. Between the loss of the master and the take-over the standby answers no reads
  either: its `pos_cloud` serves from the master, so that nobody reads what is seconds old. An old master that
  comes back serves what it last knew for a few seconds, until its watch has asked the other.
- **To decision 6.** A statement timeout does not reach a commit that waits for a standby (tried): it waits
  without a limit. So the pool has no warning to look for. A node that finds the standby gone ends the commits
  that wait by closing their connections and not by cancelling them, because PostgreSQL answers a cancelled
  wait with success, and that success would rest on one disk.
- **To the consequences.** The key bundle gains the object store's own secret (`garage.toml`), which the second
  server must share. Only the master copies to the second place of ADR-0388; after a take-over the new one
  starts a place of its own.
