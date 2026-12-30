# ADR-0382 — Pending changes for a whole scope are checked and applied by one job in the cloud

**Status** Accepted 2026-12-30 (design review, delegated by the owner; the change that builds the apply
needs a human reviewer, decision 9) · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Extends
[ADR-0262](0262-hq-applies-pending-changes-once-for-a-scope-and-opens-a-store-by-a-checklist.md) decisions 1 to 3,
[ADR-0125](0125-a-release-is-one-decision-many-writes.md) and
[ADR-0122](0122-a-store-group-is-a-delivery-cohort.md) · Relates to
[ADR-0246](0246-a-setting-has-one-source-and-publish-and-rollback-take-a-scope.md),
[ADR-0309](0309-the-clouds-background-jobs-run-on-one-node-under-a-postgresql-lease.md),
[ADR-0331](0331-a-stores-form-driven-config-nodes-keep-a-saved-draft-until-it-is-published.md),
[ADR-0344](0344-each-config-node-declares-its-permission-and-every-write-path-holds-to-it.md)

## Context

The browser runs the pending bar: it asks the cloud for a dry run per node and store, and applies what
differs one publish at a time. ADR-0262 bounds it to 50 stores. Above that the bar says how many it covers
and applies nothing, so a chain of a thousand stores cannot use it for "every store". Lifting the bound
would mean up to 15 dry runs for each of a thousand stores from one browser tab, again on every screen, and
an apply that stops half way when the tab closes.

What the cloud has today. A release (ADR-0125) becomes one row per node and store in `scheduled_publishes`.
One loop, on one node under a lease, applies the rows that are due, a store at a time and in dependency
order, and derives the release's state and report from them. Three things keep it from being the bar's Apply:

- A row carries a **copy** of the node's value taken at scheduling, and writes it to the store's own layer.
  Settings are compiled to another layer, and a thousand rows would hold a thousand copies of a menu.
- It carries the thirteen nodes a store group can. A saved draft of a store's language and currency or
  identity is not among them, and publishing a value as a copy would leave its draft behind.
- A row that fails is tried again on every pass, for ever. That suits a set time, not a person waiting.

## Options considered

| | Option | For | Against |
|---|---|---|---|
| A | Lift the bound and keep the batch in the browser | No server change | Lost with the tab; thousands of requests; two people can apply the same scope at once |
| B | A new job of its own: its own tables, its own worker, calling each node's publish | A shape made for it; releases untouched | A second loop that writes configuration beside the one there is: two orders, two reports, two ways to stop. ADR-0125 decision 1 refused exactly this |
| C | **A release that means "now" and compiles at the store**, checked and applied by the loop there is | One loop, one report, one order; the store group's compile step is reused as it is | The release tables and the loop grow a second kind of row, and the loop must not let a long apply delay a release that is due |

**C.** What is missing from a release is a kind of row, not a mechanism. B is quicker to write and would be
corrected twice for each fault in how a store is written.

## Decision

1. **One job, two phases.** The bar starts a job for a scope: every store, a brand, a country, a group or one store. The
   scope becomes a list of stores there and then (ADR-0125 decision 3). An archived store is not in the list; one
   archived after the list was made is refused with that reason. `CHECKING` compiles each node for each store as
   the node's own preview does and keeps a row for each pair that differs. `READY` waits for a person.
   Pressing Apply makes it `APPLYING`, and it ends `APPLIED` or `PARTIAL`. It is a release of a new kind and
   appears with the others. The check starts when somebody opens "View & apply" or presses "Check now", never
   because a screen was opened. The bar's count comes from the last check, with its time.
2. **A row says what was seen, not what to write.** It holds the number of fields changed and a digest of the
   compiled value. Apply compiles again through the node's own publish and writes only if the digest is the
   same. Otherwise the pair is refused as changed since the check. Nobody applies what nobody saw, and no menu
   is stored a thousand times. The difference itself is compiled again for the store a person opens. A
   saved draft is applied by the draft's own publish, which removes it.
3. **The loop.** A release that is due always goes first. Between two stores the job gives way to it. The job
   reads the chain's authoring once and works on four stores at a time, the bar's figure today. Within a
   store the order is ADR-0262's. It wakes when a job starts and does not wait for its next pass. If the node
   restarts, the job goes on from its rows: a pair already written compiles to no change.
4. **What a person sees.** "Checking: 412 of 1,000 stores", then "37 changes at 981 stores", grouped by node,
   with the stores under each, a page at a time. After Apply: "Applied 640 of 981 stores · 3 not applied". The
   report names, for each store, the pairs applied, refused and waiting. "Applied" means published in the cloud;
   a store that is offline takes it when it next asks. A node withheld from the person who started the check
   (ADR-0344 decision 4) is in neither the counts nor the differences. The tab can be closed. The bar shows the job on every screen and to every admin who may read it, with who
   started it. The console asks for these counts every two seconds while they are on screen: one small read,
   whatever the number of stores.
5. **One at a time.** A chain has one such job at work. A job that waits at `READY` is not at
   work: a new check replaces it. Starting a second is refused and names the first and who
   started it. Saving, and each screen's own publish, stay open: decision 2 catches what they change.
6. **When some are refused.** As ADR-0262 decision 3: nothing is rolled back, a pair that needs the refused one
   waits, and everything else goes on. A refusal by a rule ends the pair at once. A write that lost a race or
   found the database away is tried three times. The report groups the refusals by reason, so "no tax rate at
   212 stores" is one line, and "Check these again" starts a job for those stores alone. A value that
   needs a person's recorded confirmation is applied when that confirmation was recorded as it was saved. A job
   never confirms one: a value saved without it is refused with that reason, and the store's other settings with
   it, since they are one node.
7. **Stopping.** Anybody who may apply can press Stop. The stores being written are finished, so no store is
   left between its tax and its menu. The remaining rows are cancelled and the job ends `PARTIAL`, saying
   who stopped it. This widens ADR-0125 decision 5 for this kind of release only.
8. **Undoing is another change, not a second way to write.** The authored value is the source (ADR-0246), so
   putting only the stores back would be undone by the next publish. The report links to the history, where
   the earlier values are restored at their scope. For drafts, "Bring back the earlier values" saves
   what each store ran before as a new draft. Both then wait in the bar and are applied by the same job. Where
   a kind of authoring keeps no history, it is edited back by hand, and the report says so. Undoing restores
   values, not what a store did meanwhile: bills taxed at the applied rate, invoices numbered, and events deleted
   after a shorter retention stay as they are. A rollback also keeps what ADR-0344's amendment keeps.
9. **Who may.** As today: reading needs what the bar's reads need, and starting, applying and stopping need
   `console.config.publish` and what each node asks for (ADR-0344). The job acts as the admin who pressed
   Apply. It reads that admin's standing again before each group of stores and stops when it is gone. The audit has one
   entry for each decision (check, apply, stop) and the usual entry for each publish, with the job's id. The job carries a person's authority after their request has
   ended, which is new: the change that builds the apply goes to a human reviewer, though no permission changes.
10. **One path.** The browser's batch and its bound of 50 are removed when the job lands. The clicks do not change:
    View & apply, then Apply.

## Consequences

- The cloud does up to 15,000 compilations for one check of a thousand stores. Publishing one changed setting to
  a thousand made-up stores, one after another, took 3.5 and 5.6 seconds in two runs of a debug build on
  a shared development machine, and about 1 second where nothing differed. A menu costs more and was not measured. The first change to land measures the
  whole check before anything is applied by it.
- The database gains, additively: on `releases` a kind, the brand, country or store a check was asked for, the nodes it
  covers and a "stopped by"; a digest and a field count on `scheduled_publishes`, whose value may then be empty; a
  table `release_stores` with a check's stores and when each was compared; and the states above. There are new routes to start, read,
  apply and stop. No port, event, `pos-proto` type or permission changes, and no store sees a difference.
- A check grows old. The bar shows its time, and decision 2 makes an old one harmless.
- To be built in four changes: the check and its read; the apply, the stop and the report; the console on the job; the
  removal of the browser's batch.

## Measured, 2026-12-30: the check alone

A release build and PostgreSQL 16 on one shared development machine of 4 cores; 1,000 made-up stores, one menu of
300 dishes in three channels (585 kB a store), 20 people and 25 tables a store. Tax and menu had changed, and
people, floor and inventory were unpublished, so five nodes differed at every store. Two runs each.

| | With the menu | Same chain, no menu published |
|---|---|---|
| The whole check | 51 s and 48 s | 13 s and 14 s |
| Processor time, cloud / database | 76 s / 43 s | 12 s / 7 s |
| The cloud's peak memory | 336 to 345 MiB, from 79 | 55 to 65 MiB, from 39 |
| Another console read meanwhile, p95 (idle: 2.4 to 4.8 ms) | 18 ms, at most 40 ms | 7 ms, at most 17 ms |
| A publish that came due during the check was applied within | 0.4 s | 0.4 s |
| The read of the counts, p95 | 25 ms, 0.6 kB | 15 ms, 0.6 kB |

The first version took 132 s with the menu, 1.4 GiB, and held up another read for 5.8 s. Three reads were at fault,
and each made every publish to many stores slow as well as the check: the stores' countries were read with their
whole configuration, the chain's people were read again for each store, and a store's document was composed again
for each node. With them put right the check uses about two and a half of four cores while it runs. Event ingest
beside it was measured later, below.

## After the review of the first change, 2026-12-30

- Decisions 1 (a country is a scope) and 6 (a confirmation recorded at save) and the consequences above were
  brought up to date with what was built. "Stopped by" comes with the change that stops.
- Until the console change, the release list and its routes leave checks out. The routes take a country too: the
  active stores whose published `locale` names it.
- **Event ingest is measured beside a check before a person can start one from the console**, and the figure is
  written here. If ingest suffers, a check compares fewer stores at a time. Done the same day, below: a check stays at four stores at a time.

## Measured, 2026-12-30: event ingest beside a check

The machine, chain and changes of the first measurement, a release build. A load program sent the events of real cash
bills, taken from a store that `pos-simulator power-cut sell` ran (about 880 bytes each), to
`POST /sync/stores/{store_id}/events`, each of the 1,000 stores with its own credential and every 5 seconds, as a store
does. The rates are scenario B's in [`capacity-and-reliability.md`](../capacity-and-reliability.md) §2, which
`pos-simulator` encodes: a peak of 222 events a second, 800 for each store in an hour, and the top of its bursts, 700 a
second or 2,520 for each store in an hour, held for the whole run. A delay is counted from when the store meant to send.
Two runs of each, one after another:

| Milliseconds, run 1 / run 2 | p50 | p95 | Highest | The check took |
|---|---|---|---|---|
| 222 events/s, no check | 2.5 / 2.6 | 3.5 / 3.3 | 10 / 10 | |
| with a check, four stores at a time | 4.5 / 4.3 | 15.2 / 14.7 | 37 / 33 | 44 s / 42 s |
| with a check, two stores at a time | 3.6 / 4.0 | 9.9 / 10.6 | 26 / 27 | 60 s / 62 s |
| 700 events/s, no check | 2.7 / 2.7 | 3.7 / 3.7 | 10 / 12 | |
| with a check, four stores at a time | 4.5 / 5.0 | 15.4 / 15.5 | 41 / 34 | 46 s / 46 s |
| with a check, two stores at a time | 3.6 / 3.5 | 9.8 / 9.3 | 24 / 23 | 58 s / 58 s |

No batch was refused, and none came near the 5 seconds until the store's next one. **A check stays at four stores at a
time.** Two would take about 5 ms off the p95 and make the check a third longer. With four, the cloud used about 1.5
cores and the database 0.9 to 1.0; ingest alone used 0.2 and 0.3 to 0.4.

That database did not wait for its disk (`fsync` off, as the test server is set). The 700 a second runs with four stores
were repeated on one that does: p95 4.5 / 4.1 ms without a check and 16.8 / 16.1 ms with one, at most 36 ms, none refused.

What one shared machine of 4 cores cannot tell:

- how a cloud with fewer cores, or with processor limits on its containers, behaves: about one and a half cores were
  free here throughout, and where none are, a check and ingest compete;
- what a real disk costs: a flush took about 0.05 ms here, on a virtual disk;
- what the network, the proxy and TLS add: everything ran on one machine without them;
- how it goes with an outage's backlog coming in, over hours, with months of events in the database, or with the
  heartbeats, order requests and guests of 1,000 stores at the same time. None of these was in the load.
