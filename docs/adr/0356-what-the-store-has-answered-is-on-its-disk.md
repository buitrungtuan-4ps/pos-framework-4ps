# ADR-0356 — What the store has answered is on its disk

**Status** Accepted 2026-12-29 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Amends
[ADR-0015](0015-sqlite-access.md) (the `synchronous` pragma) · Relates to
[ADR-0346](0346-a-store-runs-one-command-at-a-time-and-finishes-what-it-starts.md), [ADR-0208](0208-a-tap-is-measured-to-its-frame-ready-and-gated-per-pull-request.md), [ADR-0353](0353-a-card-attempt-is-recorded-before-the-terminal-is-asked-and-holds-its-bill.md), [ADR-0354](0354-a-money-or-create-request-carries-a-key-and-is-carried-out-once.md)

## Context

The store's database is WAL with `synchronous = NORMAL`. A commit is then safe against the process
stopping and not against the power: SQLite may lose the last commits when the machine goes down.
ADR-0015 accepted that. Since then the store answers a till, prints a receipt with a gapless number,
opens a drawer, asks a card terminal and sends events to the cloud, each on the strength of a commit.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Keep `NORMAL` | A paid bill can be lost with its receipt in the guest's hand |
| B | `FULL` only for commits that hold money events | A lost line or fire was already sent to the cloud and the kitchen, and the chain forks |
| C | A setting | Whether a paid bill survives a power cut is not a store's choice |
| D | **`FULL` for every commit** | One disk flush per commit, to be measured |

**D.**

## Decision

1. **`synchronous = FULL`** on the store's writer connection, set once at open with the other pragmas.
   A commit returns once its WAL frames are flushed.
2. **Why all commits and not only money.** The publisher reads committed events and sends them every
   five seconds. An event the cloud holds and the store lost leaves the store to reuse its chain
   position and its receipt number for something else. ADR-0353's attempt must be on disk before the
   terminal is asked. ADR-0354's key must be on disk before its answer is given. A rule with exceptions
   would need each of these listed and kept right.
3. **Nothing else changes.** One writer, one transaction per command, the turn held across the commit.
   No batching of commits: a batch would answer a till before its flush.
4. **A disk that cannot keep up is replaced, not excused.** The hardware baseline already asks for an
   SSD or NVMe. A box class that fails the figures below is not approved for a store.

## Configuration

None. It is a correctness rule.

## What must be measured, on each box class the fleet buys, on Windows and on Linux

- **Commit time under `FULL`**: p50, p99 and p99.9, at 3 commits a second for an hour and in a burst of
  50 a second. Reported beside the same run under `NORMAL`.
- **The turn**: how long a command waits for its turn and for its commit in the simulator's busiest
  service, and ADR-0208's tap budget again.
- **The plug, pulled** (gate P5): at least 100 power cuts under load. A second machine keeps the id of
  every commit the store answered. After each restart every answered id is in the log, the chain
  verifies, receipt numbers have no gap and no repeat, and the cloud holds no event the store lacks.
  This is also the only test that shows whether the disk honours a flush.
- **Checkpoints**: the longest commit while the WAL is checkpointed, and the WAL's largest size.
- **ADR-0354's table**: bytes a day of kept answers in a busy store.

## Consequences accepted

- Every commit costs a flush. At a store's 1 to 3 writes a second that is expected to be small. It is
  not measured, and until it is, `FULL` stays.
- Writes that are not events (print jobs, sign-ins, the lease) flush too.
- A disk or a controller that reports a flush it did not make defeats this. Only the plug test finds it.
- ADR-0015's sentence that the OS-crash window is accepted no longer holds for the store.
