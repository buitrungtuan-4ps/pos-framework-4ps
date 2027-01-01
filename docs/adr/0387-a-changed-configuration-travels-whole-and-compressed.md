# ADR-0387 — A changed configuration travels whole and compressed, once

**Status** Accepted 2026-12-31 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-31 · Amends
[ADR-0033](0033-config-tree.md) and [ADR-0039](0039-config-delivery.md): the delta stays in the port's type
and is no longer sent. Nothing needs the newest *K* + 1 versions of
[ADR-0306](0306-config-history-lives-in-its-own-table-and-an-up-to-date-poll-reads-only-the-head.md) and [ADR-0368](0368-a-version-the-cloud-wrote-by-itself-does-not-push-out-one-hq-published.md) any more; what is kept stays as it is · Relies on
[ADR-0386](0386-a-store-keeps-one-connection-to-the-cloud.md) for the compression

## Context

A store that is a few versions behind is sent a delta, an RFC 7386 merge patch. The store does not apply it:
it reads the word `delta`, drops the answer, and asks again for the whole. And the patch is not small. A
merge patch replaces a list whole, and a menu is lists: of channels, and of items in each.

One price changed on a menu of 300 dishes with four channels and names in three languages, worked out by the
cloud's own code:

| | As it is | gzip |
|---|---|---|
| The delta, which is dropped | 640 kB | 64 kB |
| The whole, asked for next | 743 kB | 73 kB |
| **What travels today** | **1,383 kB in two requests** | |
| What really changed, two prices | 0.2 kB | 0.2 kB |

## Options considered

| | Option | One price change | Against it |
|---|---|---|---|
| A | **Send the whole, once, compressed** | 73 kB, one request, about 0.2 s on an 80 ms line | A chain that changes prices all day sends more than it must |
| B | Teach the store to apply the delta there is | 64 kB | Saves an eighth, and adds a second way to reach a document, which must be proved equal to the first |
| C | A delta by item: "this dish, this price" | 0.2 kB | A new patch format in the protocol, a check that both sides hold the same document, and the whole as the fallback. A fault in it is a wrong price at the counter |

**A.** Compression and one request instead of two take 95% off. The rest is 73 kB for each change and store:
73 MB for a thousand stores, spread as the wakes already are.

## Decision

1. The configuration route answers a store that is behind with the whole document, always.
2. `ConfigUpdate::Delta` stays in the port and in the published answer's shape, unused: removing a published
   form is not allowed, and C would use it. A store that is sent one still asks for the whole and is
   given it, and a test holds it to that.
3. **C is worth a record of its own** when the figures say so: a store on a metered line, or more than about
   fifty changes a day for one store (4 MB), or a document of more than about 2 MB compressed.

## Consequences accepted

- **A change to a whole chain reaches its stores over a few seconds, not within one.** ADR-0195's one-second
  target holds for a change to one store. Measured, 1,000 stores asking for a document of 743 kB each: at the
  same instant, 6 s of Caddy's processor time and a p95 of 3.8 s on 4 cores; over 5 s, 4.4 s of it and 53 ms.
  Saving a publish takes 5.5 ms a store, one after another, so the wakes are already spread over about 5.5 s
  and nothing more is needed. Whatever saves faster than that must spread the wakes itself.
- The proxy compresses each store's document by itself, because no two stores' documents are the same.
- The cloud no longer works out a difference, or reads the document of the version a store holds, to answer a pull.
