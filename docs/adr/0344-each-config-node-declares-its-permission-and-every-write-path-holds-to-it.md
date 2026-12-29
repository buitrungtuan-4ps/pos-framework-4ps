# ADR-0344 — Each config node declares its permission, and every write path holds to it

**Status** Accepted 2026-12-28 (owner) · **Owner** @maintainers-security · **Date** 2026-12-28 · Completes
[ADR-0294](0294-one-role-catalogue-scoped-grants-and-a-denial-that-names-the-missing-permission.md)
decision 3 for config nodes · Extends
[ADR-0246](0246-a-setting-has-one-source-and-publish-and-rollback-take-a-scope.md) decision 3 ·
Relates to [ADR-0033](0033-config-tree.md),
[ADR-0095](0095-conditional-writes-for-collections.md)

## Context

ADR-0294 decision 3 says routes, settings and config nodes each declare the permission their write
needs, and that CI fails when one does not. Routes and settings do. Nodes are the slice still to
build, and `cargo xtask permissions-declared` says so in its own header.

A store's document is written along several paths: a node's own route, a draft, a scheduled release,
a store group, a whole layer typed on the Config screen, and a rollback. The answer to "may this
person write this node?" should be the same on every one of them, and it should be data, so a new node
or a new country's node brings its answer with it.

Three things ADR-0294 leaves open: what a layer write does with a node the writer may not read; which
nodes nobody types; and what a rollback does with nodes that record something other than a choice.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Limit the layer route and rollback to fewer roles | A rule per route; the next path starts again; Ops loses work it may do |
| B | **One register of nodes, each with its permission and its kind, asked by every path** | A register to keep, and a test to hold it |
| C | A policy engine | ADR-0294 option C, refused there |

**B.**

## Decision

1. **One register.** Each config node is one entry: its key, the permission writing its content
   needs, and its kind. The permission is the one the node's own authoring route asks: `menu` asks
   `console.catalog.manage`, `campaigns` asks `console.campaigns.manage`, `floor` asks
   `console.floor.manage`; a node with no narrower one asks `console.config.publish`. Publishing what
   somebody else authored stays under `console.config.publish`, as today.
2. **Two kinds.** An **authored** node is a choice HQ makes. A **compiled** node is written by the
   cloud from its own records: people and their rights, revoked devices, erasures, the lease. A
   compiled node is never typed: no path accepts one from a person, whatever the role.
3. **A write is judged by what it changes.** For a whole layer, the nodes that are added, changed or
   removed are compared with the layer being replaced, and each needs its own permission. A refusal
   changes nothing and names the missing permission and the node (ADR-0294 decision 4). A node the
   register does not know is refused, naming it.
4. **What a person may not read, they do not remove.** A node withheld from the reader and absent from
   what they send back is kept as it stands.
5. **A rollback restores choices.** Compiled nodes and the update rollout (`fleet_update`,
   `device_ota`) keep their current value, and the answer and the audit entry list them. The other
   nodes come back when the person holds each changed node's permission.
6. **The audit entry names the nodes** a write changed, by key and never by content.
7. **CI holds it.** `permissions-declared` fails on a node without an entry, and the register is a
   snapshot under `docs/snapshots/` that refuses a removal.

## Consequences accepted

- A rollback is no longer the whole of an earlier version. The console says which parts stayed.
- A role that publishes but does not author can no longer change an authored node's content by typing
  the layer. It keeps its own nodes and every publish it has today.
- No permission, role, route or token is added, removed or renamed. `ErrorBody` gains nothing: the node
  goes in its existing `details`.
- One comparison of two JSON objects per layer write. Nothing changes at a store or on a tap.
- Console roles stay the four fixed ones until ADR-0294's scoped grants reach console admins; the
  register is what those grants will be checked against.
- Built in three pull requests, each in the human-review class: the register with its check and
  snapshot; the layer write and rollback; the other paths.

## Amendment 1, 2026-12-29: a rollback keeps what the cloud wrote, and what needs a confirmation

Decision 5 judges a node whole. The `einvoice` node is authored and also carries fields the cloud writes,
so a rollback brought back the symbol of an earlier version: a store whose symbol had changed since would
number invoices again in a series it had left.

The register names, beside each authored node, the fields the cloud writes on it. A rollback leaves those as
they are now, absent ones included.

A rollback also keeps the current value of a setting whose write needs a recorded confirmation (ADR-0169).
Changing it is its own act. The settings register marks each such setting, and the rollback reads that mark.
ADR-0169 decision 3 refused the whole rollback where it would have turned such a value on; it now goes
through and leaves the setting alone, in either direction.

The answer and the audit entry list each field that stayed and that the earlier version held differently, as
`node.field`.

| `einvoice` | Fields |
|---|---|
| Kept: the cloud writes them | `symbol`, `offline_symbol`, `correction_decisions`, `vendor_numbers` |
| Kept: a value of theirs needs a confirmation | `number_source`, `buyer_erasure` |
| Restored | `issue_moment`, `delay_minutes`, `batch_minute`, `combo_rows`, `correction_kind`, `invoiced_correction`, `manager_correction_limit`, `cancel_window_minutes`, `correction_reason_required`, `symbol_allocation` |

A test classes every field of the node, so a new one does not build until it is placed.

`symbol` may also be set by a person in the console. It is kept all the same: it names a place in the cloud's
ledger of symbols, and is changed through the symbol's own form, which checks that ledger.

**To be confirmed by the accountant, and not decided here:** whether `issue_moment` may go
back in the middle of a period, and whether a series a store has left may ever be used again.
