---
kind: changed
---
- **A guest's order the store never received is not cooked later.** A QR order that its store server has not
  collected within a minute is given up, and the guest's page says to order with staff. An order the store has
  collected is never given up this way, and marketplace orders wait as before.
  `qr.queued_order_expiry_secs` sets the time, and `0` turns it off. (ADR-0348)
