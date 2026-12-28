# ADR-0346 — A store runs one command at a time, and finishes what it starts

**Status** Accepted 2026-12-28 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-28 · Extends
[ADR-0015](0015-sqlite-access.md) and
[ADR-0204](0204-a-money-act-with-no-answer-is-never-rolled-back-blind.md) · Relates to
[ADR-0018](0018-http-websocket-stack.md),
[ADR-0230](0230-a-card-is-taken-through-the-terminal-port-and-an-unknown-result-parks-the-bill.md)

## Context

A command on the store server reads the projection, decides, commits its events, and folds them back into
the projection. The projection's own lock is taken for each read and each fold, never across the commit
between them. Two commands on one bill can therefore both decide on the state before either is folded, and
`pos-spec.md` §14.4 promises that they cannot.

A command also runs inside its connection's task. When the device goes away or the request times out, the
command stops at whatever it was waiting for. If that is the commit, the event is stored and never folded,
so the running store and its log disagree until the next start, and ADR-0204's re-read answers from the
wrong one.

## Options considered

| | Option | Against it |
|---|---|---|
| A | A lock per order or bill | Shift, drawer and table state cross orders, so lock order becomes a new way to stop a store |
| B | A version on the projection, checked at commit | Every command needs a retry, and a retried command asks its approver's PIN again |
| C | **One lock per store, held from a command's first read to its fold** | Commands queue one step earlier than the single SQLite writer already makes them |

**C.**

## Decision

1. **One command at a time.** Every command that writes takes the store's command lock before its first
   read and releases it after its fold. Reads take no lock and are never held up by one. A command that
   calls another runs under the lock it already holds: the lock is re-entrant within one task. It is the
   only lock a command waits for, and replaces the two narrower ones for invoices and custom records.
2. **Nothing slow is waited for under the lock.** The scale, a printer, the drawer and the cloud are asked
   before it is taken or after it is released. The two card commands are the exception to decision 1's
   shape: taking a card and resolving a parked one ask the terminal with no lock held, then record the
   answer in one locked section that reads the bill and its parked card again.
3. **A commit proves the lock is held.** Every append goes through one helper. In a build with debug
   assertions it refuses to append outside a command, so a new command that forgets the lock fails its
   first test. In a shipped build it logs an error and appends: it never waits for the lock there, where
   waiting could stop the store.
4. **A command that waits too long has not started.** The wait for the lock is bounded inside the command.
   One that cannot start in time is refused with nothing read or written, so sending it again is safe.
5. **A command that started finishes.** A request that may change something runs in a task of its own, which
   its handler waits for. A device that goes away, or a request that times out, abandons the answer and
   not the command: its events are folded, sent to the other devices, printed, and the drawer opened.
   ADR-0204's re-read then answers from a projection that agrees with the log. A shutdown waits for such
   tasks.
6. **A bill is paid once in the fold.** A captured payment or a settle folds only on a bill that is open.
   A void folds on an open or a paid bill, as ADR-0184 has it, and is ignored on a voided one. What is
   ignored is logged. The rule is the same live and on replay, so a log written before this decision
   rebuilds without counting such a bill twice. A closed shift keeps the figures its closing recorded.

## Configuration

None. It is a correctness rule, not a choice a store makes.

## Consequences accepted

- Two tills acting at the same moment are answered one after the other: the second waits for one SQLite
  commit, a few milliseconds. The 10 ms tap budget (ADR-0208) is measured again with the change.
- A command that hung while holding the lock would hold up every other. Decision 2 is what prevents it.
- A request abandoned by its device still prints its receipt.
- The cloud's reports count what the log holds. A bill recorded twice before this release stays twice in
  them until its rollup's fold knows a bill by its id, which is separate work.
- Two terminals can still be asked for one bill's card at the same moment. The second capture parks the
  bill, as ADR-0230 has it.
