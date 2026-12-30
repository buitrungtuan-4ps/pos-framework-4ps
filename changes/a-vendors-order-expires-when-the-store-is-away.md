---
kind: added
upgrade_note: "An order from a delivery vendor or a partner is now refused after ten minutes if its store was away and never received it. Set `order_relay.queued_order_expiry_secs` to another time, or to 0 to let orders wait as before."
---
- **A delivery vendor's or a partner's order no longer waits without end for a store that is away.** After
  `order_relay.queued_order_expiry_secs`, ten minutes unless set, an order the store server never received is
  refused, and the kitchen does not make it when the store comes back. Sent again under the same reference it
  gets the same refusal; a new order takes a new reference.
