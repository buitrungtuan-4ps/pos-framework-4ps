# ADR-0265 — A delivery recipient typed at the till stays on the store, off until confirmed

**Status** Accepted 2026-12-08 as design; production enablement awaits the owner's DPIA and legal confirmation · **Owner** @maintainers-architecture · **Date** 2026-12-08 · UX Phase 3
("Máy bán hàng theo vai trò") · Extends [ADR-0107](0107-the-buyer-is-a-subject.md) and
[ADR-0206](0206-a-personal-custom-value-stays-on-its-store-and-expires-on-its-own-clock.md) · Relates
to [ADR-0035](0035-retention-and-pii-masking.md),
[ADR-0076](0076-subject-request-tooling.md),
[ADR-0124](0124-a-store-that-can-be-restored.md),
[ADR-0169](0169-a-setting-value-can-require-a-recorded-confirmation.md),
[ADR-0215](0215-a-delivery-order-names-its-vendor.md),
[ADR-0221](0221-a-bar-tab-is-an-order-without-a-table-that-stays-open.md)

## Context

A delivery order that a vendor relays names its recipient through a cloud subject record
(ADR-0215, [`data-residency.md`](../data-residency.md)). A delivery order the store **takes itself**,
by phone at the counter, has nowhere to put one: the till asks for no name, phone or address
(ux-store finding 9), so staff write them on paper. That paper is personal data with no retention,
no erasure and no record.

These three fields are personal data under Vietnam's PDPD (Decree 13/2023/NĐ-CP) and, for an EU
resident, the GDPR. AGENTS.md §2 forbids them in an event payload or a log. `pos_proto::pii` makes
a `String` in a payload a compile error.

## Options considered

1. **A cloud subject, as ADR-0215 does.** The till would write to the cloud to take an order. That
   fails offline (ADR-0001), and it opens a new wire for personal data.
2. **New fields on `sales.order.opened`.** Forbidden: the event log is immutable and could never be
   erased.
3. **The store's subject store, under the order's id, as a bar tab's label is kept** (ADR-0221
   decision 2) (chosen). It adds no port, no event and no new wire.

## Decision

1. **What is collected.** For an order whose order type has base kind `DELIVERY` (ADR-0260): the
   recipient's `name`, `phone` and `address`. They are trimmed, have no control characters and are
   at most 120, 32 and 500 characters, the bounds of ADR-0215. Nothing else is collected, and each
   field is optional. A note for the rider is not one of them: it stays in the existing order note.
2. **Where it rests.** In the edge's `subjects` table, through the existing `SubjectStore` port,
   under a subject whose id is the order's own id. It is written in its own transaction when staff
   save it, and staff can edit or clear it while the order is open.
   - It never goes into an event, a log, a `Debug` print, a kitchen ticket, the outbox or the cloud.
     The type that holds it prints `Recipient(..)`.
   - The audit log line names the order id and the employee only.
   - The till shows it on that order's screen and in the counter's open-order list. It prints
     nowhere in this release; printing it once on a delivery slip is a follow-up behind the same
     setting.
3. **Lawful basis and notice.** The purpose is to deliver the order the person asked for.
   - The likely basis is performance of the contract the person asked for (Decree 13 Art. 17;
     GDPR Art. 6(1)(b)). Consent is not assumed.
   - The tenant states the basis in its notice to customers. That notice and its basis are recorded
     in the confirmation of decision 5.
   - The legal review confirms the basis before any live store turns this on.
4. **Retention.** It is configurable, with a short default.
   - The record carries `retain_until = collected_at + delivery_recipient_retention_days`
     (ADR-0206 decision 1), so the edge's daily sweep masks it on its own clock.
   - The setting is `counter.delivery_recipient_retention_days`: whole days from 1 to 365, default
     **30**. The default is a starting value the owner confirms.
   - An edit keeps the first `collected_at`, so editing never extends the period.
5. **Off by default, behind a recorded confirmation.**
   - `counter.delivery_recipient` takes `DELIVERY_RECIPIENT_OFF` (the default) or
     `DELIVERY_RECIPIENT_ON`.
   - The cloud writes `ON` only with a recorded confirmation of a notice (ADR-0169). The notice
     names the lawful basis, the DPIA entry in `data-residency.md` and the legal review.
   - No template and no preset turns it on.
   - While it is off, the till shows no fields and the edge refuses a write. Turning it off hides
     every stored recipient at once; the sweep still masks them on time.
6. **Erasure and rights requests.**
   - Staff clear a recipient by saving it empty. This is also how a request made at the store is
     met.
   - A request made to HQ goes to the Data Protection contact (ADR-0076). The contact erases by
     the order's id through the store's `erasures` node, and the store confirms with
     `data.subject.masked` (ADR-0206 decision 4).
   - The cloud holds no copy, so there is nothing to erase there.
7. **Where it is stored, and crossing a border.**
   - The record stays on the store's machine.
   - It leaves the machine only inside the sealed store archive (ADR-0124), in the cell's object
     store and the off-box backup tier.
   - Vietnamese stores' cells are hosted in Vietnam (gate L6), so the data does not leave Vietnam.
   - **A cell, object store or backup destination outside Vietnam would be a cross-border
     transfer.** It needs a data transfer agreement (a transfer impact assessment under Decree 13
     Art. 25) or the person's explicit consent before the setting is turned on there.

## Before it is enabled in production

**The owner must confirm the DPIA entry and the legal review before any production store turns
`counter.delivery_recipient` on.** This ADR records what the software does. It is not the
assessment. The confirmation of decision 5 is where that sign-off is recorded, store by store.

## Consequences accepted

- `pos-proto` gains two fields on the `counter` node, `delivery_recipient` and
  `delivery_recipient_retention_days`. Both are additive, with defaults. A changes file carries the
  `upgrade_note` for the new default.
- The edge gains `PUT`/`GET /api/orders/{id}/recipient`. Both are additive in the API snapshot.
- There is no new port, no event change and no migration: `retain_until` already exists (ADR-0206).
- `data-residency.md` gains a DPIA note and a table row in the same pull request as the code.
- A request to find a recipient by phone number cannot be met from the cloud. The Data Protection
  contact asks the store, or the order's id comes from the receipt.
