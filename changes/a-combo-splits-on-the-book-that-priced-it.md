---
kind: fixed
---
- **A combo line's split is the price's.** The store records a combo line's component shares from
  the same session snapshot that priced the line, on the table, order and inbound paths, so a
  configuration pull landing in between can no longer record a split weighed on a different book.
  An inbound order is also held and joined on the snapshot its caller priced it on.
