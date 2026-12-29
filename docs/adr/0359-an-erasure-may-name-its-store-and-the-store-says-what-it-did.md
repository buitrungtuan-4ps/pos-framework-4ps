# ADR-0359 — An erasure may name its store, and the store says what it did

**Status** Accepted 2026-12-29 (design review, delegated by the owner) · **Owner** @maintainers-cloud · **Date** 2026-12-29 · Extends
[ADR-0206](0206-a-personal-custom-value-stays-on-its-store-and-expires-on-its-own-clock.md) decision 4 and
[ADR-0265](0265-a-delivery-recipient-typed-at-the-till-stays-on-the-store.md) decision 6 · Relates to
[ADR-0076](0076-subject-request-tooling.md), [ADR-0107](0107-the-buyer-is-a-subject.md),
[ADR-0221](0221-a-bar-tab-is-an-order-without-a-table-that-stays-open.md)

## Context

Some personal data never leaves the store that collected it: a delivery recipient typed at the till, a bar
tab's guest label, an invoice's buyer. ADR-0265 says the Data Protection contact erases a recipient by the
order's id. The console cannot: it looks for the stores whose events name the id, and no event names a
recipient or a label as a person. It answers "not found", and the data stays until its own expiry.

A store also confirms every erasure with the same event, whether it held a record or not. Once the contact
names the store by hand, a wrong store or a mistyped id would read as "erased".

## Options considered

| | Option | Against it |
|---|---|---|
| A | Announce each typed recipient and label in an event | Tells the cloud of people it need not know of |
| B | Send an unknown id to every store of the tenant | Every store learns of every request, and one switched off holds it open |
| C | **The contact names the store** | The contact must find the order first |

**C.** The request comes with an order, and the order says the store.

## Decision

1. **`POST /admin/subjects/{subject_id}/erase` takes an optional `store_id`**, a store of the tenant. The id
   goes on that store's `erasures` node, whether or not anything names it there. Without one the route finds
   the stores as today, and its `404` says that a store may be named.
2. **The request is recorded** as that store's row in `custom_subjects`, marked as a request, so the console
   shows the erasure as pending. A row so marked never reads as the store holding the id. The row keeps the
   store's answer and when it came, and any answer takes the id off the node. Ids only, and audited, as today.
3. **The store says what it did.** `data.subject.masked` gains `outcome`: `SUBJECT_ERASURE_MASKED` or
   `SUBJECT_ERASURE_NOTHING_HELD`. Either way the store holds nothing readable for the id, so a reader that
   does not know the field loses nothing. Absent is shown as "confirmed; the store did not say whether it held
   a record". A refusal is a second event, `data.subject.erasure_refused`, with a `reason`:
   `SUBJECT_ERASURE_REFUSED_INVOICE_BUYER`. The cloud sets no masked time for it. The console shows each answer
   in words.
4. **The buyer of an issued invoice is not erased on request until the store's setting allows it.** Masking is
   one-way and a refusal is not. `einvoice.buyer_erasure` is `BUYER_ERASURE_REFUSED` (**default**) or
   `BUYER_ERASURE_ALLOWED`, which the cloud writes only with a recorded confirmation (ADR-0169). The store
   decides, since only it knows the record is a buyer's. The store answers a request once: it does not answer
   again while the id stays on the node, and answers anew when the id is put back. Only a masked id is final.
5. **The record's own expiry is unchanged**: a buyer is still masked at the store's retention period
   (ADR-0107).

## Consequences accepted

- The contact must find the order, and so the store, before erasing what a till typed. The guide says how.
- A mistyped store is told an id it does not hold. The id says nothing about a person by itself.
- `custom_subjects` now also holds requests. `docs/data-residency.md` says so when the code lands.

## To be confirmed by legal

- Whether an issued invoice's buyer may be erased before the tax retention period ends, per country.
- Whether masking a buyer at the store's retention period, as ADR-0107 does, keeps an invoice's buyer long
  enough.
