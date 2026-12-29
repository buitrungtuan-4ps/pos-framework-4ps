# ADR-0367 — A queued order's content is dropped once the store has answered, and its row after the operational window

**Status** Accepted 2026-12-29 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Extends
[ADR-0282](0282-alerts-can-be-emailed-and-operational-records-are-kept-for-a-configured-time.md) decision 6 ·
Relates to [ADR-0061](0061-order-relay.md), [ADR-0215](0215-a-delivery-order-names-its-vendor.md),
[ADR-0317](0317-a-guest-follows-their-order-on-a-bounded-stream-and-the-table-limit-can-be-shared.md),
[ADR-0348](0348-a-guests-order-is-refused-while-the-store-is-silent-and-an-unhanded-one-expires.md)

## Context

Every order a guest, a partner or a delivery vendor sends is one row of `order_queue`. Nothing ever deletes
one, so the table grows with every order of every store. `payload` holds the whole order, and a partner's or
vendor's line may carry a `note`: free text, which can name a person or say what they are allergic to. The
event log leaves that text out on purpose, and the cloud keeps it here without end.

What is read after the store has answered: `status` and `outcome` for the sender and the guest's status
screen, the key that makes a repeated send one order, and the reference of an accepted order, which the
answer to a delivery vendor names. `payload` is read only by the store's pull, and only while the row is
pending.

## Options considered

1. **Blank the note and keep the rest.** Leaves a copy of every order that nothing reads.
2. **Delete the row once the store has answered.** A repeated send would then be a second order, and a
   delivery vendor could no longer be answered.
3. **Drop the content with the answer, and the row after a window.**

**Option 3.**

## Decision

1. **The answer drops the content.** The statement that records an order's outcome, the store's or an
   expiry, also sets `payload` to an empty object. An expired order sent again brings its content again
   (ADR-0348 decision 5).
2. **The row goes after `operational_retention_days`** (90 unless set, from 7 to 3650), counted from when the
   order was queued, in the daily sweep of ADR-0282 decision 6. It goes whatever its state: an order still
   waiting after that long belongs to a store that has not called for weeks, and must not reach a kitchen
   when it does. A row
   still waiting is counted apart, logged by the cloud's own id for it, and raises a Warning alert naming the
   store: each is an order nobody served. The sender's reference is not logged, for a partner chooses that
   text and may put a phone number in it.
3. **What stays in the row names nobody.** A refusal keeps its class and a sentence. The store composes that
   sentence from its own fixed words and the ids of its menu, never from a note; the cloud keeps its first 300
   characters, so an answer cannot be used to keep more. The sender's reference stays with the row, as the key
   that makes a repeat one order, and goes with it.
4. **No new setting.** The window is the one a deployment already sets for what it keeps about its own
   running, and its floor of 7 days is longer than an order is followed or answered for.

## Consequences accepted

- Database backups taken before the answer still hold the content until they expire.
- The same reference sent again after the window is a new order. A sender's references are its own, and none
  retries for a week.
- Whether 90 days suits a deployment's law is for its data protection contact, as for the other records under
  this setting.
- The note of an order that waits is kept while it waits, for the store has not read it.
- What an order held can no longer be read in the cloud's database; the store's own log has the order it made.
