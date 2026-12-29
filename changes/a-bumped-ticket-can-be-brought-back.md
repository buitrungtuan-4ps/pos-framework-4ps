---
kind: added
upgrade_note: "`kitchen.ticket.recalled` gains the required field `order_line_ids`; no store has recorded this event before. New route `POST /api/kds/recall` and new act `sales.ticket.recall`, under the permission that exists, `sales.ticket.bump`."
---
- **A ticket the kitchen marked done by mistake can be brought back.** The store server puts it back on every
  board and on the pass, with its guest note.
