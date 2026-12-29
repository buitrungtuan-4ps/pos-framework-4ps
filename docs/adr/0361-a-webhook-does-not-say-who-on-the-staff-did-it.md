# ADR-0361 — A webhook does not say who on the staff did it

**Status** Accepted 2026-12-29 (design review, delegated by the owner) · **Owner** @maintainers-cloud · **Date** 2026-12-29 · Extends
[ADR-0032](0032-webhooks.md), whose claim that a webhook body holds no personal data it corrects · Relates to
[ADR-0131](0131-a-chained-event-log.md),
[ADR-0352](0352-what-is-published-starts-at-launch-and-code-for-earlier-data-is-removed.md)

## Context

A webhook sends the event envelope as the store wrote it. The envelope names the member of staff behind each
sale, void and shift by `employee_id`, and two payloads name another: the approver of an override and the
person a drawer is assigned to. A tenant can link the id to a person, so a receiver is given a record of what
each one did and when. ADR-0032 says a webhook carries no personal data.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Send it, and say so in the register | Every integrator gets a record of each person's work, wanted or not |
| B | Leave it out unless the endpoint asks, with a recorded reason | A choice, a screen and a permission nobody has asked for yet |
| C | **Leave it out** | An integrator that needs it, such as a payroll, is not served |

**C**, until an integrator needs it. B is then a new record, with the reason and legal's answer in hand.

## Decision

1. **A webhook body names no member of staff.** The envelope's `employee_id` is left out, and so is every
   payload field whose name is `employee_id` or ends in `_employee_id`. Two tests hold this: every field of an
   event whose type is a member of staff's id has such a name, and so does every catalogue field that names
   staff.
2. **`chain` is left out with them.** Its hash covers the whole record, so it would not verify over a body with
   a field missing. The cloud verifies the chain itself.
3. Every other field is sent with the value the store wrote, and the body is signed as before. The body is
   encoded again, so the order of fields and the spacing are not the store's.

## Consequences accepted

- `device_id` and `shift_id` stay. Where one person works one till for a whole shift, whoever knows the rota
  can still tell who it was.
- `security.permission.overridden` arrives without its approver, and `cash.shift.opened` without the person
  the drawer is assigned to.
- No integrator has been sent a webhook, so leaving these fields out removes nothing anyone holds (ADR-0352).
- The event archive still keeps each event whole, staff ids included, in the cell's object store.
