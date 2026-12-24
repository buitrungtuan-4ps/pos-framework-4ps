# ADR-0263 — A line never sent to the kitchen is removed without a reason

**Status** Accepted 2026-12-08 under the owner's approval of UX Phase 3 · **Owner** @maintainers-architecture · **Date** 2026-12-08 · UX Phase 3
("Máy bán hàng theo vai trò") · Relates to
[ADR-0115](0115-reason-codes-are-a-managed-list.md),
[ADR-0158](0158-the-till-enforces-each-persons-own-permissions.md),
[ADR-0256](0256-a-voided-bills-invoice-is-corrected-by-the-kind-the-store-applied.md)

## Context

The store review (ux-store finding 4) found that a cashier who taps the wrong dish cannot take it
off. The "−" stepper stops at 1, and "Hủy món" asks for a reason from the managed list (ADR-0115)
and is disabled until that list has loaded. The edge's `POST /api/lines/{id}/void` requires a
`reason_code_id` for every void, and `sales.order_line.voided` carries it as a required field.

`pos_core::decide_line` already treats the two cases differently. A line that has **fired** is the
fraud-sensitive one: the kitchen made it, stock moved, and voiding it needs
`sales.line.void_fired` with a manager's PIN, and prints a void ticket. A line that has **not**
fired (`ADDED` or `HELD`) needs only `sales.line.add`, the permission that put it there. Nothing was
made, no stock moved, and no ticket printed. Only the reason is common to both.

## Options considered

1. **Make `reason_code_id` optional on `sales.order_line.voided` when `was_fired` is false.** One
   event, but a required field becomes optional. A reader built before the change refuses the
   payload, and AGENTS.md §2 forbids changing a published field this way.
2. **A built-in "entered by mistake" reason code.** No schema change, but it is a hard-coded row in
   a list HQ manages, and the reports would count a typo as a void.
3. **A new event, `sales.order_line.removed`, for a line never sent** (chosen). It is additive,
   and older readers keep it as an unrecognised event (`TypedPayload::Unrecognised`).

## Decision

1. **A distinct act.** Removing a line that was never sent to the kitchen is an edit of the order
   being taken. It is not a void. The edge emits a new event:

   ```rust
   SalesOrderLineRemoved => "sales.order_line.removed", version = 1 {
       order_id: OrderId,
       order_line_id: OrderLineId,
   }
   ```

   It has no reason, no `was_fired` and no free text. The envelope's `employee_id` and `device_id`
   say who removed it.
2. **When it is legal.** Only from `ADDED` or `HELD`. A new `LineCommand::Remove` in `pos-core`
   steps the line machine with a new `LineTrigger::Remove`. Its target is the existing `VOIDED`
   state, so `OrderLineState` gains no value. It needs `sales.line.add` (ADR-0158) and no PIN. A
   `FIRED` line is refused by the machine and stays a void, with its reason and PIN, as today.
3. **Money integrity.** A removal is legal exactly where an unfired void is legal today: the line's
   state is the gate, and a sent line is never removable. It changes no captured price, moves no
   stock and prints no ticket. A bill opened afterwards does not contain the line, as for a voided
   one.
4. **The edge.** A new `POST /api/lines/{id}/remove` takes no body. `POST /api/lines/{id}/void` is
   unchanged and still accepts an unfired line with a reason, so a till on an older release keeps
   working. Both routes are additive in the API snapshot.
5. **Reports.** A removed line is in no void count and no "Hủy" figure, on the till's X, the
   printed X and the console's X/Z. The console's product mix drops it from "ordered", because
   nothing was ordered from the kitchen. A cloud built before this event keeps the line as
   ordered-not-sold. Clouds update before edges, so this lasts no longer than one ring.
6. **The till.** An unsent line shows "Xóa" ("Remove"), and "−" at quantity 1 removes it, with no
   reason and no dialog. A sent line shows "Hủy món" with the reason list and PIN, as today.
7. **Configuration.** The edge adds no setting. A store that wants a reason for every removal keeps
   it today only by being on an older till. If that need is ever shown, a store-wide setting on the
   `reason_codes` node is the place, with its own ADR amendment.

## Consequences accepted

- `pos-proto` gains one event type. `PROTOCOL_VERSION` does not change: an unknown event type is
  already stored and forwarded as unrecognised. The event-schema snapshot changes through its
  generator. Every exhaustive match on `EventType` gains an arm.
- The edge folds a removal like a void into its projection (`VOIDED`), so a restart replays it.
- A reason-coded void of an unfired line still exists. Two events can therefore mean "taken off
  before the kitchen saw it". Reports treat only `sales.order_line.voided` as a void.
- No migration, no new permission and no change to a port.
