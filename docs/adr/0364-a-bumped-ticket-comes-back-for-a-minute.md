# ADR-0364 — A bumped ticket can be brought back for sixty seconds, on any board, with one tap

**Status** Proposed · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Amends
[ADR-0161](0161-a-paid-order-without-a-table-stays-on-the-kitchen-board-until-it-is-done.md) decisions 3 and 4 ·
Relates to [ADR-0157](0157-a-guest-note-lives-in-the-stores-memory-for-the-service.md),
[ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md),
[ADR-0196](0196-every-act-paints-first-and-money-waits-for-the-edge.md),
[ADR-0215](0215-a-delivery-order-names-its-vendor.md)

## Context

One tap on a card bumps a ticket, and "All away" on the pass bumps a whole table. The food then leaves every
board, and nothing brings it back. `docs/pos-spec.md` §4 asks for a recall of the last 60 seconds.
`kitchen.ticket.recalled` is in the event catalogue, but nothing records it, and it names an order and a
station, not the lines, so it cannot say which of two courses came back.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Ask before a bump | A second tap on the kitchen's most frequent act, to guard against a rare one |
| B | Hold the bump on the device for some seconds, then send it | Other boards still show the ticket, and a tablet that goes off loses the bump |
| C | **Record the bump at once, and a recall as its own event** | One more route, action and event field |

**C.**

## Decision

1. **The act.** `POST /api/kds/recall` takes `order_id`, `station_id` and `order_line_ids`, as the bump does,
   under the same permission, `sales.ticket.bump`: who may take a ticket off may put it back. It is the
   catalogue action `sales.ticket.recall`, an edge write, painted first. The bump keeps its one tap.
2. **The event.** `kitchen.ticket.recalled` gains `order_line_ids`. The field is required, because no log holds
   this event yet. Each event names one station and its lines, so a table with food from two is two events in
   one transaction. The store server takes the lines out of the bumped set, and the event goes to every board on
   the live link as the bump does, so the ticket is back on the kitchen boards and on the pass, which show one
   set. Nothing prints. A board with its sound on rings, as for any ticket that arrives.
3. **What a board offers.** A strip kept in its own place, so a card never moves under a finger, lists the
   bumps of the last 60 seconds, newest first. One entry is one tap's lines of one order: a card, or a table
   sent away from the pass. A station's board lists its own station's; the pass lists all. One tap brings an
   entry back.
4. **Sixty seconds, on the store server's clock.** Each bumped line keeps the time of its bump. The live reads
   answer it as `bumped_time`, so a board that reloads has the same strip. A recall that arrives later than
   that is refused (`RECALL_TOO_LATE`) and the board says so. **It is a constant, not a setting:** it covers
   the time to notice a wrong tap, which no store's way of working changes. A store that needs another length
   makes it a field under ADR-0160 then.
5. **A bump or recall that changes nothing records nothing.** The store server takes one command at a time.
   A line already bumped keeps its first time when a second board bumps it, and a line already back is left
   as it is; both are answered as done. So two boards that recall one ticket bring it back once, and when one
   board bumps while another recalls, the command that arrives last decides, on every board.
6. **After a restart** the set and the times are rebuilt from the log, where a bump's time is its event's. A
   bump can still be recalled for what is left of its minute.
7. **What can come back.** A line voided since is left out. An order that has left the boards for another
   reason (a table whose bill has settled) is not offered, and is refused. A paid order without a table stays
   in `GET /api/orders/kitchen` until 60 seconds after its last bump, instead of leaving with it.
8. **The guest note waits too.** ADR-0161 drops the note of such an order's line at the bump, so a recalled
   ticket would come back without its allergy note. The note is now kept until the minute has passed, and is
   dropped at the next act or board read after that. Memory only and the 2,048 bound stand.
9. **Serving times.** Nothing is rewritten: the log keeps the bump and the recall. A line's time to make runs
   from its fire to its last bump that was not recalled, and a reader that computes one must say so. None does
   today. The card comes back with its age still counted from the fire, so it may come back late.
10. **A delivery order already called ready stays so.** Its vendor is told at the bump that makes its last
    line, as today, because waiting a minute would hold up every rider. A recall cannot take that back, and
    the bump after it does not tell the vendor again.

## Consequences accepted

- A guest note of a paid order without a table is held up to a minute longer, and in a store where nothing
  happens, until the next act or read.
- For a delivery order, a rider may be on the way to food that is not made. The kitchen has to be quick.
- After sixty seconds a wrong bump is final: the order still shows its lines as sent, and the kitchen is told
  by voice.
- A bump whose lines were all bumped already no longer writes an event.
