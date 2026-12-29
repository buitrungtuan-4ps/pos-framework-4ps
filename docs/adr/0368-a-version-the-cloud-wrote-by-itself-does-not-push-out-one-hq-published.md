# ADR-0368 — A version the cloud wrote by itself does not push out one HQ published

**Status** Proposed · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Amends
[ADR-0306](0306-config-history-lives-in-its-own-table-and-an-up-to-date-poll-reads-only-the-head.md) decision 6
and [ADR-0251](0251-a-vendor-numbered-invoice-waits-for-its-number-and-the-store-learns-it.md) decision 4

## Context

Where the vendor numbers a store's invoices, the cloud publishes each number on the store's own `einvoice`
node, one version of the store's whole configuration an invoice. A store keeps its newest 100 versions
(`config_history.versions_kept`). At 200 bills a day, half a day of invoices pushes out every version HQ
published, and there is nothing left to roll back to. The console's list is those versions and no others.

## Options considered

1. **One publish a pass for all of a store's new numbers.** Fewer versions, and still one every 30 seconds
   of trade: about a day instead of half.
2. **Give the numbers to the store outside its configuration.** A new route, a new poll in every store and a
   new wake, for one list that already arrives safely.
3. **Say of each version whether the cloud wrote it by itself, and keep those only as long as a delta needs
   them.**

**Options 1 and 3.**

## Decision

1. **A version records `automatic`.** It is true only for the publish of vendor numbers. What a person did,
   saved, scheduled, released, approved or rolled back is never automatic, nor is a compile that follows it.
2. **Retention counts the two apart.** On each publish the cloud keeps the newest *K* + 1 versions of either
   kind, which a delta needs, and beyond those the newest `versions_kept` that are not automatic. Every other
   version is deleted.
3. **The console lists and rolls back to the versions that are not automatic.** Rolling back to a number the
   vendor gave means nothing. The current version is always shown.
4. **A pass publishes a store's new numbers once.** An invoice's row leaves "waiting for its number" only
   after that publish, as today; if it fails, all of that store's wait and are asked again, which the
   provider answers with the same numbers.

## Consequences accepted

- One boolean column on `config_tree_versions`, in the baseline. Nothing on the wire changes: a store still
  receives a snapshot or a delta.
- A pass that stops between the provider's answer and the publish asks again for up to a page of invoices of
  a store, where it asked again for one.
- A gap in the version list's dates may stand for numbers the cloud wrote. The invoices list has each one.
