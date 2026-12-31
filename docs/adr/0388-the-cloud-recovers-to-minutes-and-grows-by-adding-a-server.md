# ADR-0388 — The cloud recovers to minutes from a base backup and shipped WAL, and grows by adding a server

**Status** Proposed · **Owner** @maintainers-cloud · **Date** 2026-12-31 · Builds what
[ADR-0046](0046-backups-and-restore.md) Amendment 1 left open · Applies decision 3 of
[ADR-0276](0276-pos-cloud-encrypts-at-rest-its-backups-before-they-leave-and-its-bus-always.md) · Relates to
[ADR-0044](0044-fork-and-deploy.md), [ADR-0179](0179-cells-the-directory-and-the-front-door.md),
[ADR-0309](0309-the-clouds-background-jobs-run-on-one-node-under-a-postgresql-lease.md),
[ADR-0381](0381-a-store-compares-its-log-with-the-clouds-once-a-day.md)

## Context

A cell is one server. PostgreSQL archives its log (WAL) to a volume on that same server, nothing takes the
physical copy the log replays onto, and nothing sends either away. A lost server loses up to a day. Stores
keep selling, and each sends again the events the cloud lost (ADR-0381), but nobody sends again what only
the cloud holds: configuration, people, keys, orders that came from guests and vendors.

The owner wants to add a server by installing the service on it, and nothing more.

## Options considered

Costs are in servers of the cell's size, beside what one server costs today.

| | Shape | Adds | Lost when a server dies | The cloud is back | What breaks it |
|---|---|---|---|---|---|
| A | One server, base backup and WAL sent to a second place continuously | storage for the backups | at most 5 minutes | when a person has restored on a new server: the restore, plus getting the server | the backup's key is lost with the server; shipping stopped and nobody looked |
| B | A, and a second server that confirms every commit; a person presses "take over" | 1 server | nothing, while the two are in step | when a person acts, then about a minute | the second server or the line between them fails: every write waits until a person says "go on alone" |
| C | B, and a third machine that votes; take-over is automatic | 1 server and a small machine | nothing, while a confirming copy is in step | by itself, in about a minute | two of the three are lost; more parts to understand and to upgrade |
| D | A managed PostgreSQL; the cell's servers hold no database | about the price of two database servers, for as long as it runs | what the provider states | by the provider, usually about a minute | no such service in the country the data must stay in; the data is at a third party, which a fork must be able to refuse |

**Why B needs a person.** Two servers that stop hearing each other each see the same thing, whether the other
is dead or the line is cut. If each may decide alone, both take writes and the two histories cannot be joined
again. So with two, nobody decides alone: the master that cannot reach its standby stops confirming writes,
and the standby stays a standby, until a person who can look at both says which goes on.

**What votes in C.** Three members of a small agreed store (etcd), one on each server and one on a third
machine that may be small and holds no data. Whoever holds the majority's lease is master, and a master that
loses it stops itself. Patroni does this over plain PostgreSQL and can take over a running cluster, needs no
extension, and is maintained. pg_auto_failover needs one monitor instead of three members, but the monitor is
one machine whose loss ends automatic take-over, and it is an extension inside the database.

## Decision

1. **Every cell runs A, and A is built now.** B and C are added to a running A, D replaces its database. None
   starts over: each begins from the base backup and the WAL that A already makes.
2. **What A takes.** `pg_basebackup` once a day, and every WAL segment. PostgreSQL closes a segment at least
   every `ARCHIVE_TIMEOUT` (60 seconds) while there are writes, and a job each minute ships it. At most the
   timeout, one interval and one upload are lost: under 3 minutes as set, inside the target of 5. The daily
   `pg_dump` stays: it is the copy that loads into another version of PostgreSQL.
3. **Encrypted from the first copy, and only so.** Base backups and WAL go only to an rclone `crypt` remote
   (ADR-0276 decision 3). Any other remote is refused, and the refusal is an alert. The daily dump keeps its
   present behaviour with a warning, because stopping a copy that exists protects nothing.
4. **Nothing is deleted before its copy has been read back.** A shipped file is fetched, decrypted and
   compared; only then is the local segment deleted. On the remote, a base is deleted when `BASE_KEEP` (7)
   newer checked ones exist, and a segment when no kept base needs it. A name that exists remotely with other
   contents is never written over: it means two masters, and it stops shipping and alerts.
5. **A full disk stops writes, never the copy.** No script deletes an unshipped segment. If shipping fails for
   long enough PostgreSQL stops taking writes; stores keep selling and send later.
6. **Behind is loud.** A check each minute fails when a segment has waited longer than `WAL_BEHIND_MINUTES`
   (5), the last base is older than `BASE_BEHIND_HOURS` (26), archiving fails, or the disk passes
   `DISK_WARN_PCT` (80). It writes the task `cloud_backup` beside the cloud's own, which opens the console
   alert `backup_behind`, and calls `BACKUP_HEARTBEAT_URL` only while all is well, so that a server that is
   gone is noticed by the silence.
7. **Recovery is one command on an empty server**, to the newest point or to a named time, and refuses a
   database that is not empty. A drill script restores beside the running cell and compares.
8. **B is the next step for a cell whose loss would hurt, C when somebody else than a person must act.** B is
   PostgreSQL's own synchronous replication with no new part; how a server joins is a record of its own. C is Patroni with etcd, under a record of its
   own. D stays possible for a fork: `database_url` names any PostgreSQL 16, and its provider then owns
   decisions 2 to 7; the connection first needs TLS, which `store-postgres` does not speak today.

## Consequences

- The backup's key and the key bundle must be kept away from the server. Without them nothing here helps.
- The jobs run from the server's cron through one installed file, because a container image of our own would
  need the deploy workflow to ship it. Kubernetes gets the PostgreSQL setting; its jobs stay its operator's.
- A person removed under a retention rule stays in the backups until `BASE_KEEP` days have passed, and in the
  dumps for as long as the deployer keeps those.
- A quiet cell writes up to 1,440 segments a day of 16 MB each, mostly zeros; they are compressed before they
  leave. The local disk holds only what has not been shipped.
- Garage's objects are not in this recovery point. They are copied as ADR-0046 class 3 says until B gives
  them a second home.
