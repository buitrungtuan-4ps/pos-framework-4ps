# ADR-0315 — The cash a drawer should hold is its own permission

**Status** Accepted 2026-12-25 under the owner's decision (round-2 finding 11, option B); a
permissions change: each pull request implementing it is approved by a human before merge
(AGENTS.md §6) · **Owner** @maintainers-architecture · **Date** 2026-12-25 · Amends
[ADR-0187](0187-a-shift-is-handed-over-at-the-till-and-read-there.md) decision 4 · Relates to
[ADR-0158](0158-the-till-enforces-each-persons-own-permissions.md),
[ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md)

## Context

A blind close (`shift.blind_close`, on by default) hides from the person counting a drawer what it
should hold, so the count is honest. But `reports.shift.read_x` does two jobs: it lets a person read
a shift's X, and in a blind-close store it adds "Expected in drawer" to that X. A store that lets a
shift lead read X reports therefore also shows them the figure their blind count is meant to be
blind to, one tab away from the count screen (round-2 walk, scenario 12). The owner decided
(2026-12-25) that the expected cash becomes its own permission, and that the X hides it from anyone
without that permission until the blind count has been submitted, while default managers and owners
keep today's behaviour.

## Options considered

| Option | Pros | Cons |
|---|---|---|
| A. Keep one permission; the console warns when a role holds both `read_x` and `cash.shift.close` in a blind-close store | Nothing new at the edge | A warning, not a control; X and the expectation still cannot be granted apart |
| B. **A new permission for the expected cash; `read_x` reads the X without it; the figure appears to others once the count is in** | X can be given to whoever needs it; the blind count stays blind; after the count the figure explains the variance already shown | A permission, a migration and a republish |
| C. Hide the figure from everyone until every drawer is counted | Simplest rule | Takes the figure away from the managers who need it mid-shift |

Option **B**.

## Decision

1. **The permission.** `reports.shift.read_expected_cash`, group `REPORTS`, risk `MEDIUM`, no PIN
   (it moves no money), default roles `MANAGER` and `OWNER`: exactly `reports.shift.read_x`'s, so a
   new tenant's starting roles behave as before. Description: "See the cash a drawer should hold
   before its blind count".
2. **`reports.shift.read_x` reads the X only.** It still admits the X routes, with
   `reports.takings.view`, as today; it no longer decides whether the expected cash is on it. Its
   catalogue description loses "with the cash its drawer should hold".
3. **The rule, per shift.** In a store that does **not** count blind, every reader of an X sees the
   expected cash, as today. In a blind-close store, a shift's expected cash is on the X for a holder of
   `reports.shift.read_expected_cash`, by their own role; for anybody else it is withheld while the
   shift is open or trading and shown once its blind count has been submitted (the shift is counted or
   closed), when the count screen already shows the variance. The store's X sums an expectation only
   where every shift in it shows one, as today.
4. **Existing roles keep what they had.** A migration grants `reports.shift.read_expected_cash`,
   once, **directly**, to every role that grants `reports.shift.read_x` directly, archived roles
   included, gated on a `data_migrations` marker so a later boot never hands it back, and queues every
   store whose people have been published for a republish, as migration 0088 did. It is not
   PIN-flagged, so no role is given it with approval.
5. **Release order.** The cloud ships the permission before the edges that read it, as every ring
   does. An edge that reads a roster published before the migration ran withholds the figure from
   everybody in a blind-close store until the republish lands, which errs on the blind side.
6. **Nothing else.** The till draws the figure when the edge sends it, as today; the count screen,
   the Z report, the handover slip and the console's reports do not change. No event, port,
   `pos-proto` type or protocol version changes.

## Consequences accepted

- A store can give the X to a shift lead without un-blinding their count; whoever still holds both
  the expected cash and the count is a role choice the console shows.
- One more permission in the catalogue, its snapshot and its labels; one migration and a republish.
- A permission's effect changes, so each implementing pull request needs a human reviewer's approval
  before merge.
