---
kind: changed
upgrade_note: "`GET /v1/orders` answers `409` for an order that was refused, with `ORDER_EXPIRED` or `ORDER_REFUSED` in `details`. It answered `404`, as it still does for an order the store has not answered and for an unknown one."
---
- **A partner can read that its order was refused, and why.** `GET /v1/orders` answered the same for an order
  that was waiting, refused or unknown. It now says which refusal it was: the order expired before the store
  received it, or the store refused it.
